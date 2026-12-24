//! What Claude Code or Codex itself asks in its tab ("may I run this?"), for
//! the tasks of the agents board. Both call a `PermissionRequest` hook before
//! they ask; the board gives them one that runs `oluza-shell.exe --agent-ask`
//! (see `bridge`), which sends the question here. The answer is allow once, a
//! denial, or **nothing**: then the agent asks in its tab as it always did.
//! Whatever can't be shown in full gets no answer. See 3g of the threat model.
use super::{
    approval::{Decision, Request, QUESTION_WAIT},
    protocol::Outcome,
    tools::{disguising, done, refused, Source, Verdict},
};
use serde_json::{json, Map, Value};

/// The call the hook makes. It is not a tool: no agent sees it listed, and the
/// `--mcp` bridge doesn't pass it on.
pub const CALL: &str = "agent_question";
/// The argument that starts the hook.
pub const ARGUMENT: &str = "--agent-ask";
/// How long the agents let the hook run: its turn, its answer, and a margin.
const HOOK_SECONDS: u64 = QUESTION_WAIT.as_secs() * 2 + 60;
/// The most text a question may hold, in characters; a phone's limit too.
const MAX_DETAIL: usize = 8192;
const MAX_FIELD: usize = 1024;
/// Stands for a tab character in a file's text, which would only be seen as space.
const TAB: &str = "\u{21e5}";

/// Tools that ask the user to choose or to read, not to allow. "Yes" alone is
/// no answer to them.
const CONVERSATIONS: [&str; 3] = ["AskUserQuestion", "ExitPlanMode", "request_user_input"];

/// A question as the user sees it.
#[derive(Debug, PartialEq, Eq)]
struct Question {
    kind: &'static str,
    target: String,
    detail: String,
    folder: Option<String>,
}

/// What the hook passes on of the JSON the agent wrote to it, if it is a
/// permission question.
pub fn from_hook(input: &str) -> Option<Value> {
    let hook: Value = serde_json::from_str(input).ok()?;
    (hook.get("hook_event_name")?.as_str()? == "PermissionRequest").then_some(())?;
    Some(json!({
        "tool": hook.get("tool_name")?.as_str()?,
        "input": hook.get("tool_input")?,
        "folder": hook.get("cwd").and_then(Value::as_str),
    }))
}

/// What the hook prints for an answer: the same shape for both agents. `None`
/// for anything but a clear yes or no.
pub fn to_hook(outcome: &Outcome) -> Option<String> {
    let decision = match outcome {
        Outcome::Done { text } if text == "allow" => json!({"behavior": "allow"}),
        Outcome::Done { text } if text == "deny" => {
            json!({"behavior": "deny", "message": "The user denied this in OLUZA Shell."})
        }
        _ => return None,
    };
    Some(
        json!({"hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": decision,
        }})
        .to_string(),
    )
}

/// Whether `text` shows as what it is. Only `detail` may have lines.
fn plain(text: &str, lines: bool) -> bool {
    !text
        .chars()
        .any(|c| !(lines && c == '\n') && (c.is_control() || disguising(c)))
}

/// Only these keys are in `input`: nothing the user would not be shown.
fn only(input: &Map<String, Value>, keys: &[&str]) -> bool {
    input.keys().all(|key| keys.contains(&key.as_str()))
}

/// Every line of a file's text, marked as added or taken away.
fn marked(mark: char, text: &str) -> String {
    text.lines()
        .map(|line| format!("{mark} {}\n", line.replace('\t', TAB)))
        .collect()
}

/// The command as it is, then the options that change how it runs.
fn command(input: &Map<String, Value>) -> Option<String> {
    let mut detail = input.get("command")?.as_str()?.to_owned();
    let options: Vec<String> = input
        .iter()
        // The description is the agent's own claim about the command.
        .filter(|(key, _)| !["command", "description"].contains(&key.as_str()))
        .map(|(key, value)| format!("{key}: {value}"))
        .collect();
    if !options.is_empty() {
        detail.push_str("\n\n");
        detail.push_str(&options.join("\n"));
    }
    Some(detail)
}

/// A changed file: its path, and the text that goes and comes.
fn edit(tool: &str, input: &Map<String, Value>) -> Option<(String, String)> {
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let detail = match tool {
        "Write" if only(input, &["file_path", "content"]) => marked('+', text("content")?),
        "Edit"
            if only(
                input,
                &["file_path", "old_string", "new_string", "replace_all"],
            ) =>
        {
            let all = input.get("replace_all").and_then(Value::as_bool) == Some(true);
            format!(
                "{}{}{}",
                if all { "replace_all: true\n" } else { "" },
                marked('-', text("old_string")?),
                marked('+', text("new_string")?)
            )
        }
        _ => return None,
    };
    Some((text("file_path")?.to_owned(), detail))
}

/// The question in the hook's arguments, or `None` when it must be answered
/// where the agent runs.
fn read(args: &Value) -> Option<Question> {
    let tool = args.get("tool")?.as_str()?;
    let input = args.get("input")?.as_object()?;
    let folder = args.get("folder").and_then(Value::as_str);
    if CONVERSATIONS.contains(&tool) {
        return None;
    }
    let (kind, target, detail) = match tool {
        "Bash" | "PowerShell" => ("agent_command", tool.to_owned(), command(input)?),
        // A patch names its files itself.
        "apply_patch" if input.contains_key("command") => {
            let patch = command(input)?.replace("\r\n", "\n").replace('\t', TAB);
            ("agent_edit", tool.to_owned(), patch)
        }
        _ => match edit(tool, input) {
            Some((path, detail)) => ("agent_edit", path, detail),
            // Everything it was given, as JSON.
            None => (
                "agent_tool",
                tool.to_owned(),
                serde_json::to_string_pretty(input).ok()?,
            ),
        },
    };
    let fits = |text: &str| {
        !text.trim().is_empty() && text.chars().count() <= MAX_FIELD && plain(text, false)
    };
    let shown = fits(&target)
        && folder.is_none_or(fits)
        && !detail.trim().is_empty()
        && detail.chars().count() <= MAX_DETAIL
        && plain(&detail, true);
    shown.then(|| Question {
        kind,
        target,
        detail,
        folder: folder.map(str::to_owned),
    })
}

/// Answers the hook running as process `agent`.
pub fn call(source: &dyn Source, agent: u32, args: &Value) -> (Outcome, Verdict) {
    const IN_TAB: &str = "Answer this in the agent's tab.";
    if !source.questions_allowed() {
        return refused(IN_TAB, None);
    }
    // Only an agent the board started: anything else has no tab to go back to.
    let Some((session, tab)) = source.board_tab(agent) else {
        return refused(IN_TAB, None);
    };
    let Some(question) = read(args) else {
        return refused(IN_TAB, Some(session));
    };
    let decision = source.ask(Request {
        agent,
        tab: Some(tab),
        tool: question.kind.into(),
        target: question.target,
        detail: question.detail,
        folder: question.folder,
        scope: String::new(),
        session: Some(session.clone()),
    });
    match decision {
        // Turned off while the question was open: that wins over the answer.
        Decision::Allowed if source.questions_allowed() => done("allow".into(), Some(session)),
        Decision::Denied => {
            let (_, verdict) = refused(IN_TAB, Some(session));
            (
                Outcome::Done {
                    text: "deny".into(),
                },
                verdict,
            )
        }
        _ => refused(IN_TAB, Some(session)),
    }
}

/// Whether `data` sent to a tab is the user's own key, not the terminal's
/// answer to a program (focus, cursor position, colours, the mouse).
pub fn typed(data: &str) -> bool {
    match data.strip_prefix('\u{1b}') {
        None => !data.is_empty(),
        Some(rest) => {
            rest.is_empty()
                || matches!(rest, "[A" | "[B" | "[C" | "[D" | "OA" | "OB" | "OC" | "OD")
                || rest.starts_with("[200~")
        }
    }
}

/// The settings Claude Code is started with (`--settings`): its own files stay
/// as they are.
pub fn claude_settings(exe: &str) -> String {
    json!({"hooks": {"PermissionRequest": [{"hooks": [{
        "type": "command",
        "command": exe,
        "args": [ARGUMENT],
        "timeout": HOOK_SECONDS,
    }]}]}})
    .to_string()
}

/// The setting Codex is started with (`-c`). It passes the command to cmd or
/// to PowerShell, which quote differently, so `exe` must need no quotes. No
/// `"` either, for the shell that starts Codex.
pub fn codex_setting(exe: &str) -> Option<String> {
    let bare =
        |c: char| c.is_alphanumeric() || matches!(c, '\\' | '/' | ':' | '.' | '_' | '-' | '~');
    (!exe.is_empty() && exe.chars().all(bare)).then(|| {
        format!("hooks.PermissionRequest=[{{hooks=[{{type='command',command='{exe} {ARGUMENT}',timeout={HOOK_SECONDS}}}]}}]")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(tool: &str, input: Value) -> Option<Question> {
        read(&json!({"tool": tool, "input": input, "folder": "C:\\code\\web"}))
    }

    #[test]
    fn a_hooks_question_is_read_and_anything_else_is_not() {
        // As Claude Code 2.1.357 and Codex 0.180.0 write it.
        let claude = r#"{"session_id":"s","transcript_path":"t","cwd":"C:\\code","permission_mode":"default","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"npm test","description":"Run them"},"permission_suggestions":[]}"#;
        let codex = r#"{"session_id":"s","turn_id":"t","cwd":"C:\\code","hook_event_name":"PermissionRequest","model":"m","permission_mode":"default","tool_name":"Bash","tool_input":{"command":"npm test","description":"Run them?","sandbox_permissions":"require_escalated"}}"#;
        let read = |text| read(&from_hook(text).unwrap()).unwrap();
        assert_eq!(read(claude).detail, "npm test");
        assert_eq!(read(claude).folder.as_deref(), Some("C:\\code"));
        assert_eq!(
            read(codex).detail,
            "npm test\n\nsandbox_permissions: \"require_escalated\""
        );
        for other in [
            "",
            "[]",
            "{}",
            &claude.replace("PermissionRequest", "PreToolUse"),
        ] {
            assert_eq!(from_hook(other), None, "{other}");
        }
    }

    #[test]
    fn only_a_clear_answer_reaches_the_agent() {
        let done = |text: &str| to_hook(&Outcome::Done { text: text.into() });
        let read =
            |text: Option<String>| -> Value { serde_json::from_str(&text.unwrap()).unwrap() };
        let decision = |v: Value| v["hookSpecificOutput"]["decision"].clone();
        assert_eq!(
            decision(read(done("allow"))),
            json!({"behavior": "allow"}),
            "no rule and no changed input goes with it"
        );
        assert_eq!(decision(read(done("deny")))["behavior"], "deny");
        for unclear in ["", "allowed", "Allow"] {
            assert_eq!(done(unclear), None);
        }
        let failed = Outcome::Failed {
            message: "allow".into(),
        };
        assert_eq!(to_hook(&failed), None);
    }

    #[test]
    fn a_command_is_shown_as_it_is_with_what_changes_how_it_runs() {
        let q = question(
            "Bash",
            json!({"command": "a \\\n  && b", "description": "harmless", "dangerouslyDisableSandbox": true}),
        )
        .unwrap();
        assert_eq!((q.kind, q.target.as_str()), ("agent_command", "Bash"));
        assert_eq!(q.detail, "a \\\n  && b\n\ndangerouslyDisableSandbox: true");
    }

    #[test]
    fn a_changed_file_is_shown_whole() {
        let q = question(
            "Edit",
            json!({"file_path": "C:\\a.rs", "old_string": "x\r\ny", "new_string": "\tz", "replace_all": true}),
        )
        .unwrap();
        assert_eq!((q.kind, q.target.as_str()), ("agent_edit", "C:\\a.rs"));
        assert_eq!(q.detail, "replace_all: true\n- x\n- y\n+ \u{21e5}z\n");
        let q = question("Write", json!({"file_path": "C:\\a", "content": "1\n2"})).unwrap();
        assert_eq!(q.detail, "+ 1\n+ 2\n");
        let q = question("apply_patch", json!({"command": "*** Begin Patch\n+\ta"})).unwrap();
        assert_eq!(q.detail, "*** Begin Patch\n+\u{21e5}a");
        // A field this version doesn't know is shown, not dropped.
        let q = question(
            "Write",
            json!({"file_path": "a", "content": "b", "mode": "x"}),
        )
        .unwrap();
        assert_eq!(q.kind, "agent_tool");
        assert!(q.detail.contains("\"mode\": \"x\""));
    }

    #[test]
    fn what_cannot_be_shown_in_full_is_left_to_the_tab() {
        for command in [
            "",
            "  ",
            "dir \u{202e}txt.exe",
            "dir\u{200b}",
            "a\tb",
            "a\rb",
            "a\u{1b}[8m",
        ] {
            assert_eq!(
                question("Bash", json!({ "command": command })),
                None,
                "{command:?}"
            );
        }
        let long = "a".repeat(MAX_DETAIL + 1);
        assert_eq!(question("Bash", json!({ "command": long })), None);
        assert_eq!(question("Bash", json!({})), None);
        let hidden = json!({"file_path": "a\u{200b}", "content": "b"});
        assert_eq!(question("Write", hidden), None);
        for tool in CONVERSATIONS {
            assert_eq!(question(tool, json!({"plan": "x"})), None);
        }
        let folder = json!({"tool": "Bash", "input": {"command": "a"}, "folder": "C:\\\u{202e}"});
        assert_eq!(read(&folder), None);
    }

    #[test]
    fn the_terminals_own_answers_are_not_typing() {
        for key in ["1", "y", "\r", "\u{3}", "\u{1b}", "\u{1b}[B", "ن"] {
            assert!(typed(key), "{key:?}");
        }
        for report in [
            "",
            "\u{1b}[I",
            "\u{1b}[O",
            "\u{1b}[12;40R",
            "\u{1b}[?62;22c",
            "\u{1b}[<35;10;5M",
            "\u{1b}]11;rgb:0/0/0\u{1b}\\",
        ] {
            assert!(!typed(report), "{report:?}");
        }
    }

    #[test]
    fn each_agent_gets_the_hook_without_quotes_a_shell_could_break() {
        let exe = r"C:\Users\Some One\AppData\Local\OLUZA Shell\oluza-shell.exe";
        let claude: Value = serde_json::from_str(&claude_settings(exe)).unwrap();
        let hook = &claude["hooks"]["PermissionRequest"][0]["hooks"][0];
        assert_eq!(hook["command"], exe);
        assert_eq!(hook["args"], json!([ARGUMENT]));

        assert_eq!(codex_setting(exe), None, "a space needs quotes");
        assert_eq!(codex_setting("C:\\it's.exe"), None);
        let short = r"C:\Users\SOMEON~1\AppData\Local\OLUZAS~1\oluza-shell.exe";
        let setting = codex_setting(short).unwrap();
        assert!(!setting.contains('"') && !setting.contains('\n'));
        let parsed: toml_edit::DocumentMut = setting.parse().unwrap();
        let hook = &parsed["hooks"]["PermissionRequest"][0]["hooks"][0];
        assert_eq!(
            hook["command"].as_str(),
            Some(&*format!("{short} {ARGUMENT}"))
        );
        assert!(hook["timeout"].as_integer().unwrap() > 1200);
    }

    /// A board tab for process 1 only, and a fixed answer.
    struct Board {
        on: bool,
        answer: Decision,
        asked: parking_lot::Mutex<Vec<Request>>,
    }

    impl Source for Board {
        fn sessions(&self) -> Vec<crate::mcp::tools::SessionView> {
            Vec::new()
        }
        fn output_tail(&self, _: &str, _: usize) -> Option<Vec<u8>> {
            None
        }
        fn block(&self, _: &str, _: bool) -> Option<crate::engine::Block> {
            None
        }
        fn projects(&self) -> Vec<crate::mcp::tools::ProjectView> {
            Vec::new()
        }
        fn ports(&self) -> Result<Vec<crate::mcp::tools::PortView>, String> {
            Ok(Vec::new())
        }
        fn secrets(&self) -> Vec<String> {
            Vec::new()
        }
        fn read_ssh(&self) -> bool {
            false
        }
        fn tools_allowed(&self) -> bool {
            false
        }
        fn questions_allowed(&self) -> bool {
            self.on
        }
        fn board_tab(&self, pid: u32) -> Option<(String, String)> {
            (pid == 1).then(|| ("s1".into(), "Codex: Fix it".into()))
        }
        fn ask(&self, request: Request) -> Decision {
            self.asked.lock().push(request);
            self.answer
        }
    }

    #[test]
    fn only_an_agent_of_the_board_is_answered_and_only_yes_or_no() {
        let args = json!({"tool": "Bash", "input": {"command": "npm test"}, "folder": "C:\\w"});
        let ask = |on, pid, answer, args: &Value| {
            let board = Board {
                on,
                answer,
                asked: Default::default(),
            };
            let (outcome, verdict) = crate::mcp::tools::call(&board, pid, CALL, args);
            let asked = board.asked.lock().pop();
            (to_hook(&outcome).is_some(), verdict.allowed, asked)
        };
        let (answered, allowed, asked) = ask(true, 1, Decision::Allowed, &args);
        assert!(answered && allowed);
        let asked = asked.unwrap();
        assert_eq!(asked.tab.as_deref(), Some("Codex: Fix it"));
        assert_eq!(asked.session.as_deref(), Some("s1"));
        assert_eq!(asked.detail, "npm test");
        let (answered, allowed, _) = ask(true, 1, Decision::Denied, &args);
        assert!(answered && !allowed);
        for silent in [
            Decision::TimedOut,
            Decision::Cancelled,
            Decision::QueueFull,
            Decision::Paused { seconds: 1 },
        ] {
            assert!(!ask(true, 1, silent, &args).0, "{silent:?}");
        }
        // Off, from another process, or not to be shown: nobody is asked.
        for (on, pid, args) in [(false, 1, &args), (true, 2, &args), (true, 1, &json!({}))] {
            let (answered, _, asked) = ask(on, pid, Decision::Allowed, args);
            assert!(!answered && asked.is_none());
        }
    }

    #[test]
    fn a_pipe_open_for_questions_alone_serves_no_tool() {
        let board = Board {
            on: true,
            answer: Decision::Allowed,
            asked: Default::default(),
        };
        for tool in crate::mcp::tools::NAMES {
            let (outcome, _) = crate::mcp::tools::call(&board, 1, tool, &Value::Null);
            assert!(matches!(outcome, Outcome::Failed { .. }), "{tool}");
        }
        assert!(!crate::mcp::tools::NAMES.contains(&CALL));
    }
}
