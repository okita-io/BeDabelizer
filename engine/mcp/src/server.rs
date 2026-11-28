//! The MCP protocol layer: JSON-RPC 2.0 messages, one per line, over a pair of streams.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::engine::Engine;
use crate::sandbox::Roots;
use crate::tools::{self, Ctx};

/// Protocol versions this server speaks, newest first.
const SUPPORTED_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "BeDabelizer is a batch image editor. A stack is an ordered list of operations; \
the picture is edited by every enabled line from the top, and a line can read values produced by lines above it. \
Typical flow: list_operations, stack_add for each step (finish with Set name, Set format and Save), preview to look at the result, \
then run to process a folder. Check the alerts in stack_get: a line with an alert is skipped. \
Source images are never modified. Paths must be inside the folders reported by info.";

/// Where outgoing messages go. The stdio loop writes them to stdout; tests collect them.
pub type Sink = Arc<dyn Fn(Value) + Send + Sync>;

/// A tool call that has not answered yet.
struct InFlight {
    tool: String,
}

pub struct Server {
    engine: Arc<dyn Engine>,
    roots: Roots,
    in_flight: Mutex<HashMap<String, InFlight>>,
    idle: Condvar,
}

fn error_reply(id: &Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

impl Server {
    #[must_use]
    pub fn new(engine: Arc<dyn Engine>, roots: Roots) -> Arc<Self> {
        Arc::new(Self {
            engine,
            roots,
            in_flight: Mutex::new(HashMap::new()),
            idle: Condvar::new(),
        })
    }

    /// Handle one incoming message. Tool calls run on their own thread, so a long run
    /// does not stop the server from reading a cancel.
    pub fn handle(self: &Arc<Self>, message: Value, sink: &Sink) {
        if message.is_array() {
            sink(error_reply(
                &Value::Null,
                -32600,
                "batch requests are not supported",
            ));
            return;
        }
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = id else {
            self.notification(method, &params);
            return;
        };
        match method {
            "initialize" => {
                sink(json!({ "jsonrpc": "2.0", "id": id, "result": self.initialize(&params) }))
            }
            "ping" => sink(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "tools/list" => sink(json!({
                "jsonrpc": "2.0", "id": id, "result": { "tools": tools::definitions() }
            })),
            "tools/call" => self.start_tool_call(id, &params, sink),
            "" => sink(error_reply(&id, -32600, "not a JSON-RPC request")),
            other => sink(error_reply(
                &id,
                -32601,
                format!("method not found: {other}"),
            )),
        }
    }

    fn initialize(&self, params: &Value) -> Value {
        let asked = params["protocolVersion"].as_str().unwrap_or("");
        let version = SUPPORTED_VERSIONS
            .iter()
            .find(|version| **version == asked)
            .unwrap_or(&SUPPORTED_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "bedabelizer-mcp", "version": bedabelizer_core::version() },
            "instructions": INSTRUCTIONS,
        })
    }

    fn notification(&self, method: &str, params: &Value) {
        if method != "notifications/cancelled" {
            return;
        }
        let key = params["requestId"].to_string();
        let tool = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
            .map(|call| call.tool.clone());
        // Previews and batches are the calls that can run long, and each has its own stop.
        match tool.as_deref() {
            Some("preview" | "open_image") => {
                let _ = self.engine.call(&json!({ "op": "preview_cancel" }));
            }
            Some("run") => {
                let _ = self.engine.call(&json!({ "op": "batch_cancel" }));
            }
            _ => {}
        }
    }

    fn start_tool_call(self: &Arc<Self>, id: Value, params: &Value, sink: &Sink) {
        let Some(name) = params["name"].as_str().map(ToOwned::to_owned) else {
            sink(error_reply(&id, -32602, "tools/call needs a tool name"));
            return;
        };
        if !tools::definitions()
            .iter()
            .any(|tool| tool["name"] == name.as_str())
        {
            sink(error_reply(&id, -32602, format!("unknown tool: {name}")));
            return;
        }
        let args = params
            .get("arguments")
            .filter(|args| !args.is_null())
            .cloned()
            .unwrap_or_else(|| json!({}));
        let progress_token = params["_meta"]["progressToken"].clone();
        let key = id.to_string();
        self.in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.clone(), InFlight { tool: name.clone() });
        let server = Arc::clone(self);
        let sink = Arc::clone(sink);
        std::thread::spawn(move || {
            let progress = |done: u64, total: u64| {
                if !progress_token.is_null() {
                    sink(json!({
                        "jsonrpc": "2.0",
                        "method": "notifications/progress",
                        "params": {
                            "progressToken": progress_token,
                            "progress": done,
                            "total": total,
                            "message": format!("{done} of {total} files"),
                        },
                    }));
                }
            };
            let ctx = Ctx {
                engine: server.engine.as_ref(),
                roots: &server.roots,
            };
            let outcome = tools::call(&ctx, &name, &args, &progress);
            let reply = match outcome {
                Some(outcome) => {
                    let mut content =
                        vec![json!({ "type": "text", "text": outcome.structured.to_string() })];
                    content.extend(outcome.extra);
                    json!({
                        "jsonrpc": "2.0", "id": id,
                        "result": {
                            "content": content,
                            "structuredContent": outcome.structured,
                            "isError": outcome.is_error,
                        },
                    })
                }
                None => error_reply(&id, -32602, format!("unknown tool: {name}")),
            };
            sink(reply);
            server
                .in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&key);
            server.idle.notify_all();
        });
    }

    /// Wait for tool calls that are still running, up to `limit`. Used when input ends.
    pub fn wait_idle(&self, limit: Duration) {
        let deadline = Instant::now() + limit;
        let mut guard = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !guard.is_empty() {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            guard = self
                .idle
                .wait_timeout(guard, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }
}
