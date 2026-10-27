use crate::models::{OutputChunk, OutputEvent, OutputSnapshot, SessionInfo, Shell};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const OUTPUT_LIMIT: usize = 512 * 1024;
const SESSION_LIMIT: usize = 32;

// portable-pty creates ConPTY with INHERIT_CURSOR. Answer its first cursor
// query in the host, even when no xterm is mounted (background project runs).
// Consume the query so replaying history cannot send a duplicate reply.
struct StartupCursor {
    pending: Vec<u8>,
    waiting: bool,
}

impl StartupCursor {
    fn new() -> Self {
        Self {
            pending: vec![],
            waiting: cfg!(windows),
        }
    }

    fn filter(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        if !self.waiting {
            return (bytes.to_vec(), false);
        }
        const QUERY: &[u8] = b"\x1b[6n";
        self.pending.extend_from_slice(bytes);
        if let Some(index) = self
            .pending
            .windows(QUERY.len())
            .position(|part| part == QUERY)
        {
            self.pending.drain(index..index + QUERY.len());
            self.waiting = false;
            return (std::mem::take(&mut self.pending), true);
        }
        let retained = (1..QUERY.len())
            .rev()
            .find(|&length| self.pending.ends_with(&QUERY[..length]))
            .unwrap_or(0);
        let emitted = self.pending.len() - retained;
        (self.pending.drain(..emitted).collect(), false)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub enum EngineEvent {
    Output(OutputEvent),
    Changed(SessionInfo),
}
pub type EventSink = Arc<dyn Fn(EngineEvent) + Send + Sync>;

#[derive(Default)]
struct OutputBuffer {
    chunks: VecDeque<OutputChunk>,
    bytes: usize,
    seq: u64,
    truncated: bool,
}

impl OutputBuffer {
    fn push(&mut self, data: &[u8]) -> OutputChunk {
        self.seq += 1;
        let chunk = OutputChunk {
            seq: self.seq,
            data: data.to_vec(),
        };
        self.bytes += data.len();
        self.chunks.push_back(chunk.clone());
        while self.bytes > OUTPUT_LIMIT {
            if let Some(old) = self.chunks.pop_front() {
                self.bytes -= old.data.len();
                self.truncated = true;
            } else {
                break;
            }
        }
        chunk
    }
}

struct Process {
    info: Mutex<SessionInfo>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<Option<Box<dyn Child + Send + Sync>>>,
    #[cfg(windows)]
    remote: Mutex<Option<crate::admin::RemoteControl>>,
    output: Mutex<OutputBuffer>,
    stopping: AtomicBool,
}

pub struct Engine {
    processes: Mutex<HashMap<String, Arc<Process>>>,
    counter: AtomicUsize,
    pending: AtomicUsize,
    pub shutting_down: AtomicBool,
    sink: EventSink,
}

impl Engine {
    pub fn new(sink: EventSink) -> Arc<Self> {
        Arc::new(Self {
            processes: Mutex::new(HashMap::new()),
            counter: AtomicUsize::new(0),
            pending: AtomicUsize::new(0),
            shutting_down: AtomicBool::new(false),
            sink,
        })
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let mut sessions: Vec<_> = self
            .processes
            .lock()
            .unwrap()
            .values()
            .map(|p| p.info.lock().unwrap().clone())
            .collect();
        sessions.sort_by(|a, b| a.started_at.cmp(&b.started_at).then(a.name.cmp(&b.name)));
        sessions
    }

    pub fn spawn(
        self: &Arc<Self>,
        shell: Shell,
        directory: &str,
        command: Option<&str>,
        project_id: Option<String>,
        name: Option<String>,
    ) -> Result<SessionInfo, String> {
        if self.shutting_down.load(Ordering::Relaxed) {
            return Err("Application is shutting down.".into());
        }
        let path = Path::new(directory);
        if !path.is_absolute() || !path.is_dir() {
            return Err("Working directory does not exist or is not an absolute path.".into());
        }
        let mut processes = self.processes.lock().unwrap();
        if processes
            .values()
            .filter(|p| p.info.lock().unwrap().status == "running")
            .count()
            + self.pending.load(Ordering::SeqCst)
            >= SESSION_LIMIT
        {
            return Err(
                "The limit of 32 running processes has been reached. Close a session first.".into(),
            );
        }
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 30,
                cols: 120,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Cannot create Windows ConPTY: {e}"))?;
        let mut cmd = shell_command(shell, command);
        cmd.cwd(path);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("OLUZA_SHELL", "1");
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Cannot start {}: {e}", shell.label()))?;
        drop(pair.slave);
        let sequence = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let info = SessionInfo {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.unwrap_or_else(|| format!("{} {sequence:02}", shell.label())),
            shell,
            directory: directory.into(),
            permission: if crate::security::is_elevated() {
                "inherited-administrator"
            } else {
                "user"
            }
            .into(),
            status: "running".into(),
            pid: child.process_id(),
            project_id,
            started_at: now(),
            exit_code: None,
        };
        let process = Arc::new(Process {
            info: Mutex::new(info.clone()),
            master: Mutex::new(Some(pair.master)),
            writer: Mutex::new(Some(writer)),
            child: Mutex::new(Some(child)),
            #[cfg(windows)]
            remote: Mutex::new(None),
            output: Mutex::new(OutputBuffer::default()),
            stopping: AtomicBool::new(false),
        });
        processes.insert(info.id.clone(), process.clone());
        drop(processes);
        (self.sink)(EngineEvent::Changed(info.clone()));
        let output_process = process.clone();
        let sink = self.sink.clone();
        let id = info.id.clone();
        thread::spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            let mut cursor = StartupCursor::new();
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        let (bytes, reply) = cursor.filter(&buffer[..count]);
                        if reply {
                            if let Some(writer) = output_process.writer.lock().unwrap().as_mut() {
                                let _ = writer.write_all(b"\x1b[1;1R").and_then(|_| writer.flush());
                            }
                        }
                        if bytes.is_empty() {
                            continue;
                        }
                        let chunk = output_process.output.lock().unwrap().push(&bytes);
                        sink(EngineEvent::Output(OutputEvent {
                            id: id.clone(),
                            chunk,
                        }));
                    }
                }
            }
        });
        let sink = self.sink.clone();
        thread::spawn(move || loop {
            let result = process.child.lock().unwrap().as_mut().unwrap().try_wait();
            match result {
                Ok(Some(status)) => {
                    let mut info = process.info.lock().unwrap();
                    info.status = "exited".into();
                    info.exit_code = Some(status.exit_code());
                    sink(EngineEvent::Changed(info.clone()));
                    drop(info);
                    process.writer.lock().unwrap().take();
                    process.master.lock().unwrap().take();
                    break;
                }
                Err(_) => break,
                Ok(None) => thread::sleep(Duration::from_millis(150)),
            }
        });
        Ok(info)
    }

    #[cfg(windows)]
    pub fn spawn_elevated(
        self: &Arc<Self>,
        shell: Shell,
        directory: &str,
    ) -> Result<SessionInfo, String> {
        use crate::admin::RemoteEvent;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err("Application is shutting down.".into());
        }
        if !Path::new(directory).is_absolute() || !Path::new(directory).is_dir() {
            return Err("Working directory must be an existing absolute path.".into());
        }
        {
            let processes = self.processes.lock().unwrap();
            let running = processes
                .values()
                .filter(|p| p.info.lock().unwrap().status == "running")
                .count();
            if running + self.pending.load(Ordering::SeqCst) >= SESSION_LIMIT {
                return Err("The limit of 32 running processes has been reached.".into());
            }
            self.pending.fetch_add(1, Ordering::SeqCst);
        }
        let result = (|| {
            let sequence = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
            let info = SessionInfo {
                id: uuid::Uuid::new_v4().to_string(),
                name: format!("{} {sequence:02} · Admin", shell.label()),
                shell,
                directory: directory.into(),
                permission: "administrator".into(),
                status: "starting".into(),
                pid: None,
                project_id: None,
                started_at: now(),
                exit_code: None,
            };
            let process = Arc::new(Process {
                info: Mutex::new(info),
                master: Mutex::new(None),
                writer: Mutex::new(None),
                child: Mutex::new(None),
                remote: Mutex::new(None),
                output: Mutex::new(OutputBuffer::default()),
                stopping: AtomicBool::new(false),
            });
            let target = process.clone();
            let sink = self.sink.clone();
            let (verified, remote) = crate::admin::start(
                shell,
                directory.into(),
                Arc::new(move |event| match event {
                    RemoteEvent::Output(bytes) => {
                        let chunk = target.output.lock().unwrap().push(&bytes);
                        let id = target.info.lock().unwrap().id.clone();
                        sink(EngineEvent::Output(OutputEvent { id, chunk }));
                    }
                    RemoteEvent::Error(message) => {
                        let bytes = format!("\r\n\x1b[31m[Elevated host: {message}]\x1b[0m\r\n");
                        let chunk = target.output.lock().unwrap().push(bytes.as_bytes());
                        let id = target.info.lock().unwrap().id.clone();
                        sink(EngineEvent::Output(OutputEvent { id, chunk }));
                    }
                    RemoteEvent::Exited(code) => {
                        let mut info = target.info.lock().unwrap();
                        info.status = "exited".into();
                        if code.is_some() {
                            info.exit_code = code;
                        }
                        sink(EngineEvent::Changed(info.clone()));
                    }
                }),
            )?;
            *process.remote.lock().unwrap() = Some(remote);
            let info = {
                let mut info = process.info.lock().unwrap();
                info.pid = verified.pid;
                if info.status == "starting" {
                    info.status = "running".into();
                }
                info.clone()
            };
            if self.shutting_down.load(Ordering::SeqCst) {
                if let Some(remote) = process.remote.lock().unwrap().as_ref() {
                    let _ = remote.stop();
                }
                return Err("Application was closed while awaiting Windows UAC.".into());
            }
            self.processes
                .lock()
                .unwrap()
                .insert(info.id.clone(), process);
            (self.sink)(EngineEvent::Changed(info.clone()));
            Ok(info)
        })();
        self.pending.fetch_sub(1, Ordering::SeqCst);
        result
    }

    fn process(&self, id: &str) -> Result<Arc<Process>, String> {
        self.processes
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| "Session no longer exists.".into())
    }

    pub fn write(&self, id: &str, data: &str) -> Result<(), String> {
        if data.len() > 1024 * 1024 {
            return Err("Input exceeds 1 MiB. Paste a smaller selection.".into());
        }
        let process = self.process(id)?;
        #[cfg(windows)]
        if let Some(remote) = process.remote.lock().unwrap().as_ref() {
            return remote.write(data);
        }
        let mut writer = process.writer.lock().unwrap();
        let writer = writer.as_mut().ok_or("This process has exited.")?;
        writer
            .write_all(data.as_bytes())
            .and_then(|_| writer.flush())
            .map_err(|e| format!("Cannot write to terminal: {e}"))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        if !(2..=1000).contains(&cols) || !(1..=500).contains(&rows) {
            return Err("Invalid terminal dimensions.".into());
        }
        let process = self.process(id)?;
        #[cfg(windows)]
        if let Some(remote) = process.remote.lock().unwrap().as_ref() {
            return remote.resize(cols, rows);
        }
        let master = process.master.lock().unwrap();
        if let Some(master) = master.as_ref() {
            master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| format!("Cannot resize terminal: {e}"))?;
        }
        Ok(())
    }

    pub fn output(&self, id: &str) -> Result<OutputSnapshot, String> {
        let process = self.process(id)?;
        let output = process.output.lock().unwrap();
        Ok(OutputSnapshot {
            chunks: output.chunks.iter().cloned().collect(),
            truncated: output.truncated,
        })
    }

    pub fn stop(&self, id: &str) -> Result<(), String> {
        let process = self.process(id)?;
        if process.info.lock().unwrap().status != "running" {
            return Ok(());
        }
        if process.stopping.swap(true, Ordering::SeqCst) {
            return Err("This process is already stopping.".into());
        }
        let result = (|| {
            #[cfg(windows)]
            if let Some(remote) = process.remote.lock().unwrap().as_ref() {
                return remote.stop();
            }
            let mut child = process.child.lock().unwrap();
            let child = child
                .as_mut()
                .ok_or("Terminal process handle is unavailable.")?;
            if child.try_wait().map_err(|e| e.to_string())?.is_some() {
                return Ok(());
            }
            // Use the owned live child handle to verify the PID before taskkill.
            // /T stops descendants too. This is cleanup, not Windows Job Object containment.
            #[cfg(windows)]
            if let Some(pid) = child.process_id() {
                use std::os::windows::process::CommandExt;
                let status = std::process::Command::new(system_executable("taskkill.exe"))
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .creation_flags(0x08000000)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                if matches!(status, Ok(s) if s.success()) {
                    return Ok(());
                }
            }
            child
                .kill()
                .map_err(|e| format!("Cannot stop process: {e}"))
        })();
        process.stopping.store(false, Ordering::SeqCst);
        result
    }

    pub fn close(&self, id: &str) -> Result<(), String> {
        self.stop(id)?;
        self.processes.lock().unwrap().remove(id);
        Ok(())
    }

    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let ids: Vec<_> = self.processes.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let _ = self.close(&id);
        }
    }
}

fn system_executable(executable: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join(executable)
}

fn shell_command(shell: Shell, command: Option<&str>) -> CommandBuilder {
    match shell {
        Shell::Powershell => {
            let executable = system_executable(r"WindowsPowerShell\v1.0\powershell.exe");
            let mut cmd = CommandBuilder::new(executable);
            cmd.args(["-NoLogo", "-NoProfile"]);
            if let Some(command) = command {
                cmd.arg("-Command");
                cmd.arg(format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding; & {{ {command}\n }}; $oluzaCommandSucceeded = $?; if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $oluzaCommandSucceeded) {{ exit 1 }}"));
            } else {
                cmd.args(["-NoExit", "-Command", "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $OutputEncoding = [Console]::OutputEncoding"]);
            }
            cmd
        }
        Shell::Cmd => {
            let mut cmd = CommandBuilder::new(system_executable("cmd.exe"));
            cmd.arg("/d");
            if let Some(command) = command {
                cmd.args(["/s", "/c", command]);
            }
            cmd
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn test_shell(shell: Shell) {
        let (tx, rx) = mpsc::channel();
        let engine = Engine::new(Arc::new(move |event| {
            let _ = tx.send(event);
        }));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine.spawn(shell, &root, None, None, None).unwrap();
        engine.resize(&session.id, 100, 25).unwrap();
        engine.write(&session.id, "echo OLUZA_PTY_OK\r").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut output = String::new();
        while std::time::Instant::now() < deadline {
            if let Ok(EngineEvent::Output(event)) = rx.recv_timeout(Duration::from_millis(200)) {
                output.push_str(&String::from_utf8_lossy(&event.chunk.data));
                if output.matches("OLUZA_PTY_OK").count() >= 2 {
                    break;
                }
            }
        }
        assert!(
            output.matches("OLUZA_PTY_OK").count() >= 2,
            "No interactive command result: {output}"
        );
        assert!(!engine.output(&session.id).unwrap().chunks.is_empty());
        engine.write(&session.id, "exit\r").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline && engine.list()[0].status == "running" {
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(engine.list()[0].status, "exited");
        engine.close(&session.id).unwrap();
        assert!(engine.list().is_empty());
    }

    #[test]
    fn powershell_interactive_conpty_lifecycle() {
        test_shell(Shell::Powershell);
    }
    #[test]
    fn cmd_interactive_conpty_lifecycle() {
        test_shell(Shell::Cmd);
    }

    #[test]
    fn project_output_exit_code_and_stop() {
        let engine = Engine::new(Arc::new(|_| {}));
        let root = std::env::temp_dir().to_string_lossy().into_owned();
        let session = engine
            .spawn(
                Shell::Powershell,
                &root,
                Some("Write-Output '项目 OLUZA_PROJECT_OK'; exit 7"),
                Some("project-test".into()),
                Some("Test".into()),
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline && engine.list()[0].status == "running" {
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(engine.list()[0].exit_code, Some(7));
        let output: Vec<u8> = engine
            .output(&session.id)
            .unwrap()
            .chunks
            .iter()
            .flat_map(|c| c.data.clone())
            .collect();
        assert!(String::from_utf8_lossy(&output).contains("项目 OLUZA_PROJECT_OK"));
        engine.close(&session.id).unwrap();
        let running = engine
            .spawn(
                Shell::Powershell,
                &root,
                Some("Start-Sleep -Seconds 120"),
                Some("project-test".into()),
                None,
            )
            .unwrap();
        engine.stop(&running.id).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline && engine.list()[0].status == "running" {
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(engine.list()[0].status, "exited");
        engine.shutdown();
    }
}
