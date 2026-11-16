//! Runs the real `oluza-shell.exe --mcp` over stdio. No app is running on this
//! test's data folder, so every tool answers that OLUZA Shell isn't running.
#![cfg(windows)]
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn the_bridge_answers_tools_list_and_says_the_app_is_not_running() {
    let data = std::env::temp_dir().join(format!("oluza-mcp-e2e-{}", std::process::id()));
    let mut child = Command::new(env!("CARGO_BIN_EXE_oluza-shell"))
        .arg("--mcp")
        .env("OLUZA_SHELL_TEST_DATA_DIR", &data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |request: &str| -> serde_json::Value {
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let init = ask(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "oluza-shell");
    let list = ask(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
    assert!(list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|tool| tool["name"] == "list_sessions"));
    let call = ask(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}}"#,
    );
    assert_eq!(call["result"]["isError"], true);
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("isn't running"), "{text}");
    drop(stdin);
    assert!(child.wait().unwrap().success());
}
