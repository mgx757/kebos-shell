//! Freeing a port: which processes listen, which of them may be stopped, and
//! stopping one with the processes it started.
//! A process is refused when ending it would hurt the machine or this app, or
//! when this user has no right to end it. The front end words the reasons.
use crate::{
    error::{AppError, AppResult},
    health::webview_tree,
    platform::{self, Listener, ProcessAccess, ProcessEntry, ProcessProbe},
};
use serde::Serialize;
use std::collections::{BTreeSet, HashSet};

/// Why a process may not be stopped from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// PID 0 and 4: the idle process and the kernel.
    System,
    /// A Windows service, or something else that runs in session 0.
    Service,
    /// Another user's process, or an elevated one: Windows says access denied.
    AccessDenied,
    /// OLUZA Shell, its session host or its web view.
    ThisApp,
}

/// The machine as it is now, for the rules.
pub struct Machine<'a> {
    pub table: &'a [ProcessEntry],
    pub own_pid: u32,
    /// File name of this program; a second copy of it is the session host.
    pub own_exe: &'a str,
}

fn name_of(table: &[ProcessEntry], pid: u32) -> Option<&str> {
    table.iter().find(|e| e.pid == pid).map(|e| e.name.as_str())
}

/// The reason `pid` must not be stopped, if there is one.
pub fn refusal(pid: u32, machine: &Machine<'_>, probe: ProcessProbe) -> Option<Refusal> {
    if pid == 0 || pid == 4 {
        return Some(Refusal::System);
    }
    let entry = machine.table.iter().find(|e| e.pid == pid);
    let this_app = pid == machine.own_pid
        || entry.is_some_and(|e| e.name.eq_ignore_ascii_case(machine.own_exe))
        || webview_tree(machine.table, machine.own_pid).contains(&pid);
    if this_app {
        return Some(Refusal::ThisApp);
    }
    let service_child = entry
        .and_then(|e| name_of(machine.table, e.parent))
        .is_some_and(|parent| parent.eq_ignore_ascii_case("services.exe"));
    if probe.session == Some(0) || service_child {
        return Some(Refusal::Service);
    }
    (probe.access == ProcessAccess::Denied).then_some(Refusal::AccessDenied)
}

/// A process below another, by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Child {
    pub pid: u32,
    pub name: String,
}

/// Everything `pid` started and that still runs, nearest first.
pub fn descendants(table: &[ProcessEntry], pid: u32) -> Vec<Child> {
    let mut found: Vec<Child> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::from([pid]);
    let mut queue = vec![pid];
    while let Some(parent) = queue.pop() {
        for entry in table.iter().filter(|e| e.parent == parent) {
            if seen.insert(entry.pid) {
                found.push(Child {
                    pid: entry.pid,
                    name: entry.name.clone(),
                });
                queue.insert(0, entry.pid);
            }
        }
    }
    found
}

/// One listening port, for the Health page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortRow {
    pub port: u16,
    pub pid: u32,
    pub process: Option<String>,
    /// The session whose processes own the socket, if any.
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub refusal: Option<Refusal>,
}

/// What the confirmation shows before a process is stopped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopPlan {
    pub pid: u32,
    pub process: Option<String>,
    pub children: Vec<Child>,
    pub refusal: Option<Refusal>,
}

/// Who owns a process: a session id and its project id.
pub type Owner = (String, Option<String>);

/// The ports to list: each port and process once (a socket often listens on
/// IPv4 and IPv6), sorted by port.
pub fn rows(
    listeners: &[Listener],
    machine: &Machine<'_>,
    owner_of: impl Fn(u32) -> Option<Owner>,
    probe: impl Fn(u32) -> ProcessProbe,
) -> Vec<PortRow> {
    let unique: BTreeSet<(u16, u32)> = listeners.iter().map(|l| (l.port, l.pid)).collect();
    unique
        .into_iter()
        .map(|(port, pid)| {
            let owner = owner_of(pid);
            PortRow {
                port,
                pid,
                process: name_of(machine.table, pid).map(str::to_owned),
                session_id: owner.as_ref().map(|o| o.0.clone()),
                project_id: owner.and_then(|o| o.1),
                refusal: refusal(pid, machine, probe(pid)),
            }
        })
        .collect()
}

pub fn plan(pid: u32, machine: &Machine<'_>, probe: ProcessProbe) -> StopPlan {
    StopPlan {
        pid,
        process: name_of(machine.table, pid).map(str::to_owned),
        children: descendants(machine.table, pid),
        refusal: refusal(pid, machine, probe),
    }
}

/// Why a process may not be stopped, in the user's words.
pub fn refusal_text(reason: Refusal) -> &'static str {
    match reason {
        Refusal::System => "This is a Windows system process and cannot be stopped.",
        Refusal::Service => "This process belongs to a Windows service and cannot be stopped here.",
        Refusal::AccessDenied => {
            "Access denied: this process belongs to another user or runs elevated."
        }
        Refusal::ThisApp => "This process belongs to OLUZA Shell and cannot be stopped here.",
    }
}

fn refused(reason: Refusal) -> AppError {
    AppError::invalid(refusal_text(reason))
}

/// Stops `pid` and its children, if it still listens on `port` and the rules
/// allow it. The port check keeps a recycled PID from being stopped by mistake.
pub fn stop(
    pid: u32,
    port: u16,
    listeners: &[Listener],
    machine: &Machine<'_>,
    probe: ProcessProbe,
    kill: impl FnOnce(u32) -> bool,
) -> AppResult<()> {
    if !listeners.iter().any(|l| l.pid == pid && l.port == port) {
        return Err(AppError::not_found(
            "This process no longer listens on that port.",
        ));
    }
    if let Some(reason) = refusal(pid, machine, probe) {
        return Err(refused(reason));
    }
    if kill(pid) {
        Ok(())
    } else {
        Err(AppError::io("Windows could not stop this process."))
    }
}

/// The machine now, for callers that stop things for real.
pub fn current_table() -> Vec<ProcessEntry> {
    platform::process_table()
}

/// This program's file name, for spotting its session host.
pub fn own_exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pid: u32, parent: u32, name: &str) -> ProcessEntry {
        ProcessEntry {
            pid,
            parent,
            threads: 1,
            name: name.into(),
        }
    }

    fn table() -> Vec<ProcessEntry> {
        vec![
            entry(4, 0, "System"),
            entry(600, 4, "services.exe"),
            entry(700, 600, "spoolsv.exe"),
            entry(1000, 1, "oluza-shell.exe"),
            entry(1001, 1, "oluza-shell.exe"),
            entry(1100, 1000, "msedgewebview2.exe"),
            entry(1200, 1000, "pwsh.exe"),
            entry(1300, 1200, "node.exe"),
            entry(1400, 1300, "esbuild.exe"),
            entry(2000, 1, "python.exe"),
            entry(3000, 1, "admin-tool.exe"),
        ]
    }

    const OK: ProcessProbe = ProcessProbe {
        session: Some(1),
        access: ProcessAccess::Allowed,
    };

    fn check(pid: u32, probe: ProcessProbe) -> Option<Refusal> {
        let table = table();
        let machine = Machine {
            table: &table,
            own_pid: 1000,
            own_exe: "oluza-shell.exe",
        };
        refusal(pid, &machine, probe)
    }

    #[test]
    fn system_pids_are_refused_before_anything_else() {
        assert_eq!(check(0, OK), Some(Refusal::System));
        assert_eq!(check(4, OK), Some(Refusal::System));
    }

    #[test]
    fn the_app_its_session_host_and_its_web_view_are_refused() {
        assert_eq!(check(1000, OK), Some(Refusal::ThisApp));
        assert_eq!(check(1001, OK), Some(Refusal::ThisApp), "the session host");
        assert_eq!(check(1100, OK), Some(Refusal::ThisApp));
    }

    #[test]
    fn services_are_refused_by_session_or_by_parent() {
        let session_zero = ProcessProbe {
            session: Some(0),
            access: ProcessAccess::Allowed,
        };
        assert_eq!(check(2000, session_zero), Some(Refusal::Service));
        assert_eq!(
            check(700, OK),
            Some(Refusal::Service),
            "child of services.exe"
        );
    }

    #[test]
    fn another_users_or_elevated_process_is_access_denied() {
        let denied = ProcessProbe {
            session: Some(1),
            access: ProcessAccess::Denied,
        };
        assert_eq!(check(3000, denied), Some(Refusal::AccessDenied));
    }

    #[test]
    fn an_ordinary_process_of_this_user_may_be_stopped() {
        assert_eq!(check(2000, OK), None);
        // The tab's own shell tree is the user's.
        assert_eq!(check(1300, OK), None);
    }

    #[test]
    fn the_plan_lists_every_child_below_the_process() {
        let table = table();
        let machine = Machine {
            table: &table,
            own_pid: 1000,
            own_exe: "oluza-shell.exe",
        };
        let planned = plan(1200, &machine, OK);
        assert_eq!(planned.process.as_deref(), Some("pwsh.exe"));
        let pids: Vec<u32> = planned.children.iter().map(|c| c.pid).collect();
        assert_eq!(pids, [1300, 1400]);
        assert_eq!(planned.refusal, None);
        assert!(plan(2000, &machine, OK).children.is_empty());
    }

    #[test]
    fn rows_list_each_port_and_process_once_with_the_owner_and_reason() {
        let table = table();
        let machine = Machine {
            table: &table,
            own_pid: 1000,
            own_exe: "oluza-shell.exe",
        };
        let listeners = [
            Listener {
                port: 8080,
                pid: 1300,
            },
            Listener {
                port: 3000,
                pid: 2000,
            },
            Listener {
                port: 8080,
                pid: 1300,
            },
            Listener {
                port: 135,
                pid: 700,
            },
        ];
        let found = rows(
            &listeners,
            &machine,
            |pid| (pid == 1300).then(|| ("s1".to_string(), Some("p1".to_string()))),
            |_| OK,
        );
        let summary: Vec<_> = found
            .iter()
            .map(|r| (r.port, r.pid, r.session_id.as_deref(), r.refusal))
            .collect();
        assert_eq!(
            summary,
            [
                (135, 700, None, Some(Refusal::Service)),
                (3000, 2000, None, None),
                (8080, 1300, Some("s1"), None),
            ]
        );
        assert_eq!(found[2].project_id.as_deref(), Some("p1"));
        assert_eq!(found[1].process.as_deref(), Some("python.exe"));
    }

    #[test]
    fn stopping_checks_the_port_and_the_rules_before_it_kills() {
        let table = table();
        let machine = Machine {
            table: &table,
            own_pid: 1000,
            own_exe: "oluza-shell.exe",
        };
        let listeners = [
            Listener {
                port: 3000,
                pid: 2000,
            },
            Listener { port: 9000, pid: 4 },
        ];
        let never = |_: u32| -> bool { panic!("must not kill") };
        // The pid no longer holds that port.
        assert!(stop(2000, 3001, &listeners, &machine, OK, never).is_err());
        // Refused by the rules.
        let message = stop(4, 9000, &listeners, &machine, OK, never).unwrap_err();
        assert!(message.to_string().contains("system"), "{message}");
        // Allowed: the kill runs for that pid.
        let mut killed = None;
        stop(2000, 3000, &listeners, &machine, OK, |pid| {
            killed = Some(pid);
            true
        })
        .unwrap();
        assert_eq!(killed, Some(2000));
        // A failed kill is an error.
        assert!(stop(2000, 3000, &listeners, &machine, OK, |_| false).is_err());
    }

    /// A real listener in another process: stopping it frees the port.
    #[cfg(windows)]
    #[test]
    fn stopping_a_test_listener_frees_its_port() {
        use std::{
            net::TcpListener,
            process::Stdio,
            time::{Duration, Instant},
        };
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let script = format!(
            "$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,{port});$l.Start();Start-Sleep 60"
        );
        let mut child = platform::background_command("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let holds = |listeners: &[Listener]| listeners.iter().any(|l| l.port == port);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut listeners = platform::ports().listening().unwrap();
        while !holds(&listeners) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            listeners = platform::ports().listening().unwrap();
        }
        assert!(holds(&listeners), "the listener never came up");
        let table = platform::process_table();
        let machine = Machine {
            table: &table,
            own_pid: std::process::id(),
            own_exe: &own_exe_name(),
        };
        let owner = listeners.iter().find(|l| l.port == port).unwrap().pid;
        assert_eq!(owner, pid);
        let result = stop(
            owner,
            port,
            &listeners,
            &machine,
            platform::process_probe(owner),
            platform::kill_tree,
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while holds(&platform::ports().listening().unwrap()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let freed = !holds(&platform::ports().listening().unwrap());
        let _ = child.kill();
        let _ = child.wait();
        result.unwrap();
        assert!(freed, "the port is still held");
    }
}
