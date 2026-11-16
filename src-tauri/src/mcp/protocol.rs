//! What the bridge and the app say to each other over the pipe.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    Hello { version: String },
    Call { id: u64, tool: String, args: Value },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Response {
    Hello { version: String },
    Reply { id: u64, outcome: Outcome },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Outcome {
    /// The tool's result, as text.
    Done { text: String },
    /// The call was refused or failed; the text is fixed wording, never output.
    Failed { message: String },
}
