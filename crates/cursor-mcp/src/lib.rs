//! The tools that Claude gets, apart from the plumbing in `main.rs`.

mod drawing;
mod sheet;
mod tools;

use cursor_core::Library;
use serde_json::{Value, json};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

pub type AnyError = Box<dyn std::error::Error + Send + Sync>;

/// Protocol editions this works with, the newest first.
const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Makes and edits Windows cursor packages in the user's Beadpoint \
     library. The app shows the user each step as you take it. When they say \"this package\" \
    or name none, call list_packages: it marks the one they have open. Call drawing_guide \
    before drawing for the first time. Work in iterations: draw, look with view_package, fix \
    what is wrong, and when it is ready for the user to judge, call finish_iteration. Then \
    say briefly what you made and ask what to change: the user compares iterations in the \
    app. When they answer, go on with the next one. If they prefer an earlier iteration, \
    call go_back_to_iteration first. The user applies packages to their desktop themselves.";

pub struct Server {
    library: Library,
    data_dir: PathBuf,
    /// What Claude drew each cursor from, so it can be changed later.
    drawings: PathBuf,
}

/// What a tool gives back.
pub(crate) enum Content {
    Text(String),
    Png(Vec<u8>),
}

impl Server {
    pub fn new(data_dir: &Path) -> Result<Self, AnyError> {
        Ok(Self {
            library: Library::open(data_dir.join("library"))?,
            drawings: data_dir.join("drawings"),
            data_dir: data_dir.into(),
        })
    }

    /// Answer one message. `None` for those that need no answer.
    pub fn handle(&self, line: &str) -> Option<String> {
        if line.trim().is_empty() {
            return None;
        }
        let answer = |id: &Value, key: &str, value: Value| {
            Some(json!({ "jsonrpc": "2.0", "id": id, key: value }).to_string())
        };
        let fail = |id: &Value, code: i32, message: &str| {
            answer(id, "error", json!({ "code": code, "message": message }))
        };
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return fail(&Value::Null, -32700, "That isn't JSON");
        };
        // A notification, or an answer to something we never ask.
        let (Some(id), Some(method)) = (message.get("id"), message["method"].as_str()) else {
            return None;
        };
        let params = &message["params"];
        let result = match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let known = PROTOCOLS.into_iter().find(|p| *p == asked);
                json!({
                    "protocolVersion": known.unwrap_or(PROTOCOLS[0]),
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "beadpoint",
                        "title": "Beadpoint",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({ "tools": tools::list() }),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let arguments = match &params["arguments"] {
                    Value::Null => json!({}),
                    other => other.clone(),
                };
                // One bad drawing must not end the conversation.
                let run = AssertUnwindSafe(|| self.call(name, arguments));
                let result = catch_unwind(run)
                    .unwrap_or_else(|_| Err("Something went wrong inside the tool".into()));
                let failed = result.is_err();
                let content = result.unwrap_or_else(|e| vec![Content::Text(e.to_string())]);
                let content: Vec<Value> = content.into_iter().map(Content::into_json).collect();
                json!({ "content": content, "isError": failed })
            }
            _ => return fail(id, -32601, "There is no such method"),
        };
        answer(id, "result", result)
    }
}

impl Content {
    fn into_json(self) -> Value {
        use base64::{Engine, prelude::BASE64_STANDARD};
        match self {
            Content::Text(text) => json!({ "type": "text", "text": text }),
            Content::Png(png) => json!({
                "type": "image",
                "data": BASE64_STANDARD.encode(png),
                "mimeType": "image/png",
            }),
        }
    }
}
