use super::*;
use crate::{
    engine::Block,
    mcp::{
        approval::Approvals,
        tools::{tests::info, Holder, PortView, ProjectView, SessionView},
    },
    models::Shell,
};
use parking_lot::Mutex;
use serde_json::json;
use std::time::Duration;

/// What the user does when asked.
#[derive(Clone, Copy)]
enum User {
    Allows,
    Denies,
    /// A real approval queue with a short wait that nobody answers.
    Ignores,
    /// Allows, but the shell starts a command meanwhile.
    AllowsWhileItGetsBusy,
    /// Other requests fill the queue first.
    Busy,
    /// The agent's last request was denied a moment ago.
    Paused,
    /// Allows, but the user starts `ssh` in the tab meanwhile.
    AllowsWhileSshStarts,
    /// Allows, but the port's process starts another child meanwhile.
    AllowsWhileTheTreeGrows,
}

struct Actions {
    on: bool,
    read_ssh: bool,
    user: User,
    ready: Mutex<bool>,
    /// What runs inside the shell; `None` when it can't be told.
    inner: Mutex<Option<Vec<String>>>,
    /// Processes each port holder started.
    children: Mutex<usize>,
    asked: Mutex<Vec<Request>>,
    written: Mutex<Vec<(String, String)>>,
    started: Mutex<Vec<String>>,
    stopped: Mutex<Vec<(u32, u16)>>,
    holders: Vec<(u32, Option<&'static str>)>,
}

impl Actions {
    fn new(user: User) -> Self {
        Self {
            on: true,
            read_ssh: true,
            user,
            ready: Mutex::new(true),
            inner: Mutex::new(Some(Vec::new())),
            children: Mutex::new(2),
            asked: Mutex::default(),
            written: Mutex::default(),
            started: Mutex::default(),
            stopped: Mutex::default(),
            holders: vec![(4242, None)],
        }
    }
}

impl Source for Actions {
    fn sessions(&self) -> Vec<SessionView> {
        let view = |id, permission, shell| {
            let mut info = info(id, permission, SessionStatus::Running);
            info.shell = shell;
            SessionView {
                info,
                idle: true,
                attention: false,
                branch: None,
            }
        };
        vec![
            view("user", Permission::User, Shell::Powershell),
            view("admin", Permission::Administrator, Shell::Powershell),
            view("remote", Permission::User, Shell::Ssh("host".into())),
        ]
    }
    fn output_tail(&self, _: &str, _: usize) -> Option<Vec<u8>> {
        None
    }
    fn block(&self, _: &str, _: bool) -> Option<Block> {
        None
    }
    fn projects(&self) -> Vec<ProjectView> {
        let running = info("p-run", Permission::User, SessionStatus::Running);
        vec![
            ProjectView {
                id: "a".into(),
                name: "api".into(),
                directory: r"C:\api".into(),
                command: "npm run dev -- --port 3000".into(),
                variables: 2,
                session: None,
            },
            ProjectView {
                id: "w".into(),
                name: "web".into(),
                directory: r"C:\web".into(),
                command: "npm start".into(),
                variables: 0,
                session: Some(running),
            },
        ]
    }
    fn ports(&self) -> Result<Vec<PortView>, String> {
        Ok(Vec::new())
    }
    fn secrets(&self) -> Vec<String> {
        Vec::new()
    }
    fn read_ssh(&self) -> bool {
        self.read_ssh
    }
    fn actions_allowed(&self) -> bool {
        self.on
    }
    fn tab_of(&self, pid: u32) -> Option<String> {
        (pid == 7).then(|| "Claude tab".into())
    }
    fn ask(&self, request: Request) -> Decision {
        self.asked.lock().push(request.clone());
        match self.user {
            User::Allows => Decision::Allowed,
            User::Denies => Decision::Denied,
            User::Busy => Decision::QueueFull,
            User::Paused => Decision::Paused { seconds: 30 },
            User::AllowsWhileItGetsBusy => {
                *self.ready.lock() = false;
                Decision::Allowed
            }
            User::AllowsWhileSshStarts => {
                *self.inner.lock() = Some(vec!["ssh.exe".into()]);
                Decision::Allowed
            }
            User::AllowsWhileTheTreeGrows => {
                *self.children.lock() += 1;
                Decision::Allowed
            }
            User::Ignores => {
                let approvals =
                    Approvals::with_waits(Duration::from_millis(50), Duration::from_secs(5));
                approvals.attach(Box::new(|_| {}));
                approvals.ask(request)
            }
        }
    }
    fn ready_for_command(&self, _: &str) -> bool {
        *self.ready.lock()
    }
    fn inner_programs(&self, _: &str) -> Option<Vec<String>> {
        self.inner.lock().clone()
    }
    fn write_command(&self, id: &str, line: &str) -> Result<(), String> {
        self.written.lock().push((id.into(), line.into()));
        Ok(())
    }
    fn start_project(&self, id: &str) -> Result<(), String> {
        self.started.lock().push(id.into());
        Ok(())
    }
    fn port_holders(&self, _: u16) -> Result<Vec<Holder>, String> {
        Ok(self
            .holders
            .iter()
            .map(|(pid, refusal)| Holder {
                pid: *pid,
                process: Some("node.exe".into()),
                children: *self.children.lock(),
                refusal: refusal.map(str::to_owned),
            })
            .collect())
    }
    fn stop_port_holder(&self, pid: u32, port: u16) -> Result<(), String> {
        self.stopped.lock().push((pid, port));
        Ok(())
    }
}

fn message(outcome: Outcome) -> String {
    match outcome {
        Outcome::Done { text } => text,
        Outcome::Failed { message } => message,
    }
}

fn run(source: &Actions, session: &str, command: &str) -> (String, bool) {
    let (outcome, verdict) = call(
        source,
        7,
        "run_command",
        &json!({"session_id": session, "command": command}),
    );
    (message(outcome), verdict.allowed)
}

#[test]
fn an_approved_command_is_written_exactly_once_with_the_agents_tab_shown() {
    let source = Actions::new(User::Allows);
    let (text, allowed) = run(&source, "user", "echo mcp-ok");
    assert!(allowed, "{text}");
    assert_eq!(
        *source.written.lock(),
        [("user".to_string(), "echo mcp-ok".to_string())]
    );
    let asked = source.asked.lock();
    assert_eq!(asked[0].tab.as_deref(), Some("Claude tab"));
    assert_eq!(asked[0].tool, "run_command");
    assert_eq!(asked[0].target, "tab user");
    assert_eq!(asked[0].detail, "echo mcp-ok");
}

#[test]
fn a_busy_session_is_refused_before_the_user_is_asked() {
    let source = Actions::new(User::Allows);
    *source.ready.lock() = false;
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed && text.contains("busy"), "{text}");
    assert!(source.asked.lock().is_empty());
    assert!(source.written.lock().is_empty());
}

#[test]
fn a_session_that_gets_busy_while_the_user_reads_is_refused() {
    let source = Actions::new(User::AllowsWhileItGetsBusy);
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed && text.contains("busy"), "{text}");
    assert!(source.written.lock().is_empty());
}

#[test]
fn administrator_and_ssh_sessions_are_refused_even_with_ssh_reading_on() {
    let source = Actions::new(User::Allows);
    assert!(source.read_ssh);
    let (text, allowed) = run(&source, "admin", "dir");
    assert!(!allowed);
    assert_eq!(text, NO_SESSION);
    let (text, allowed) = run(&source, "remote", "dir");
    assert!(!allowed && text.contains("SSH"), "{text}");
    assert!(source.asked.lock().is_empty());
    assert!(source.written.lock().is_empty());
}

#[test]
fn multi_line_long_empty_and_disguised_commands_are_refused() {
    let source = Actions::new(User::Allows);
    let long = "x".repeat(MAX_COMMAND + 1);
    for command in [
        "dir\nrm -r C:\\",
        "dir\r",
        "dir\r\n",
        long.as_str(),
        "",
        "   ",
        "echo \x1b[2Jhi",
        "echo \x03",
        "echo \t hi",
        "echo safe \u{202e}fdm.exe",
        "echo a\u{2028}b",
        "echo a\u{2029}b",
    ] {
        let (_, allowed) = run(&source, "user", command);
        assert!(!allowed, "{command:?}");
    }
    // Hidden or padding characters: format characters (Cf) and whitespace
    // other than U+0020.
    for hidden in [
        '\u{061c}',
        '\u{200b}',
        '\u{200c}',
        '\u{200d}',
        '\u{2060}',
        '\u{feff}',
        '\u{00ad}',
        '\u{180e}',
        '\u{e0001}',
        '\u{e0041}',
        '\u{e007f}',
        '\u{00a0}',
        '\u{2000}',
        '\u{2005}',
        '\u{200a}',
        '\u{3000}',
        '\u{202f}',
        '\u{205f}',
        '\u{1680}',
        '\u{0085}',
    ] {
        let command = format!("git status{hidden}; del x");
        let (_, allowed) = run(&source, "user", &command);
        assert!(!allowed, "{command:?}");
    }
    assert!(source.asked.lock().is_empty());
    // Ordinary text in any script still passes.
    for command in [
        "echo مرحبا بالعالم",
        "echo 日本語",
        "git commit -m \"ça va\"",
    ] {
        let (text, allowed) = run(&source, "user", command);
        assert!(allowed, "{command}: {text}");
    }
    // Exactly 2,000 characters, counted as characters, not bytes.
    let (text, allowed) = run(&source, "user", &"é".repeat(MAX_COMMAND));
    assert!(allowed, "{text}");
}

#[test]
fn no_answer_within_the_wait_is_a_denial_and_nothing_runs() {
    let source = Actions::new(User::Ignores);
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed);
    assert!(text.contains("Timed out"), "{text}");
    assert!(source.written.lock().is_empty());
}

#[test]
fn a_denial_says_so_and_nothing_runs() {
    let source = Actions::new(User::Denies);
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed);
    assert_eq!(text, "Denied by the user.");
    assert!(source.written.lock().is_empty());
}

#[test]
fn a_full_queue_is_refused_with_a_clear_message_and_nothing_runs() {
    let source = Actions::new(User::Busy);
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed);
    assert!(text.contains("already wait"), "{text}");
    assert!(source.written.lock().is_empty());
}

#[test]
fn a_paused_agent_is_told_how_long_and_nothing_runs() {
    let source = Actions::new(User::Paused);
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed);
    assert!(
        text.contains("paused") && text.contains("30 seconds"),
        "{text}"
    );
    assert!(source.written.lock().is_empty());
}

#[test]
fn with_actions_off_nothing_is_asked() {
    let mut source = Actions::new(User::Allows);
    source.on = false;
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed && text.contains("Allow actions"), "{text}");
    let (_, verdict) = call(&source, 7, "free_port", &json!({"port": 3000}));
    assert!(!verdict.allowed);
    assert!(source.asked.lock().is_empty());
}

#[test]
fn projects_start_and_stop_by_name_only_when_that_makes_sense() {
    let source = Actions::new(User::Allows);
    let (outcome, verdict) = call(&source, 7, "start_project", &json!({"name": "api"}));
    assert!(verdict.allowed, "{}", message(outcome));
    assert_eq!(*source.started.lock(), ["a"]);
    // Already running, not running, unknown, extra arguments.
    for (tool, args) in [
        ("start_project", json!({"name": "web"})),
        ("stop_project", json!({"name": "api"})),
        ("start_project", json!({"name": "nope"})),
        ("start_project", json!({"name": "api", "x": 1})),
    ] {
        let (_, verdict) = call(&source, 7, tool, &args);
        assert!(!verdict.allowed, "{tool} {args}");
    }
    assert_eq!(source.asked.lock().len(), 1);
}

#[test]
fn a_shell_with_a_program_inside_is_refused_before_asking_and_before_writing() {
    // ssh already runs in the tab: refused without a dialog.
    let source = Actions::new(User::Allows);
    *source.inner.lock() = Some(vec!["ssh.exe".into()]);
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed);
    assert!(text.contains("inside this tab's shell"), "{text}");
    assert!(source.asked.lock().is_empty());
    // Unknown counts as refused.
    *source.inner.lock() = None;
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed && text.contains("can't be checked"), "{text}");
    // The user starts ssh while the dialog is open: nothing is written.
    let source = Actions::new(User::AllowsWhileSshStarts);
    let (text, allowed) = run(&source, "user", "dir");
    assert!(!allowed, "{text}");
    assert_eq!(source.asked.lock().len(), 1);
    assert!(source.written.lock().is_empty());
}

#[test]
fn programs_inside_a_shell_leave_out_the_shell_its_launcher_and_console_hosts() {
    let entry = |pid, parent, name: &str| ProcessEntry {
        pid,
        parent,
        threads: 1,
        name: name.into(),
    };
    // PowerShell alone, with its console host.
    let table = [entry(10, 1, "powershell.exe"), entry(11, 10, "conhost.exe")];
    assert!(programs_inside(&table, 10).is_empty());
    // Git Bash: the launcher, then the real bash. ssh under the real bash counts.
    let table = [
        entry(20, 1, "bash.exe"),
        entry(21, 20, "bash.exe"),
        entry(22, 21, "ssh.exe"),
    ];
    assert_eq!(programs_inside(&table, 20), ["ssh.exe"]);
    assert!(programs_inside(&table[..2], 20).is_empty());
    // A nested shell, wsl, sudo: anything below the shell.
    let table = [
        entry(30, 1, "pwsh.exe"),
        entry(31, 30, "wsl.exe"),
        entry(32, 30, "PowerShell.exe"),
        entry(33, 32, "gsudo.exe"),
    ];
    let mut inside = programs_inside(&table, 30);
    inside.sort();
    assert_eq!(inside, ["PowerShell.exe", "gsudo.exe", "wsl.exe"]);
    // A second same-name child of a shell that is not a launcher still counts:
    // only one is taken for the shell itself.
    let table = [
        entry(40, 1, "bash.exe"),
        entry(41, 40, "bash.exe"),
        entry(42, 40, "bash.exe"),
    ];
    assert_eq!(programs_inside(&table, 40).len(), 1);
}

#[test]
fn start_project_shows_the_command_and_its_variables() {
    let source = Actions::new(User::Allows);
    let (outcome, verdict) = call(&source, 7, "start_project", &json!({"name": "api"}));
    assert!(verdict.allowed, "{}", message(outcome));
    let detail = source.asked.lock()[0].detail.clone();
    assert_eq!(
        detail,
        "Start api in C:\\api\nRuns: npm run dev -- --port 3000\nIts 2 environment variables apply."
    );
}

#[test]
fn free_port_stops_nothing_when_more_would_stop_than_was_shown() {
    let source = Actions::new(User::AllowsWhileTheTreeGrows);
    let (outcome, verdict) = call(&source, 7, "free_port", &json!({"port": 3000}));
    assert!(!verdict.allowed);
    assert!(message(outcome).contains("More processes would stop"));
    assert!(source.stopped.lock().is_empty());
}

#[test]
fn free_port_follows_the_refusal_rules_and_asks_first() {
    let source = Actions::new(User::Allows);
    let (outcome, verdict) = call(&source, 7, "free_port", &json!({"port": 3000}));
    assert!(verdict.allowed, "{}", message(outcome));
    assert_eq!(*source.stopped.lock(), [(4242, 3000)]);
    assert!(source.asked.lock()[0]
        .detail
        .contains("node.exe (PID 4242) and 2"));

    let mut refused = Actions::new(User::Allows);
    refused.holders = vec![(4, Some("This is a Windows system process."))];
    let (outcome, verdict) = call(&refused, 7, "free_port", &json!({"port": 445}));
    assert!(!verdict.allowed);
    assert!(message(outcome).contains("system process"));
    assert!(refused.asked.lock().is_empty() && refused.stopped.lock().is_empty());

    for port in [json!(0), json!(65536), json!("80"), json!(-1)] {
        let (_, verdict) = call(&source, 7, "free_port", &json!({ "port": port }));
        assert!(!verdict.allowed, "{port}");
    }
}

fn checkpoint_call(source: &Actions, args: serde_json::Value) -> (String, bool) {
    let (outcome, verdict) = call(source, 7, "create_checkpoint", &args);
    (message(outcome), verdict.allowed)
}

#[test]
fn a_checkpoint_is_refused_before_asking_where_there_is_nothing_to_save() {
    let source = Actions::new(User::Allows);
    // SSH, hidden and unknown sessions, and bad labels: nobody is asked.
    for args in [
        json!({"session_id": "remote"}),
        json!({"session_id": "admin"}),
        json!({"session_id": "nope"}),
        json!({"session_id": "user", "label": "x".repeat(101)}),
        json!({"session_id": "user", "label": "a\u{202e}b"}),
        json!({"session_id": "user", "label": 5}),
    ] {
        let (text, allowed) = checkpoint_call(&source, args.clone());
        assert!(!allowed, "{args}: {text}");
    }
    assert!(source.asked.lock().is_empty());
}

#[test]
fn a_checkpoint_outside_a_repository_is_refused_without_asking() {
    let source = Actions::new(User::Allows);
    // The fake's sessions sit in C:\work; it is not a repository on a runner.
    if crate::git_info::find(std::path::Path::new(r"C:\work")).is_some() {
        println!("SKIPPED: C:\\work is a repository here");
        return;
    }
    let (text, allowed) = checkpoint_call(
        &source,
        json!({"session_id": "user", "label": "before refactor"}),
    );
    assert!(!allowed);
    assert!(text.contains("not in a Git repository"), "{text}");
    assert!(source.asked.lock().is_empty());
}

#[test]
fn a_checkpoint_needs_actions_on() {
    let mut source = Actions::new(User::Allows);
    source.on = false;
    let (text, allowed) = checkpoint_call(&source, json!({"session_id": "user"}));
    assert!(!allowed);
    assert!(text.contains("Actions are off"), "{text}");
}
