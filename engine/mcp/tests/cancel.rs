//! Cancellation and progress, tested against an engine that can be held and released.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bedabelizer_mcp::{Engine, Roots, Server, Sink};
use serde_json::{Value, json};

/// Pretends to be the app. `batch` and `preview` block until the matching cancel arrives
/// or `release` is set.
struct HeldEngine {
    cancelled: AtomicBool,
    release: AtomicBool,
    calls: Mutex<Vec<String>>,
    polled: AtomicU64,
}

impl HeldEngine {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            cancelled: AtomicBool::new(false),
            release: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
            polled: AtomicU64::new(0),
        })
    }

    fn hold(&self) {
        let start = Instant::now();
        while !self.cancelled.load(Ordering::SeqCst)
            && !self.release.load(Ordering::SeqCst)
            && start.elapsed() < Duration::from_secs(20)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn saw(&self, op: &str) -> bool {
        self.calls.lock().unwrap().iter().any(|call| call == op)
    }
}

impl Engine for HeldEngine {
    fn raw(&self, request: &str) -> Result<String, String> {
        let value: Value = serde_json::from_str(request).unwrap();
        let op = value["op"].as_str().unwrap_or("").to_owned();
        self.calls.lock().unwrap().push(op.clone());
        let reply = match op.as_str() {
            "batch_cancel" | "preview_cancel" => {
                self.cancelled.store(true, Ordering::SeqCst);
                json!({ "ok": true })
            }
            "batch_progress" => {
                let done = self.polled.fetch_add(1, Ordering::SeqCst) + 1;
                json!({ "ok": true, "batch": { "running": true, "done": done, "total": 10 } })
            }
            "batch" => {
                self.hold();
                let cancelled = self.cancelled.load(Ordering::SeqCst);
                json!({ "ok": true, "result": { "written": 0, "failed": 0, "cancelled": cancelled, "files": [] } })
            }
            "state" => {
                json!({ "ok": true, "state": { "image": "/x.png", "lines": [], "alerts": [] } })
            }
            "preview" => {
                self.hold();
                if self.cancelled.load(Ordering::SeqCst) {
                    json!({ "ok": false, "code": "E_CANCELLED", "message": "the render was cancelled" })
                } else {
                    json!({ "ok": true, "preview": { "png": "iVBOR", "width": 1, "height": 1 } })
                }
            }
            _ => json!({ "ok": true }),
        };
        Ok(reply.to_string())
    }

    fn mode(&self) -> &'static str {
        "app"
    }
}

fn setup(engine: &Arc<HeldEngine>) -> (Arc<Server>, Sink, Receiver<Value>, std::path::PathBuf) {
    let root = std::env::temp_dir().canonicalize().unwrap();
    let roots = Roots::new(std::slice::from_ref(&root), false).unwrap();
    let server = Server::new(Arc::clone(engine) as Arc<dyn Engine>, roots);
    let (sender, receiver) = channel();
    let sender = Mutex::new(sender);
    let sink: Sink = Arc::new(move |message| {
        let _ = sender.lock().unwrap().send(message);
    });
    (server, sink, receiver, root)
}

fn wait_for(receiver: &Receiver<Value>, wanted: impl Fn(&Value) -> bool) -> Vec<Value> {
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Ok(message) = receiver.recv_timeout(Duration::from_millis(100)) {
            let done = wanted(&message);
            seen.push(message);
            if done {
                return seen;
            }
        }
    }
    panic!("timed out. saw: {seen:?}");
}

#[test]
fn cancelling_a_run_stops_the_batch_and_the_call_still_gets_its_answer() {
    let engine = HeldEngine::new();
    let (server, sink, receiver, root) = setup(&engine);
    server.handle(
        json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {
            "name": "run", "arguments": { "input": root, "output": root.join("bd-cancel-out") },
            "_meta": { "progressToken": "tok" } } }),
        &sink,
    );
    // Progress arrives while the batch is held.
    let before = wait_for(&receiver, |m| m["method"] == "notifications/progress");
    let progress = before.last().unwrap();
    assert_eq!(progress["params"]["progressToken"], "tok");
    assert_eq!(progress["params"]["total"], 10);
    assert!(!engine.saw("batch_cancel"));

    server.handle(
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 7 } }),
        &sink,
    );
    let after = wait_for(&receiver, |m| m["id"] == 7);
    assert!(engine.saw("batch_cancel"), "the cancel reached the app");
    let result = &after.last().unwrap()["result"];
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["cancelled"], true);
    server.wait_idle(Duration::from_secs(5));
}

#[test]
fn cancelling_a_preview_reaches_the_app_and_the_agent_sees_a_cancelled_error() {
    let engine = HeldEngine::new();
    let (server, sink, receiver, _root) = setup(&engine);
    server.handle(
        json!({ "jsonrpc": "2.0", "id": "p1", "method": "tools/call", "params": { "name": "preview", "arguments": {} } }),
        &sink,
    );
    std::thread::sleep(Duration::from_millis(200));
    server.handle(
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": "p1" } }),
        &sink,
    );
    let replies = wait_for(&receiver, |m| m["id"] == "p1");
    assert!(engine.saw("preview_cancel"));
    let result = &replies.last().unwrap()["result"];
    assert_eq!(result["isError"], true);
    assert!(
        result["structuredContent"]["error"]
            .as_str()
            .unwrap()
            .contains("E_CANCELLED")
    );
    server.wait_idle(Duration::from_secs(5));
}

#[test]
fn a_cancel_for_a_call_that_is_not_running_does_nothing() {
    let engine = HeldEngine::new();
    let (server, sink, _receiver, _root) = setup(&engine);
    server.handle(
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 99 } }),
        &sink,
    );
    assert!(!engine.saw("batch_cancel") && !engine.saw("preview_cancel"));
}

#[test]
fn several_calls_can_be_in_flight_and_each_answers_under_its_own_id() {
    let engine = HeldEngine::new();
    engine.release.store(true, Ordering::SeqCst);
    let (server, sink, receiver, _root) = setup(&engine);
    for id in 1..=4 {
        server.handle(
            json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "stack_get", "arguments": {} } }),
            &sink,
        );
    }
    let mut answered = Vec::new();
    while answered.len() < 4 {
        let message = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        answered.push(message["id"].as_u64().unwrap());
    }
    answered.sort_unstable();
    assert_eq!(answered, vec![1, 2, 3, 4]);
}
