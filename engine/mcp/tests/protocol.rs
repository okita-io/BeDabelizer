//! The MCP server as a client sees it: a child process speaking JSON-RPC over stdio.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};

struct Client {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: u64,
    /// Notifications that arrived while waiting for a reply.
    notifications: Vec<Value>,
    raw_lines: Vec<String>,
}

impl Client {
    fn start(args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bedabelizer-mcp"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            next_id: 1,
            notifications: Vec::new(),
            raw_lines: Vec::new(),
        }
    }

    fn send_raw(&mut self, text: &str) {
        writeln!(self.stdin, "{text}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn read(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(30))
            .expect("the server did not answer in time");
        self.raw_lines.push(line.clone());
        serde_json::from_str(&line).expect("every line on stdout must be JSON")
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send_raw(
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string(),
        );
        loop {
            let message = self.read();
            if message["id"] == id {
                return message;
            }
            self.notifications.push(message);
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send_raw(&json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string());
    }

    fn handshake(&mut self) -> Value {
        let reply = self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            }),
        );
        self.notify("notifications/initialized", json!({}));
        reply
    }

    /// Call a tool and return its `result`.
    fn tool(&mut self, name: &str, arguments: Value) -> Value {
        let reply = self.request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        assert!(reply["error"].is_null(), "{name}: protocol error {reply}");
        reply["result"].clone()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bdmcp-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn write_png(path: &Path, width: u32, height: u32) {
    let image = bedabelizer_core::Image::from_rgba8(
        width,
        height,
        [30, 120, 200, 255].repeat((width * height) as usize),
    )
    .unwrap();
    let format = bedabelizer_core::output::FormatState {
        format: bedabelizer_core::output::OutputFormat::Png,
        quality: 90,
        lossless: false,
        background: bedabelizer_core::value::Rgba::new(255, 255, 255, 255),
    };
    std::fs::write(path, bedabelizer_core::io::encode(&image, &format).unwrap()).unwrap();
}

#[test]
fn the_handshake_negotiates_a_version_and_lists_every_tool() {
    let root = scratch("hand");
    let mut client = Client::start(&["--local", "--root", root.to_str().unwrap()]);
    let init = client.handshake();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "bedabelizer-mcp");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("stack")
    );

    let older = client.request("initialize", json!({ "protocolVersion": "2024-11-05" }));
    assert_eq!(older["result"]["protocolVersion"], "2024-11-05");
    let unknown = client.request("initialize", json!({ "protocolVersion": "1999-01-01" }));
    assert_eq!(
        unknown["result"]["protocolVersion"], "2025-06-18",
        "falls back to the newest it speaks"
    );

    let list = client.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 16);
    for tool in tools {
        assert!(tool["name"].is_string() && tool["description"].is_string());
        assert_eq!(tool["inputSchema"]["type"], "object", "{}", tool["name"]);
        assert!(tool["annotations"].is_object());
    }
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    for expected in ["info", "stack_add", "preview", "run", "stack_export"] {
        assert!(names.contains(&expected), "missing {expected}");
    }

    assert!(client.request("ping", json!({}))["result"].is_object());
    assert_eq!(
        client.request("resources/list", json!({}))["error"]["code"],
        -32601
    );
    assert_eq!(
        client.request(
            "tools/call",
            json!({ "name": "no_such_tool", "arguments": {} })
        )["error"]["code"],
        -32602
    );

    client.send_raw("this is not json");
    let parse_error = client.read();
    assert_eq!(parse_error["error"]["code"], -32700);
    assert!(parse_error["id"].is_null());

    // Standard output carried protocol messages only.
    assert!(
        client
            .raw_lines
            .iter()
            .all(|line| serde_json::from_str::<Value>(line).is_ok())
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_agent_can_build_a_stack_look_at_the_result_and_run_a_folder() {
    let root = scratch("flow");
    let mut client = Client::start(&["--local", "--root", root.to_str().unwrap()]);
    client.handshake();

    let info = client.tool("info", json!({}));
    assert_eq!(info["structuredContent"]["mode"], "local");

    let found = client.tool(
        "list_operations",
        json!({ "search": "resize", "category": "geometry" }),
    );
    let ids: Vec<&str> = found["structuredContent"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|op| op["id"].as_str())
        .collect();
    assert!(ids.contains(&"resize_pct"), "{ids:?}");
    let described = client.tool("describe_operation", json!({ "id": "resize_pct" }));
    assert_eq!(described["structuredContent"]["params"][0]["key"], "filter");
    assert_eq!(
        client.tool("describe_operation", json!({ "id": "nope" }))["isError"],
        true
    );

    let added = client.tool(
        "stack_add",
        json!({ "fn": "resize_pct", "params": { "percent": 50, "filter": "nearest" } }),
    );
    assert_eq!(added["isError"], false, "{added}");
    let resize_id = added["structuredContent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    client.tool("stack_add", json!({ "fn": "flip_h" }));
    let set_format = client.tool(
        "stack_add",
        json!({ "fn": "set_format", "params": { "format": "png" } }),
    );
    assert_eq!(set_format["isError"], false);
    client.tool(
        "stack_add",
        json!({ "fn": "save", "params": { "if_exists": "overwrite" } }),
    );

    // A bad value is refused with a reason, and the stack is unchanged.
    let bad = client.tool(
        "stack_update",
        json!({ "id": resize_id, "params": { "percent": 0 } }),
    );
    assert_eq!(bad["isError"], true);
    assert!(
        bad["structuredContent"]["error"]
            .as_str()
            .unwrap()
            .contains("E_PARAM_INVALID")
    );
    let updated = client.tool(
        "stack_update",
        json!({ "id": resize_id, "params": { "percent": 25 } }),
    );
    assert_eq!(
        updated["structuredContent"]["stack"]["lines"][0]["params"]["percent"],
        25
    );

    let image = root.join("in.png");
    write_png(&image, 40, 20);
    let preview = client.tool(
        "preview",
        json!({ "image": image, "line": resize_id, "max_edge": 64 }),
    );
    assert_eq!(preview["isError"], false, "{preview}");
    assert_eq!(
        preview["structuredContent"]["width"], 10,
        "25 percent of 40"
    );
    let picture = &preview["content"][1];
    assert_eq!(picture["type"], "image");
    assert_eq!(picture["mimeType"], "image/png");
    assert!(
        picture["data"].as_str().unwrap().starts_with("iVBOR"),
        "a PNG in base64"
    );
    let source = client.tool("preview", json!({ "line": "source" }));
    assert_eq!(source["structuredContent"]["width"], 40);

    let input = root.join("photos");
    std::fs::create_dir_all(&input).unwrap();
    for name in ["a", "b", "c"] {
        write_png(&input.join(format!("{name}.png")), 16, 16);
    }
    let plan = client.tool(
        "run",
        json!({ "input": input, "output": root.join("out"), "dry_run": true }),
    );
    assert_eq!(plan["structuredContent"]["dry_run"], true);
    assert!(!root.join("out").exists(), "a dry run writes nothing");
    let run = client.tool("run", json!({ "input": input, "output": root.join("out") }));
    assert_eq!(run["structuredContent"]["written"], 3, "{run}");
    assert_eq!(std::fs::read_dir(root.join("out")).unwrap().count(), 3);
    assert!(input.join("a.png").is_file(), "sources are untouched");

    // One image works too.
    let single = client.tool("run", json!({ "input": image, "output": root.join("one") }));
    assert_eq!(single["structuredContent"]["written"], 1, "{single}");

    let exported = root.join("saved.bdstack");
    client.tool("stack_export", json!({ "path": exported }));
    assert!(exported.is_file());
    let again = client.tool("stack_export", json!({ "path": exported }));
    assert_eq!(
        again["isError"], true,
        "an existing file is not replaced by default"
    );
    assert_eq!(
        client.tool(
            "stack_export",
            json!({ "path": exported, "overwrite": true })
        )["isError"],
        false
    );

    client.tool("stack_new", json!({}));
    assert_eq!(
        client.tool("stack_get", json!({}))["structuredContent"]["stack"]["lines"],
        json!([])
    );
    client.tool("stack_history", json!({ "action": "undo" }));
    assert_eq!(
        client.tool("stack_get", json!({}))["structuredContent"]["stack"]["lines"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    client.tool("stack_new", json!({}));
    let loaded = client.tool("stack_load", json!({ "path": exported }));
    assert_eq!(
        loaded["structuredContent"]["stack"]["lines"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    let moved = client.tool("stack_move", json!({ "id": resize_id, "to": 3 }));
    assert_eq!(
        moved["structuredContent"]["stack"]["lines"][3]["id"],
        resize_id.as_str()
    );
    let removed = client.tool("stack_remove", json!({ "id": resize_id }));
    assert_eq!(
        removed["structuredContent"]["stack"]["lines"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn paths_outside_the_allowed_folders_are_refused_by_every_tool_that_takes_one() {
    let root = scratch("fence");
    let outside = scratch("fence-out");
    write_png(&outside.join("x.png"), 4, 4);
    let mut client = Client::start(&["--local", "--root", root.to_str().unwrap()]);
    client.handshake();
    for (tool, args) in [
        ("inspect_image", json!({ "path": outside.join("x.png") })),
        ("open_image", json!({ "path": outside.join("x.png") })),
        ("preview", json!({ "image": outside.join("x.png") })),
        ("run", json!({ "input": outside, "output": root.join("o") })),
        ("run", json!({ "input": root, "output": outside.join("o") })),
        ("stack_export", json!({ "path": outside.join("s.bdstack") })),
        ("stack_load", json!({ "path": outside.join("s.bdstack") })),
        (
            "inspect_image",
            json!({ "path": format!("{}/../{}/x.png", root.display(), outside.file_name().unwrap().to_str().unwrap()) }),
        ),
    ] {
        let result = client.tool(tool, args.clone());
        assert_eq!(result["isError"], true, "{tool} {args}");
        assert!(
            result["structuredContent"]["error"]
                .as_str()
                .unwrap()
                .contains("outside"),
            "{tool}: {result}"
        );
    }
    assert!(!outside.join("o").exists() && !outside.join("s.bdstack").exists());

    // The same call on a path inside the root works.
    write_png(&root.join("ok.png"), 4, 4);
    let inside = client.tool("inspect_image", json!({ "path": root.join("ok.png") }));
    assert_eq!(inside["structuredContent"]["width"], 4);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn alerts_are_visible_to_the_agent_and_the_preview_skips_the_broken_line() {
    let root = scratch("alerts");
    let mut client = Client::start(&["--local", "--root", root.to_str().unwrap()]);
    client.handshake();
    client.tool(
        "stack_load",
        json!({ "stack": { "version": 1, "lines": [{ "id": "a", "fn": "flip_h" }, { "id": "b", "fn": "not_an_operation" }] } }),
    );
    let stack = client.tool("stack_get", json!({}));
    let alerts = stack["structuredContent"]["stack"]["alerts"]
        .as_array()
        .unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0]["code"], "E_UNKNOWN_FN");
    assert_eq!(alerts[0]["line_id"], "b");
    write_png(&root.join("i.png"), 6, 6);
    let preview = client.tool("preview", json!({ "image": root.join("i.png") }));
    assert_eq!(
        preview["structuredContent"]["alerts"][0]["code"],
        "E_UNKNOWN_FN"
    );
    assert_eq!(preview["isError"], false);
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn pointed_at_the_open_app_the_tools_change_the_window_s_document() {
    use bedabelizer_core::control::ControlServer;
    use std::sync::Arc;

    let root = scratch("app");
    let control = std::env::temp_dir().join(format!("bdmcp-sock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&control);
    let app = ControlServer::start(&control, Arc::new(bedabelizer_bridge::call_guarded)).unwrap();

    let mut client = Client::start(&[
        "--socket",
        app.path().to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    client.handshake();
    assert_eq!(
        client.tool("info", json!({}))["structuredContent"]["mode"],
        "app"
    );
    let added = client.tool("stack_add", json!({ "fn": "flip_v" }));
    assert_eq!(added["isError"], false, "{added}");
    // This process hosts the app's session, so the window would see the same line.
    let window = bedabelizer_bridge::call(&json!({ "op": "state" }).to_string());
    assert!(window.contains("flip_v"), "{window}");

    drop(client);
    app.stop();
    let _ = std::fs::remove_dir_all(&control);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn with_no_app_running_the_app_flag_fails_with_instructions() {
    let output = Command::new(env!("CARGO_BIN_EXE_bedabelizer-mcp"))
        .arg("--app")
        .env("BEDABELIZER_CONTROL_DIR", scratch("noapp").join("none"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("Allow agents to control this app"),
        "{message}"
    );
}
