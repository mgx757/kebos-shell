//! "Connect" for the AI agents: registers OLUZA Shell's MCP bridge with
//! Claude Code (`claude mcp add --scope user`) or writes it into Codex's
//! `~/.codex/config.toml`, so the user doesn't paste a command. Nothing runs
//! while the app is elevated: `claude` is a program in the user's folders.
use crate::error::{AppError, AppResult};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};
use toml_edit::DocumentMut;

/// The name the bridge is registered under.
pub const NAME: &str = "oluza";
/// How long `claude mcp` may take.
const TIMEOUT: Duration = Duration::from_secs(60);
const HEADER: &str = "[mcp_servers.oluza]";

/// Codex's config with OLUZA's table written for `exe`: an earlier one is
/// replaced, everything else kept as it was.
pub fn codex_config_with(existing: &str, exe: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            // Its subtables (such as `[mcp_servers.oluza.env]`) go with it.
            inside = trimmed == HEADER || trimmed.starts_with("[mcp_servers.oluza.");
        }
        if !inside {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    let quoted = exe.replace('\\', "\\\\").replace('"', "\\\"");
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&format!(
        "{HEADER}\ncommand = \"{quoted}\"\nargs = [\"--mcp\"]\n"
    ));
    out
}

/// Codex's folder: `CODEX_HOME`, or `.codex` in the user's folder.
fn codex_folder() -> AppResult<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    set("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            set("USERPROFILE")
                .or_else(|| set("HOME"))
                .map(|home| PathBuf::from(home).join(".codex"))
        })
        .ok_or_else(|| AppError::io("Your user folder could not be found."))
}

/// Whether `text` is TOML in which OLUZA's table runs `exe`.
fn codex_runs(text: &str, exe: &str) -> bool {
    text.parse::<DocumentMut>().is_ok_and(|doc| {
        doc.get("mcp_servers")
            .and_then(|servers| servers.get(NAME))
            .and_then(|server| server.get("command"))
            .and_then(|command| command.as_str())
            == Some(exe)
    })
}

/// Writes OLUZA into Codex's config in `folder`, keeping a copy of the old
/// file next to it. Returns the config's path.
pub fn connect_codex(exe: &str, folder: &Path) -> AppResult<PathBuf> {
    fs::create_dir_all(folder).map_err(|e| AppError::io(e.to_string()))?;
    let path = folder.join("config.toml");
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(AppError::io(format!("config.toml could not be read: {e}"))),
    };
    let updated = codex_config_with(&existing, exe);
    // An old file that isn't valid TOML, or one written in a way the edit above
    // doesn't expect, must not be replaced by one Codex can't read.
    if !codex_runs(&updated, exe) {
        return Err(AppError::invalid(
            "Codex's config.toml could not be edited safely, so it was left unchanged. Add the setup lines yourself.",
        ));
    }
    if updated == existing {
        return Ok(path);
    }
    if !existing.is_empty() {
        fs::write(folder.join("config.toml.before-oluza"), &existing)
            .map_err(|e| AppError::io(e.to_string()))?;
    }
    let temporary = folder.join("config.toml.oluza-new");
    fs::write(&temporary, &updated).map_err(|e| AppError::io(e.to_string()))?;
    fs::rename(&temporary, &path).map_err(|e| AppError::io(e.to_string()))?;
    Ok(path)
}

/// `claude` on the PATH: the native `claude.exe` first, then npm's
/// `claude.cmd`.
fn find_claude() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        ["claude.exe", "claude.cmd"]
            .iter()
            .map(|name| dir.join(name))
            .find(|candidate| candidate.is_file())
    })
}

/// Runs `claude` with `args`; its output when it fails.
fn run_claude(claude: &Path, args: &[&str]) -> Result<(), String> {
    let mut command = Command::new(claude);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.take(64 * 1024).read_to_string(&mut text);
        }
        if let Some(e) = err.as_mut() {
            let _ = e.take(64 * 1024).read_to_string(&mut text);
        }
        let _ = send.send(text);
    });
    // The output ends when claude closes it, which it does as it exits.
    let Ok(text) = receive.recv_timeout(TIMEOUT) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("claude did not finish within a minute.".into());
    };
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        let line = text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        Err(line.chars().take(300).collect())
    }
}

/// Registers the bridge `exe` with Claude Code for every folder (user
/// scope), replacing an earlier registration.
pub fn connect_claude(exe: &str) -> AppResult<()> {
    let claude = find_claude().ok_or_else(|| {
        AppError::not_found(
            "Claude Code was not found on the PATH. Install it, or copy the setup command instead.",
        )
    })?;
    // Adding fails when the name is taken. Only then is the old registration
    // removed, so another failure doesn't lose one that works.
    let add = ["mcp", "add", "--scope", "user", NAME, "--", exe, "--mcp"];
    run_claude(&claude, &add)
        .or_else(|why| {
            if !why.contains("already exists") {
                return Err(why);
            }
            run_claude(&claude, &["mcp", "remove", "--scope", "user", NAME])?;
            run_claude(&claude, &add)
        })
        .map_err(|why| AppError::io(format!("claude mcp add failed: {why}")))
}

/// Connects `agent` ("claude" or "codex") to the bridge `exe`; what was done,
/// in a sentence for the user.
pub fn connect(agent: &str, exe: &str, elevated: bool) -> AppResult<String> {
    if elevated {
        return Err(AppError::invalid(
            "Agents are not connected while OLUZA Shell runs as administrator.",
        ));
    }
    match agent {
        "claude" => connect_claude(exe).map(|()| "claude".into()),
        "codex" => connect_codex(exe, &codex_folder()?).map(|p| p.to_string_lossy().into_owned()),
        _ => Err(AppError::invalid("Unknown agent.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r#"C:\Program Files\OLUZA Shell\oluza-shell.exe"#;

    #[test]
    fn a_new_config_gets_the_table() {
        assert_eq!(
            codex_config_with("", EXE),
            "[mcp_servers.oluza]\ncommand = \"C:\\\\Program Files\\\\OLUZA Shell\\\\oluza-shell.exe\"\nargs = [\"--mcp\"]\n"
        );
    }

    #[test]
    fn other_settings_are_kept_and_an_old_table_is_replaced() {
        let existing = "model = \"o3\"\n\n[mcp_servers.oluza]\ncommand = \"D:\\\\old.exe\"\nargs = [\"--mcp\"]\n\n[mcp_servers.oluza.env]\nX = \"1\"\n\n[mcp_servers.other]\ncommand = \"x\"\n";
        let updated = codex_config_with(existing, EXE);
        assert!(updated.starts_with("model = \"o3\"\n"));
        assert!(updated.contains("[mcp_servers.other]\ncommand = \"x\""));
        assert!(!updated.contains("old.exe"));
        assert!(!updated.contains("mcp_servers.oluza.env"));
        assert_eq!(updated.matches("[mcp_servers.oluza]").count(), 1);
        // Doing it again changes nothing.
        assert_eq!(codex_config_with(&updated, EXE), updated);
    }

    #[test]
    fn quotes_in_the_path_are_escaped() {
        let updated = codex_config_with("", r#"C:\a"b\x.exe"#);
        assert!(
            updated.contains(r#"command = "C:\\a\"b\\x.exe""#),
            "{updated}"
        );
    }

    #[test]
    fn codex_config_is_written_with_a_copy_of_the_old_one() {
        let folder = std::env::temp_dir().join(format!("oluza-home-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("config.toml"), "model = \"o3\"\n").unwrap();
        let path = connect_codex(EXE, &folder).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("model = \"o3\"\n\n[mcp_servers.oluza]"));
        assert_eq!(
            fs::read_to_string(folder.join("config.toml.before-oluza")).unwrap(),
            "model = \"o3\"\n"
        );
        assert!(!folder.join("config.toml.oluza-new").exists());
        // What the edit would break, or was broken before, stays as it is.
        for text in [
            "[mcp_servers.oluza] # mine\ncommand = \"x\"\n",
            "mcp_servers = { other = { command = \"x\" } }\n",
            "model = \n",
        ] {
            fs::write(&path, text).unwrap();
            assert!(connect_codex(EXE, &folder).is_err(), "{text}");
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_is_connected_while_elevated_or_for_unknown_agents() {
        assert!(connect("claude", EXE, true).is_err());
        assert!(connect("codex", EXE, true).is_err());
        assert!(connect("other", EXE, false).is_err());
    }
}
