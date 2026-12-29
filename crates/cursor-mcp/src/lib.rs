//! The tools that Claude gets, apart from the plumbing in `main.rs`.

mod drawing;
mod sheet;
mod tools;

use cursor_core::Library;
use cursor_platform::VERSION;
use cursor_platform::versions::{self, Via};
use serde_json::{Value, json};
use std::cell::RefCell;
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
    via: Via,
    /// The version of the app that Claude was last told doesn't match this one.
    told: RefCell<Option<String>>,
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
            via: Via::Other,
            told: RefCell::default(),
        })
    }

    pub fn via(mut self, via: Via) -> Self {
        self.via = via;
        self
    }

    /// What Claude should tell the user if the app is of another version than this helper.
    fn mismatch(&self) -> Option<(String, String)> {
        let app = versions::app(&self.data_dir)?;
        if app == VERSION {
            return None;
        }
        let what = if versions::is_newer(&app, VERSION) {
            format!(
                "Beadpoint was updated to version {app}, but Claude still uses its helper from \
                 version {VERSION}. {}",
                self.via.fix()
            )
        } else {
            format!(
                "Claude's helper is from version {VERSION} of Beadpoint, but the app that was \
                 opened last is version {app}. Close Beadpoint and open it again. If that doesn't \
                 help, install the newest version."
            )
        };
        let text = format!(
            "The versions don't match, so changes may not show up in the app. Tell the user this \
             now, in their language: {what}"
        );
        Some((app, text))
    }

    /// The same, but once for each update, as the app may be updated while this runs.
    fn mismatch_once(&self) -> Option<String> {
        let (app, text) = self.mismatch()?;
        let before = self.told.replace(Some(app.clone()));
        (before != Some(app)).then_some(text)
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
                        "version": VERSION,
                    },
                    "instructions": match self.mismatch() {
                        Some((_, text)) => format!("{INSTRUCTIONS}\n\n{text}"),
                        None => INSTRUCTIONS.to_owned(),
                    },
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
                let mut content = result.unwrap_or_else(|e| vec![Content::Text(e.to_string())]);
                content.extend(self.mismatch_once().map(Content::Text));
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
