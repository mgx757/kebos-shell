use super::*;
use crate::mcp::{server::Mcp, tools::tests::Fake};
use std::{io::Cursor, sync::Arc, time::Instant};

struct Refusing;

impl Link for Refusing {
    fn call(&mut self, _: &str, _: Value) -> Outcome {
        failed(NOT_RUNNING)
    }
}

fn exchange(input: &str, link: &mut dyn Link) -> Vec<Value> {
    let mut output = Vec::new();
    run(Cursor::new(input.as_bytes().to_vec()), &mut output, link).unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

const HANDSHAKE: &str = concat!(
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
    "\n",
    r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    "\n",
);

#[test]
fn the_identifier_matches_the_tauri_configuration() {
    let config: Value = serde_json::from_str(include_str!("../../../tauri.conf.json")).unwrap();
    assert_eq!(config["identifier"], IDENTIFIER);
}

#[test]
fn the_handshake_lists_the_tools_and_notifications_get_no_answer() {
    let answers = exchange(HANDSHAKE, &mut Refusing);
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(answers[0]["result"]["serverInfo"]["name"], "oluza-shell");
    let tools = answers[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), tools::NAMES.len());
}

#[test]
fn bad_input_gets_a_json_rpc_error_not_a_crash() {
    let input = "not json\n[]\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"nope\"}\n";
    let answers = exchange(input, &mut Refusing);
    assert_eq!(answers[0]["error"]["code"], -32700);
    assert_eq!(answers[1]["error"]["code"], -32600);
    assert_eq!(answers[2]["error"]["code"], -32601);
    assert_eq!(answers[2]["id"], 3);
}

#[test]
fn with_the_app_not_running_every_tool_says_so() {
    let tag = format!("{:016x}", uuid::Uuid::new_v4().as_u128() as u64);
    let mut link = PipeLink::new(&tag).unwrap();
    let call = r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}}"#;
    let answers = exchange(&format!("{call}\n"), &mut link);
    assert_eq!(answers[0]["result"]["isError"], true);
    let text = answers[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("isn't running"), "{text}");
}

#[test]
fn tools_list_and_list_sessions_travel_the_whole_way() {
    let tag = format!("{:016x}", uuid::Uuid::new_v4().as_u128() as u64);
    let mcp = Mcp::new(Arc::new(Fake), Arc::default(), Arc::default(), tag.clone());
    mcp.set_enabled(true);
    let mut link = PipeLink::new(&tag).unwrap();
    let call = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}}"#;
    // The pipe is made by another thread; retry until it exists.
    let started = Instant::now();
    let answers = loop {
        let answers = exchange(&format!("{HANDSHAKE}{call}\n"), &mut link);
        let text = answers[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("");
        if !text.contains("isn't running") || started.elapsed().as_secs() > 5 {
            break answers;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert_eq!(
        answers[1]["result"]["tools"].as_array().unwrap().len(),
        tools::NAMES.len()
    );
    assert_eq!(answers[2]["result"]["isError"], false);
    let sessions: Value =
        serde_json::from_str(answers[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let ids: Vec<&str> = sessions
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["user"]);
    mcp.set_enabled(false);
}

#[test]
fn the_hook_prints_a_clear_answer_and_otherwise_nothing() {
    struct Answering(&'static str, u32);
    impl Link for Answering {
        fn call(&mut self, tool: &str, args: Value) -> Outcome {
            assert_eq!(tool, question::CALL);
            assert_eq!(args["input"]["command"], "npm test");
            self.1 += 1;
            Outcome::Done {
                text: self.0.into(),
            }
        }
    }
    let input = r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"npm test"},"cwd":"C:\\w"}"#;
    let printed = |input: &str, link: &mut dyn Link| {
        let mut output = Vec::new();
        ask(input.as_bytes(), &mut output, link).unwrap();
        String::from_utf8(output).unwrap()
    };
    let mut link = Answering("allow", 0);
    let answer: Value = serde_json::from_str(&printed(input, &mut link)).unwrap();
    assert_eq!(
        answer["hookSpecificOutput"]["decision"]["behavior"],
        "allow"
    );
    assert_eq!(printed(input, &mut Answering("", 0)), "");
    assert_eq!(printed("not json", &mut link), "");
    let long = format!("{input}{}", " ".repeat(600 * 1024));
    assert_eq!(printed(&long, &mut link), "");
    assert_eq!(link.1, 1, "nothing else reached the app");
    // The app is not running.
    let tag = format!("{:016x}", uuid::Uuid::new_v4().as_u128() as u64);
    assert_eq!(printed(input, &mut PipeLink::new(&tag).unwrap()), "");
}

#[test]
fn an_agent_cannot_ask_in_place_of_its_hook() {
    struct Never;
    impl Link for Never {
        fn call(&mut self, _tool: &str, _args: Value) -> Outcome {
            panic!("reached the app");
        }
    }
    let call = r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"agent_question","arguments":{}}}"#;
    let answers = exchange(&format!("{call}\n"), &mut Never);
    assert_eq!(answers[0]["error"]["code"], -32602);
}
