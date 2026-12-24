//! `oluza-shell.exe --mcp`: a stdio MCP server with no window. It holds no data
//! of its own: every tool call goes over the named pipe to the running app, and
//! when the app isn't running (or AI agents are turned off) each call returns a
//! clear error. The JSON-RPC subset is written by hand (see `mcp.rs`).
use super::{
    frame::{receive, send},
    protocol::{Outcome, Request, Response},
    question,
    server::pipe_name,
    tools,
};
use crate::{pinned::verify_peer, platform::pipe};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    time::Duration,
};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

/// The data folder's name under `%APPDATA%`, as Tauri makes it from the
/// identifier in `tauri.conf.json` (a test keeps the two equal).
const IDENTIFIER: &str = "com.oluza.shell";
/// The longest line read from the agent.
const MAX_LINE: u64 = 1024 * 1024;
const WAIT: Duration = Duration::from_secs(15);
/// An action waits for the user: its turn in the queue, then the answer.
const ACTION_WAIT: Duration = Duration::from_secs(
    super::approval::QUEUE_WAIT.as_secs() + super::approval::ANSWER_WAIT.as_secs() + 15,
);
/// The same for an agent's own question.
const QUESTION_WAIT: Duration =
    Duration::from_secs(super::approval::QUESTION_WAIT.as_secs() * 2 + 15);
/// The most a hook reads; far more than a question that can be shown.
const MAX_QUESTION: u64 = 512 * 1024;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PIPE_BUSY: i32 = 231;
const ERROR_ACCESS_DENIED: i32 = 5;
/// MCP versions this bridge's few methods are the same in.
const VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

pub const NOT_RUNNING: &str = "OLUZA Shell isn't running, or AI agents are not allowed to connect. Start OLUZA Shell and turn on Settings > AI agents (MCP).";

/// How tool calls reach the app.
pub trait Link {
    fn call(&mut self, tool: &str, args: Value) -> Outcome;
}

fn failed(message: &str) -> Outcome {
    Outcome::Failed {
        message: message.into(),
    }
}

/// The real link: the app's pipe, opened on the first call and again after it
/// breaks.
pub struct PipeLink {
    name: Result<String, String>,
    runtime: tokio::runtime::Runtime,
    pipe: Option<NamedPipeClient>,
    next_id: u64,
}

impl PipeLink {
    pub fn new(tag: &str) -> io::Result<Self> {
        Ok(Self {
            name: pipe_name(tag),
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?,
            pipe: None,
            next_id: 1,
        })
    }

    async fn connect(name: &str) -> Result<NamedPipeClient, String> {
        let mut busy = 0;
        let mut pipe = loop {
            match ClientOptions::new().open(name) {
                Ok(pipe) => break pipe,
                Err(error) => match error.raw_os_error() {
                    Some(ERROR_FILE_NOT_FOUND) => return Err(NOT_RUNNING.into()),
                    Some(ERROR_PIPE_BUSY) if busy < 40 => {
                        busy += 1;
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    Some(ERROR_ACCESS_DENIED) => {
                        return Err("Windows refused the connection to OLUZA Shell.".into())
                    }
                    _ => return Err("Cannot connect to OLUZA Shell.".into()),
                },
            }
        };
        // The server must be this executable under this account.
        let pid = pipe::server_pid(&pipe)
            .map_err(|_| "Cannot identify the program behind the pipe.".to_string())?;
        verify_peer(pid)
            .map_err(|_| "The pipe belongs to another program; it was not used.".to_string())?;
        let hello = Request::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let closed = || "OLUZA Shell closed the connection.".to_string();
        send(&mut pipe, &hello).await.map_err(|_| closed())?;
        match tokio::time::timeout(WAIT, receive::<Response>(&mut pipe)).await {
            Ok(Ok(Response::Hello { version })) if version == env!("CARGO_PKG_VERSION") => Ok(pipe),
            Ok(Ok(Response::Hello { .. })) => Err(
                "OLUZA Shell is a different version than this agent's bridge. Restart the agent."
                    .into(),
            ),
            _ => Err(closed()),
        }
    }

    async fn exchange(
        name: &str,
        link: &mut Option<NamedPipeClient>,
        next_id: &mut u64,
        tool: &str,
        args: Value,
    ) -> Result<Outcome, String> {
        if link.is_none() {
            *link = Some(Self::connect(name).await?);
        }
        let Some(pipe) = link.as_mut() else {
            return Err(NOT_RUNNING.into());
        };
        let id = *next_id;
        *next_id += 1;
        let call = Request::Call {
            id,
            tool: tool.into(),
            args,
        };
        let lost = || "The connection to OLUZA Shell was lost.".to_string();
        send(pipe, &call).await.map_err(|_| lost())?;
        let wait = if tool == question::CALL {
            QUESTION_WAIT
        } else if tools::ACTIONS.contains(&tool) {
            ACTION_WAIT
        } else if tool == "wait_for_output" {
            Duration::from_secs(tools::MAX_WAIT_SECONDS) + WAIT
        } else {
            WAIT
        };
        loop {
            match tokio::time::timeout(wait, receive::<Response>(pipe)).await {
                Ok(Ok(Response::Reply { id: reply, outcome })) if reply == id => {
                    return Ok(outcome)
                }
                // A reply to an earlier call that gave up waiting.
                Ok(Ok(Response::Reply { .. })) => {}
                _ => return Err(lost()),
            }
        }
    }
}

impl Link for PipeLink {
    fn call(&mut self, tool: &str, args: Value) -> Outcome {
        let name = match &self.name {
            Ok(name) => name.as_str(),
            Err(message) => return failed(message),
        };
        let result = self.runtime.block_on(Self::exchange(
            name,
            &mut self.pipe,
            &mut self.next_id,
            tool,
            args,
        ));
        match result {
            Ok(outcome) => outcome,
            Err(message) => {
                self.pipe = None;
                Outcome::Failed { message }
            }
        }
    }
}

fn reply(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The answer to one request, or `None` for a notification.
pub fn handle(message: &Value, link: &mut dyn Link) -> Option<Value> {
    let Some(map) = message.as_object() else {
        return Some(error(&Value::Null, -32600, "Invalid request."));
    };
    let method = map.get("method").and_then(Value::as_str);
    let Some(id) = map.get("id").filter(|id| id.is_string() || id.is_number()) else {
        // A notification (`notifications/initialized`, `…/cancelled`): no answer.
        return match (method, map.contains_key("id")) {
            (Some(_), false) => None,
            _ => Some(error(&Value::Null, -32600, "Invalid request.")),
        };
    };
    let Some(method) = method else {
        return Some(error(id, -32600, "Invalid request."));
    };
    let params = map.get("params").unwrap_or(&Value::Null);
    Some(match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| VERSIONS.contains(v))
                .unwrap_or(VERSIONS[2]);
            reply(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "oluza-shell", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "Tools for the terminal tabs, projects and ports of the OLUZA Shell app on this computer."
                }),
            )
        }
        "ping" => reply(id, json!({})),
        "tools/list" => reply(id, json!({"tools": tools::definitions()})),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(id, -32602, "Missing tool name."));
            };
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            // An agent doesn't ask in place of its own hook.
            if name == question::CALL {
                return Some(error(id, -32602, "Unknown tool."));
            }
            let (text, is_error) = match link.call(name, args) {
                Outcome::Done { text } => (text, false),
                Outcome::Failed { message } => (message, true),
            };
            reply(
                id,
                json!({"content": [{"type": "text", "text": text}], "isError": is_error}),
            )
        }
        _ => error(id, -32601, "Method not found."),
    })
}

/// Reads one line per message from `input` and writes each answer to `output`
/// until `input` ends.
pub fn run(mut input: impl BufRead, mut output: impl Write, link: &mut dyn Link) -> io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        let read = (&mut input).take(MAX_LINE + 1).read_line(&mut line)?;
        if read == 0 {
            return Ok(());
        }
        let answer = if line.len() as u64 > MAX_LINE {
            // The rest of the line is skipped.
            while !line.ends_with('\n') {
                line.clear();
                if (&mut input).take(MAX_LINE).read_line(&mut line)? == 0 {
                    break;
                }
            }
            Some(error(&Value::Null, -32600, "The message is too long."))
        } else if line.trim().is_empty() {
            continue;
        } else {
            match serde_json::from_str::<Value>(&line) {
                Ok(message) => handle(&message, link),
                Err(_) => Some(error(&Value::Null, -32700, "Parse error.")),
            }
        };
        if let Some(answer) = answer {
            writeln!(output, "{answer}")?;
            output.flush()?;
        }
    }
}

/// This app's data folder, as the app itself names it.
fn data_dir() -> Option<PathBuf> {
    crate::test_data_dir().or_else(|| {
        std::env::var_os("APPDATA").map(|roaming| PathBuf::from(roaming).join(IDENTIFIER))
    })
}

/// An agent's `PermissionRequest` hook: passes its question to the app and
/// prints the answer. Prints nothing without a clear one, and then the agent
/// asks in its tab; so it does when this fails in any way.
pub fn ask(input: impl Read, mut output: impl Write, link: &mut dyn Link) -> io::Result<()> {
    let mut text = String::new();
    input.take(MAX_QUESTION + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_QUESTION {
        return Ok(());
    }
    let answer = question::from_hook(&text)
        .and_then(|args| question::to_hook(&link.call(question::CALL, args)));
    if let Some(answer) = answer {
        writeln!(output, "{answer}")?;
        output.flush()?;
    }
    Ok(())
}

/// Runs the bridge when started with `--mcp`, or the hook of
/// [`question::ARGUMENT`].
pub fn run_if_requested() -> Option<i32> {
    let args: Vec<_> = std::env::args().collect();
    let hook = match args.get(1).map(String::as_str) {
        Some("--mcp") => false,
        Some(question::ARGUMENT) => true,
        _ => return None,
    };
    if args.len() != 2 {
        return Some(2);
    }
    let Some(data) = data_dir() else {
        return Some(1);
    };
    let Ok(mut link) = PipeLink::new(&crate::pinned::tag_for(&data)) else {
        return Some(1);
    };
    let stdin = io::stdin();
    let stdout = io::stdout();
    let ran = if hook {
        ask(stdin.lock(), stdout.lock(), &mut link)
    } else {
        run(stdin.lock(), stdout.lock(), &mut link)
    };
    Some(match ran {
        Ok(()) => 0,
        Err(_) => 1,
    })
}

#[cfg(test)]
mod tests;
