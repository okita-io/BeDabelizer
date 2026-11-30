//! The tools an agent sees. Each one maps onto the request language the engine speaks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::engine::Engine;
use crate::sandbox::Roots;

/// What a tool returns. `structured` is the data. `extra` holds additional content
/// blocks, such as a picture.
pub struct Outcome {
    pub structured: Value,
    pub extra: Vec<Value>,
    pub is_error: bool,
}

impl Outcome {
    fn ok(structured: Value) -> Self {
        Self {
            structured,
            extra: Vec::new(),
            is_error: false,
        }
    }

    fn err(message: impl Into<String>) -> Self {
        Self {
            structured: json!({ "error": message.into() }),
            extra: Vec::new(),
            is_error: true,
        }
    }
}

/// What a tool call can reach.
pub struct Ctx<'a> {
    pub engine: &'a dyn Engine,
    pub roots: &'a Roots,
}

type Progress<'a> = &'a (dyn Fn(u64, u64) + Sync);

fn tool(
    name: &str,
    description: &str,
    properties: &Value,
    required: &[&str],
    hints: &Value,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
        "annotations": hints,
    })
}

fn read_only() -> Value {
    json!({ "readOnlyHint": true, "openWorldHint": false })
}

fn edits_document() -> Value {
    json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false })
}

fn writes_files() -> Value {
    json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false })
}

/// The tool list for `tools/list`.
#[must_use]
pub fn definitions() -> Vec<Value> {
    let id =
        json!({ "type": "string", "description": "A line id from stack_get, such as \"l3\"." });
    vec![
        tool(
            "info",
            "Version, whether you are driving the open app or a headless session, the folders you may use, and the image the app has open.",
            &json!({}),
            &[],
            &read_only(),
        ),
        tool(
            "list_operations",
            "List the operations a stack can contain. Filter by category or by words in the name. Each entry says what it needs and what it produces.",
            &json!({
                "category": { "type": "string", "description": "Geometry, Values, Selection, Color and tone, Filters, Features, Compositing, Metadata, Flow or Output." },
                "search": { "type": "string", "description": "Words to look for in the id or name." },
                "detail": { "type": "boolean", "description": "Include every parameter. Default false." }
            }),
            &[],
            &read_only(),
        ),
        tool(
            "describe_operation",
            "Full description of one operation: its parameters with ranges and defaults, and the values it takes and gives.",
            &json!({ "id": { "type": "string", "description": "Operation id, for example resize_pct." } }),
            &["id"],
            &read_only(),
        ),
        tool(
            "stack_get",
            "The current stack: every line with its id, operation, parameters and enabled flag, plus alerts that explain why a line cannot run. Order matters, and a line can read values produced by lines above it.",
            &json!({}),
            &[],
            &read_only(),
        ),
        tool(
            "stack_new",
            "Start an empty stack. The previous stack can be brought back with stack_history undo.",
            &json!({}),
            &[],
            &edits_document(),
        ),
        tool(
            "stack_add",
            "Add one operation to the stack. Parameters you leave out take their defaults.",
            &json!({
                "fn": { "type": "string", "description": "Operation id from list_operations." },
                "params": { "type": "object", "description": "Parameter values by key." },
                "after": { "type": "string", "description": "A line id, \"start\" or \"end\". Default: below the line selected in the app, else the end." }
            }),
            &["fn"],
            &edits_document(),
        ),
        tool(
            "stack_update",
            "Change a line. params are merged into the current values, and null puts a parameter back to its default. inputs binds a value input to a producing line (null clears it).",
            &json!({
                "id": id,
                "params": { "type": "object" },
                "enabled": { "type": "boolean" },
                "inputs": { "type": "object", "description": "Slot name to producer line id, or null." }
            }),
            &["id"],
            &edits_document(),
        ),
        tool(
            "stack_remove",
            "Remove a line.",
            &json!({ "id": id }),
            &["id"],
            &edits_document(),
        ),
        tool(
            "stack_move",
            "Move a line to a position, counting from 0.",
            &json!({ "id": id, "to": { "type": "integer", "minimum": 0 } }),
            &["id", "to"],
            &edits_document(),
        ),
        tool(
            "stack_history",
            "Undo or redo the last edit.",
            &json!({ "action": { "type": "string", "enum": ["undo", "redo"] } }),
            &["action"],
            &edits_document(),
        ),
        tool(
            "stack_load",
            "Replace the stack with one from a .bdstack file or from inline JSON.",
            &json!({
                "path": { "type": "string" },
                "stack": { "type": "object", "description": "A stack document: {\"version\":1,\"lines\":[...]}." }
            }),
            &[],
            &edits_document(),
        ),
        tool(
            "stack_export",
            "Return the stack as a document, and write it to a .bdstack file when a path is given.",
            &json!({
                "path": { "type": "string" },
                "overwrite": { "type": "boolean", "description": "Replace the file if it exists. Default false." }
            }),
            &[],
            &writes_files(),
        ),
        tool(
            "inspect_image",
            "Size, format, file size and whether an image carries EXIF or an ICC profile.",
            &json!({ "path": { "type": "string" } }),
            &["path"],
            &read_only(),
        ),
        tool(
            "open_image",
            "Open an image as the one previews are made from. In the app this is the image shown in the window.",
            &json!({ "path": { "type": "string" } }),
            &["path"],
            &edits_document(),
        ),
        tool(
            "preview",
            "Render the open image through the stack and return a picture. By default every enabled line is applied. Use line to stop at one line, or \"source\" for the untouched image.",
            &json!({
                "image": { "type": "string", "description": "Open this image first." },
                "line": { "description": "A line id, a line index, \"end\" (default) or \"source\"." },
                "max_edge": { "type": "integer", "minimum": 16, "maximum": 4096, "description": "Longest side of the returned picture. Default 1024." },
                "full": { "type": "boolean", "description": "Work on the full-resolution image instead of a reduced copy. Slower." }
            }),
            &[],
            &edits_document(),
        ),
        tool(
            "run",
            "Run the stack over every readable image in a folder, or over one image, and write the results to an output folder. The stack needs a Save line. Source images are never changed. Use dry_run to see the file names first.",
            &json!({
                "input": { "type": "string", "description": "A folder, or one image file." },
                "output": { "type": "string", "description": "Folder for the results. Created if missing." },
                "recursive": { "type": "boolean", "description": "Include subfolders. Default false." },
                "dry_run": { "type": "boolean", "description": "Plan only. Writes nothing." }
            }),
            &["input", "output"],
            &writes_files(),
        ),
    ]
}

fn string_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{key} is required and must be a string"))
}

fn flag(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// The stack part of an engine reply, which is what most tools hand back.
fn stack_of(reply: &Value) -> Value {
    let state = &reply["state"];
    json!({
        "version": state["version"],
        "lines": state["lines"],
        "selection": state["selection"],
        "alerts": state["alerts"],
        "undo": state["undo"],
        "redo": state["redo"],
    })
}

/// Run `name`. `None` means there is no such tool.
pub fn call(ctx: &Ctx<'_>, name: &str, args: &Value, progress: Progress<'_>) -> Option<Outcome> {
    let result = match name {
        "info" => info(ctx),
        "list_operations" => list_operations(ctx, args),
        "describe_operation" => describe_operation(ctx, args),
        "stack_get" => ctx
            .engine
            .call(&json!({ "op": "state" }))
            .map(|reply| Outcome::ok(json!({ "stack": stack_of(&reply) }))),
        "stack_new" => edit(ctx, &json!({ "op": "new" }), None),
        "stack_add" => stack_add(ctx, args),
        "stack_update" => stack_update(ctx, args),
        "stack_remove" => string_arg(args, "id")
            .and_then(|id| edit(ctx, &json!({ "op": "remove", "id": id }), None)),
        "stack_move" => stack_move(ctx, args),
        "stack_history" => match string_arg(args, "action") {
            Ok(action @ ("undo" | "redo")) => edit(ctx, &json!({ "op": action }), None),
            Ok(other) => Err(format!("action must be undo or redo, not \"{other}\"")),
            Err(err) => Err(err),
        },
        "stack_load" => stack_load(ctx, args),
        "stack_export" => stack_export(ctx, args),
        "inspect_image" => ctx
            .roots
            .resolve(string_arg(args, "path").unwrap_or(""))
            .and_then(|path| {
                ctx.engine
                    .call(&json!({ "op": "inspect_image", "path": path }))
            })
            .map(|reply| {
                let mut info = reply;
                for key in ["ok", "state", "rev"] {
                    info.as_object_mut().map(|map| map.remove(key));
                }
                Outcome::ok(info)
            }),
        "open_image" => ctx
            .roots
            .resolve(string_arg(args, "path").unwrap_or(""))
            .and_then(|path| {
                ctx.engine
                    .call(&json!({ "op": "open_image", "path": path, "quality": "proxy" }))
            })
            .map(|reply| {
                Outcome::ok(json!({
                    "image": reply["state"]["image"],
                    "width": reply["preview"]["source_width"],
                    "height": reply["preview"]["source_height"],
                }))
            }),
        "preview" => preview(ctx, args),
        "run" => run(ctx, args, progress),
        _ => return None,
    };
    Some(result.unwrap_or_else(Outcome::err))
}

fn info(ctx: &Ctx<'_>) -> Result<Outcome, String> {
    let reply = ctx.engine.call(&json!({ "op": "info" }))?;
    Ok(Outcome::ok(json!({
        "app": reply["app"],
        "version": reply["version"],
        "mode": ctx.engine.mode(),
        "allowed_folders": ctx.roots.describe(),
        "backends": reply["backends"],
        "image": reply["state"]["image"],
        "tools": definitions().len(),
    })))
}

fn list_operations(ctx: &Ctx<'_>, args: &Value) -> Result<Outcome, String> {
    let reply = ctx.engine.call(&json!({ "op": "catalog" }))?;
    let category = args
        .get("category")
        .and_then(Value::as_str)
        .map(str::to_lowercase);
    let search = args
        .get("search")
        .and_then(Value::as_str)
        .map(str::to_lowercase);
    let detail = flag(args, "detail");
    let operations: Vec<Value> = reply["catalog"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|op| {
            category.as_ref().is_none_or(|wanted| {
                op["category"]
                    .as_str()
                    .is_some_and(|c| c.to_lowercase() == *wanted)
            })
        })
        .filter(|op| {
            search.as_ref().is_none_or(|word| {
                let text = format!(
                    "{} {} {}",
                    op["id"].as_str().unwrap_or(""),
                    op["name"].as_str().unwrap_or(""),
                    op["family"].as_str().unwrap_or("")
                )
                .to_lowercase();
                word.split_whitespace().all(|part| text.contains(part))
            })
        })
        .map(|op| {
            if detail {
                return op;
            }
            let params: Vec<Value> = op["params"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|param| param["key"].clone())
                .collect();
            json!({
                "id": op["id"], "name": op["name"], "family": op["family"],
                "category": op["category"], "backend": op["backend"],
                "inputs": op["inputs"], "outputs": op["outputs"], "params": params,
            })
        })
        .collect();
    Ok(Outcome::ok(
        json!({ "count": operations.len(), "operations": operations }),
    ))
}

fn describe_operation(ctx: &Ctx<'_>, args: &Value) -> Result<Outcome, String> {
    let id = string_arg(args, "id")?;
    let reply = ctx.engine.call(&json!({ "op": "catalog" }))?;
    reply["catalog"]
        .as_array()
        .and_then(|ops| ops.iter().find(|op| op["id"] == id))
        .cloned()
        .map(Outcome::ok)
        .ok_or_else(|| {
            format!("there is no operation \"{id}\". Use list_operations to see the ids.")
        })
}

/// Send an edit and hand back the new stack, with `extra` merged in.
fn edit(ctx: &Ctx<'_>, request: &Value, extra: Option<Value>) -> Result<Outcome, String> {
    let reply = ctx.engine.call(request)?;
    let mut out = json!({ "stack": stack_of(&reply) });
    if let Some(Value::Object(extra)) = extra {
        for (key, value) in extra {
            out[key] = value;
        }
    }
    if let Some(id) = reply.get("id") {
        out["id"] = id.clone();
    }
    Ok(Outcome::ok(out))
}

fn stack_add(ctx: &Ctx<'_>, args: &Value) -> Result<Outcome, String> {
    let mut request = json!({ "op": "insert", "fn": string_arg(args, "fn")? });
    if let Some(params) = args.get("params") {
        request["params"] = params.clone();
    }
    if let Some(after) = args.get("after").and_then(Value::as_str) {
        request["after"] = json!(after);
    }
    edit(ctx, &request, None)
}

fn stack_update(ctx: &Ctx<'_>, args: &Value) -> Result<Outcome, String> {
    let id = string_arg(args, "id")?;
    let mut last = None;
    if let Some(params) = args.get("params") {
        last = Some(
            ctx.engine
                .call(&json!({ "op": "params", "id": id, "merge": true, "params": params }))?,
        );
    }
    if let Some(enabled) = args.get("enabled").and_then(Value::as_bool) {
        last = Some(
            ctx.engine
                .call(&json!({ "op": "enable", "id": id, "enabled": enabled }))?,
        );
    }
    if let Some(inputs) = args.get("inputs").and_then(Value::as_object) {
        for (slot, producer) in inputs {
            last = Some(
                ctx.engine
                    .call(&json!({ "op": "bind", "id": id, "slot": slot, "producer": producer }))?,
            );
        }
    }
    let reply = match last {
        Some(reply) => reply,
        None => return Err("give params, enabled or inputs to change".to_owned()),
    };
    Ok(Outcome::ok(json!({ "stack": stack_of(&reply) })))
}

fn stack_move(ctx: &Ctx<'_>, args: &Value) -> Result<Outcome, String> {
    let id = string_arg(args, "id")?;
    let to = args
        .get("to")
        .and_then(Value::as_u64)
        .ok_or("to is required and must be a whole number")?;
    edit(ctx, &json!({ "op": "move", "id": id, "to": to }), None)
}

fn stack_load(ctx: &Ctx<'_>, args: &Value) -> Result<Outcome, String> {
    let request = match (args.get("path").and_then(Value::as_str), args.get("stack")) {
        (Some(path), _) => json!({ "op": "load", "path": ctx.roots.resolve(path)? }),
        (None, Some(stack)) => json!({ "op": "load", "json": stack }),
        (None, None) => return Err("give a path or a stack".to_owned()),
    };
    edit(ctx, &request, None)
}

fn stack_export(ctx: &Ctx<'_>, args: &Value) -> Result<Outcome, String> {
    let reply = ctx.engine.call(&json!({ "op": "state" }))?;
    // `fed_by` is the engine's note on bindings it worked out, not part of the document.
    let mut lines = reply["state"]["lines"].clone();
    for line in lines.as_array_mut().into_iter().flatten() {
        line.as_object_mut().map(|map| map.remove("fed_by"));
    }
    let document = json!({ "version": reply["state"]["version"], "lines": lines });
    let mut out = json!({ "stack": document });
    if let Some(path) = args.get("path").and_then(Value::as_str) {
        let path = ctx.roots.resolve(path)?;
        if path.exists() && !flag(args, "overwrite") {
            return Err(format!(
                "{} already exists. Pass overwrite: true to replace it.",
                path.display()
            ));
        }
        ctx.engine.call(&json!({ "op": "save", "path": path }))?;
        out["path"] = json!(path.display().to_string());
    }
    Ok(Outcome::ok(out))
}

fn preview(ctx: &Ctx<'_>, args: &Value) -> Result<Outcome, String> {
    if let Some(image) = args.get("image").and_then(Value::as_str) {
        let path = ctx.roots.resolve(image)?;
        ctx.engine
            .call(&json!({ "op": "open_image", "path": path, "quality": "proxy" }))?;
    }
    let state = ctx.engine.call(&json!({ "op": "state" }))?;
    if state["state"]["image"].is_null() {
        return Err("no image is open. Pass image, or call open_image first.".to_owned());
    }
    let through = match args.get("line") {
        None | Some(Value::Null) => json!("end"),
        Some(Value::String(word)) if word == "end" || word == "source" => json!(word),
        Some(Value::String(id)) => {
            let position = state["state"]["lines"]
                .as_array()
                .and_then(|lines| lines.iter().position(|line| line["id"] == id.as_str()))
                .ok_or_else(|| format!("there is no line \"{id}\""))?;
            json!(position)
        }
        Some(number @ Value::Number(_)) => number.clone(),
        Some(_) => return Err("line must be an id, an index, \"end\" or \"source\"".to_owned()),
    };
    let max_edge = args.get("max_edge").and_then(Value::as_u64).unwrap_or(1024);
    let quality = if flag(args, "full") { "full" } else { "proxy" };
    let reply = ctx.engine.call(&json!({
        "op": "preview", "through": through, "max_edge": max_edge, "quality": quality,
    }))?;
    let preview = &reply["preview"];
    let png = preview["png"]
        .as_str()
        .ok_or("the engine returned no picture")?;
    Ok(Outcome {
        structured: json!({
            "width": preview["width"],
            "height": preview["height"],
            "source_width": preview["source_width"],
            "source_height": preview["source_height"],
            "reduced": preview["proxy"],
            "lines_run": preview["computed"],
            "line": through,
            "alerts": state["state"]["alerts"],
        }),
        extra: vec![json!({ "type": "image", "data": png, "mimeType": "image/png" })],
        is_error: false,
    })
}

fn run(ctx: &Ctx<'_>, args: &Value, progress: Progress<'_>) -> Result<Outcome, String> {
    let input = ctx.roots.resolve(string_arg(args, "input")?)?;
    let output = ctx.roots.resolve(string_arg(args, "output")?)?;
    let request = json!({
        "op": "batch", "input": input, "output": output,
        "recursive": flag(args, "recursive"), "dry_run": flag(args, "dry_run"),
    });
    let done = AtomicBool::new(false);
    let reply = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(250));
                if let Ok(reply) = ctx.engine.call(&json!({ "op": "batch_progress" })) {
                    let batch = &reply["batch"];
                    progress(
                        batch["done"].as_u64().unwrap_or(0),
                        batch["total"].as_u64().unwrap_or(0),
                    );
                }
            }
        });
        let reply = ctx.engine.call(&request);
        done.store(true, Ordering::SeqCst);
        reply
    })?;
    let mut result = reply["result"].clone();
    // A long folder would flood the agent. Failures come first, then the rest, capped.
    if let Some(files) = result["files"].as_array().cloned() {
        let total = files.len();
        let mut sorted = files;
        sorted.sort_by_key(|file| file["status"] != "failed");
        sorted.truncate(200);
        result["files_shown"] = json!(sorted.len());
        result["files_total"] = json!(total);
        result["files"] = json!(sorted);
    }
    Ok(Outcome::ok(result))
}
