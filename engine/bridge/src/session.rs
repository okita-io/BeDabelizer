//! One open stack, the image being previewed, and the calls the UI makes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use bedabelizer_core::CancelToken;
use bedabelizer_core::batch::{BatchControl, BatchRequest, run_batch_with};
use bedabelizer_core::error::{EngineError, ErrorCode};
use bedabelizer_core::io;
use bedabelizer_core::ops::{builtin_registry, fit_long_edge};
use bedabelizer_core::output::{FormatState, OutputFormat};
use bedabelizer_core::params::{ParamType, Params, validate_params};
use bedabelizer_core::preview::{PreviewCache, Quality, render};
use bedabelizer_core::registry::{Backend, Backends, Category, OpSpec, Registry};
use bedabelizer_core::settings::Settings;
use bedabelizer_core::stack::Stack;
use bedabelizer_core::value::Rgba;
use serde_json::{Value, json};

static SESSION: LazyLock<Mutex<Session>> = LazyLock::new(|| Mutex::new(Session::new()));

/// The batch that is running now, or the last one that ran. Progress and cancel read
/// this without taking the session lock, so they work while a batch holds a worker.
static BATCH: LazyLock<Mutex<Arc<BatchControl>>> =
    LazyLock::new(|| Mutex::new(Arc::new(BatchControl::new())));
static BATCH_RUNNING: AtomicBool = AtomicBool::new(false);

/// Token of the preview that is running now. A new preview request, or any edit to the
/// document, cancels it, so only the newest request keeps working.
static PREVIEW: LazyLock<Mutex<Arc<CancelToken>>> =
    LazyLock::new(|| Mutex::new(Arc::new(CancelToken::new())));

/// Calls that change what a preview would show. They stop a render that is still going.
const EDITING_OPS: &[&str] = &[
    "insert", "remove", "enable", "select", "params", "move", "undo", "redo", "load", "new",
];

/// The document the window is editing.
pub struct Session {
    stack: Stack,
    image: Option<PathBuf>,
    settings: Settings,
    registry: Arc<Registry>,
    cache: Arc<Mutex<PreviewCache>>,
}

impl Session {
    #[must_use]
    pub fn new() -> Self {
        let settings = Settings::default();
        Self {
            stack: Stack::new(),
            image: None,
            cache: Arc::new(Mutex::new(PreviewCache::new(settings.cache_bytes))),
            settings,
            registry: Arc::new(builtin_registry()),
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

/// Call the process-wide session. The UI has one document.
///
/// A batch does not hold the session lock while it runs, so the UI can still ask for
/// progress or cancel it from another call.
pub fn call(request: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(request).ok();
    let op = parsed
        .as_ref()
        .and_then(|value| value.get("op"))
        .and_then(Value::as_str)
        .unwrap_or("");
    match (op, parsed.as_ref()) {
        ("batch_progress", _) => return batch_progress(),
        ("batch_cancel", _) => return batch_cancel(),
        ("batch", Some(value)) => return call_batch(value),
        ("preview", Some(value)) => return call_preview(value),
        ("open_image", Some(value)) => return call_open_image(value),
        ("preview_cancel", _) => {
            cancel_preview();
            return json!({ "ok": true }).to_string();
        }
        _ => {}
    }
    if EDITING_OPS.contains(&op) {
        cancel_preview();
    }
    let mut session = SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    call_session(&mut session, request)
}

/// Like `call`, but a panic becomes an error response. Unwinding out of the C ABI would
/// abort the whole app.
pub fn call_guarded(request: &str) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(request))).unwrap_or_else(|_| {
        fail(EngineError::new(
            ErrorCode::BackendFailed,
            "the engine hit an internal error; the document may need to be reopened",
        ))
    })
}

/// Stop the preview that is running, if any.
fn cancel_preview() {
    PREVIEW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .cancel();
}

/// Cancel the running preview and return the token for a new one.
fn begin_preview() -> Arc<CancelToken> {
    let mut current = PREVIEW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    current.cancel();
    let token = Arc::new(CancelToken::new());
    *current = Arc::clone(&token);
    token
}

fn lock_session() -> std::sync::MutexGuard<'static, Session> {
    SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A preview request, detached from the session so it can run without holding the
/// session lock. Edits and newer previews therefore never wait behind it.
struct PreviewJob {
    stack: Stack,
    path: PathBuf,
    settings: Settings,
    registry: Arc<Registry>,
    cache: Arc<Mutex<PreviewCache>>,
    quality: Quality,
}

fn quality_of(value: &Value) -> Quality {
    match value.get("quality").and_then(Value::as_str) {
        Some("proxy") => Quality::Proxy,
        _ => Quality::Full,
    }
}

fn make_job(session: &Session, quality: Quality) -> Option<PreviewJob> {
    Some(PreviewJob {
        stack: session.stack.clone(),
        path: session.image.clone()?,
        settings: session.settings.clone(),
        registry: Arc::clone(&session.registry),
        cache: Arc::clone(&session.cache),
        quality,
    })
}

fn call_preview(value: &Value) -> String {
    let quality = quality_of(value);
    let token = begin_preview();
    let job = make_job(&lock_session(), quality);
    let result = match job {
        Some(job) => run_preview(&job, &token),
        None => Ok(Value::Null),
    };
    respond(
        &lock_session(),
        result.map(|preview| json!({ "preview": preview })),
    )
}

fn call_open_image(value: &Value) -> String {
    let quality = quality_of(value);
    let path = match required_str(value, "path") {
        Ok(path) => PathBuf::from(path),
        Err(err) => return fail(err),
    };
    let token = begin_preview();
    let (job, previous) = {
        let mut session = lock_session();
        let previous = session.image.replace(path.clone());
        (make_job(&session, quality), previous)
    };
    let result = match job {
        Some(job) => run_preview(&job, &token),
        None => Ok(Value::Null),
    };
    let mut session = lock_session();
    if let Err(err) = &result {
        // An image that cannot be decoded must not replace the one already open. A
        // cancelled render says nothing about the file, and a newer open may have won.
        if err.code != ErrorCode::Cancelled && session.image.as_ref() == Some(&path) {
            session.image = previous;
        }
    }
    respond(
        &session,
        result.map(|preview| json!({ "preview": preview })),
    )
}

fn call_batch(value: &Value) -> String {
    let built = {
        let session = SESSION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        batch_request(&session, value)
    };
    let result = built.and_then(run_batch_op);
    let session = SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    respond(&session, result)
}

fn respond(session: &Session, result: Result<Value, EngineError>) -> String {
    match result {
        Ok(mut body) => {
            body["ok"] = json!(true);
            body["state"] = state(session);
            body.to_string()
        }
        Err(err) => fail(err),
    }
}

fn batch_progress() -> String {
    let control = BATCH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let (done, total) = control.progress();
    json!({
        "ok": true,
        "batch": {
            "running": BATCH_RUNNING.load(Ordering::SeqCst),
            "done": done,
            "total": total,
            "cancelled": control.is_cancelled(),
        },
    })
    .to_string()
}

fn batch_cancel() -> String {
    BATCH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .cancel();
    json!({ "ok": true }).to_string()
}

fn batch_request(session: &Session, value: &Value) -> Result<BatchRequest, EngineError> {
    Ok(BatchRequest {
        stack: session.stack.clone(),
        input: PathBuf::from(required_str(value, "input")?),
        output: PathBuf::from(required_str(value, "output")?),
        settings: session.settings.clone(),
        recursive: value
            .get("recursive")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        dry_run: value
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        allow_no_save: false,
    })
}

/// Releases the "a batch is running" flag even if the batch panics.
struct RunningGuard;

impl Drop for RunningGuard {
    fn drop(&mut self) {
        BATCH_RUNNING.store(false, Ordering::SeqCst);
    }
}

fn run_batch_op(request: BatchRequest) -> Result<Value, EngineError> {
    if BATCH_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(EngineError::new(
            ErrorCode::Usage,
            "a batch is already running",
        ));
    }
    let _guard = RunningGuard;
    let control = Arc::new(BatchControl::new());
    *BATCH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::clone(&control);
    let report = run_batch_with(&request, &control)?;
    Ok(json!({ "report": report.to_text(), "cancelled": report.cancelled }))
}

/// Call a specific session. Tests use this so they do not share the UI document.
pub fn call_session(session: &mut Session, request: &str) -> String {
    let value: Value = match serde_json::from_str(request) {
        Ok(value) => value,
        Err(err) => return fail(EngineError::new(ErrorCode::Usage, err.to_string())),
    };
    let op = value.get("op").and_then(Value::as_str).unwrap_or("");
    let result = dispatch(session, op, &value);
    respond(session, result)
}

fn dispatch(session: &mut Session, op: &str, value: &Value) -> Result<Value, EngineError> {
    match op {
        "catalog" => Ok(json!({ "catalog": catalog(&session.registry) })),
        "state" | "new" => {
            if op == "new" {
                session.stack = Stack::new();
            }
            Ok(json!({}))
        }
        "load" => {
            let path = required_str(value, "path")?;
            let text = std::fs::read_to_string(&path)
                .map_err(|err| EngineError::new(ErrorCode::Io, format!("{path}: {err}")))?;
            session.stack = Stack::from_json(&text)?;
            Ok(json!({}))
        }
        "save" => {
            let path = required_str(value, "path")?;
            let text = session.stack.to_json()?;
            std::fs::write(&path, text)
                .map_err(|err| EngineError::new(ErrorCode::Io, format!("{path}: {err}")))?;
            Ok(json!({}))
        }
        "insert" => {
            let func = required_str(value, "fn")?;
            let spec = session.registry.spec(&func).ok_or_else(|| {
                EngineError::new(
                    ErrorCode::UnknownFn,
                    format!("unknown operation \"{func}\""),
                )
            })?;
            let mut params = Params::new();
            for param in &spec.params {
                params.insert(param.key, param.default_json());
            }
            session.stack.insert_below(func, params);
            Ok(json!({}))
        }
        "remove" => {
            session.stack.remove_selected();
            Ok(json!({}))
        }
        "enable" => {
            let id = required_str(value, "id")?;
            let enabled = value
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            session.stack.set_enabled(&id, enabled);
            Ok(json!({}))
        }
        "select" => {
            let index = match value.get("index") {
                None | Some(Value::Null) => None,
                Some(other) => Some(json_index(other)?),
            };
            session.stack.select(index);
            Ok(json!({}))
        }
        "params" => {
            let id = required_str(value, "id")?;
            let params = params_from(value.get("params").unwrap_or(&Value::Null));
            if let Some(line) = session.stack.lines().iter().find(|line| line.id == id) {
                if let Some(spec) = session.registry.spec(&line.func) {
                    validate_params(&spec.params, &params)?;
                }
            }
            session.stack.set_params(&id, params);
            Ok(json!({}))
        }
        "move" => {
            let from = json_index(value.get("from").unwrap_or(&Value::Null))?;
            let to = json_index(value.get("to").unwrap_or(&Value::Null))?;
            session.stack.move_line(from, to);
            Ok(json!({}))
        }
        "undo" => {
            session.stack.undo();
            Ok(json!({}))
        }
        "redo" => {
            session.stack.redo();
            Ok(json!({}))
        }
        "open_image" => {
            let path = PathBuf::from(required_str(value, "path")?);
            // An image that cannot be decoded must not replace the one already open.
            let previous = session.image.replace(path);
            match preview_now(session, quality_of(value)) {
                Ok(preview) => Ok(json!({ "preview": preview })),
                Err(err) => {
                    session.image = previous;
                    Err(err)
                }
            }
        }
        "preview" => Ok(json!({ "preview": preview_now(session, quality_of(value))? })),
        "batch" => run_batch_op(batch_request(session, value)?),
        "batch_progress" | "batch_cancel" => Ok(json!({})),
        #[cfg(test)]
        "panic_for_test" => panic!("forced panic"),
        _ => Err(EngineError::new(
            ErrorCode::Usage,
            format!("unknown call \"{op}\""),
        )),
    }
}

fn preview_now(session: &Session, quality: Quality) -> Result<Value, EngineError> {
    match make_job(session, quality) {
        Some(job) => run_preview(&job, &CancelToken::new()),
        None => Ok(Value::Null),
    }
}

fn run_preview(job: &PreviewJob, cancel: &CancelToken) -> Result<Value, EngineError> {
    let mut cache = job
        .cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let rendered = render(
        &mut cache,
        &job.stack,
        &job.registry,
        &Backends::native_only(),
        &job.settings,
        &job.path,
        job.stack.selection(),
        job.quality,
        cancel,
    )?;
    let stats = cache.stats();
    drop(cache);
    cancel.check()?;
    let shown = fit_long_edge(&rendered.image, job.settings.proxy_long_edge)?;
    let bytes = io::encode(
        &shown,
        &FormatState {
            format: OutputFormat::Png,
            quality: 80,
            lossless: true,
            background: Rgba::new(255, 255, 255, 255),
        },
    )?;
    Ok(json!({
        "png": base64(&bytes),
        "width": shown.width(),
        "height": shown.height(),
        "source_width": rendered.source_width,
        "source_height": rendered.source_height,
        "proxy": rendered.scale < 1.0,
        "scale": rendered.scale,
        "computed": rendered.computed,
        "cache_hit": rendered.resumed_after.is_some(),
        "skipped": rendered
            .alerts
            .iter()
            .map(|alert| alert.line_id.clone())
            .collect::<Vec<_>>(),
        "cache": { "entries": stats.entries, "bytes": stats.bytes, "hits": stats.hits, "misses": stats.misses },
    }))
}

fn state(session: &Session) -> Value {
    let text = session.stack.to_json().unwrap_or_else(|_| "{}".to_owned());
    let mut value: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    let alerts = session
        .stack
        .alerts(&session.registry, &Backends::native_only());
    value["selection"] = json!(session.stack.selection());
    value["undo"] = json!(session.stack.undo_depth());
    value["redo"] = json!(session.stack.redo_depth());
    value["image"] = json!(
        session
            .image
            .as_ref()
            .map(|path| path.display().to_string())
    );
    value["alerts"] = json!(
        alerts
            .iter()
            .map(|alert| {
                json!({
                    "line_id": alert.line_id,
                    "code": alert.code.as_str(),
                    "message": alert.message,
                })
            })
            .collect::<Vec<_>>()
    );
    value
}

fn catalog(registry: &Registry) -> Vec<Value> {
    registry
        .list(Backends::native_only())
        .iter()
        .map(spec_json)
        .collect()
}

fn spec_json(spec: &OpSpec) -> Value {
    json!({
        "id": spec.id,
        "name": spec.name,
        "family": spec.family,
        "category": category_name(spec.category),
        "backend": backend_name(spec.backend),
        "changes_geometry": spec.changes_geometry,
        "inputs": spec.inputs.iter().map(|slot| json!({
            "name": slot.name,
            "type": slot.ty.as_str(),
            "required": slot.required,
        })).collect::<Vec<_>>(),
        "outputs": spec.outputs.iter().map(|slot| json!({
            "name": slot.name,
            "type": slot.ty.as_str(),
        })).collect::<Vec<_>>(),
        "params": spec.params.iter().map(|param| {
            let (min, max, choices) = match &param.ty {
                ParamType::Int { min, max, .. } => (Some(*min as f64), Some(*max as f64), Vec::new()),
                ParamType::Float { min, max, .. }
                | ParamType::Percent { min, max, .. }
                | ParamType::Angle { min, max, .. }
                | ParamType::Range { min, max, .. } => (Some(*min), Some(*max), Vec::new()),
                ParamType::Enum { choices, .. } => {
                    (None, None, choices.iter().map(|choice| (*choice).to_owned()).collect())
                }
                _ => (None, None, Vec::new()),
            };
            json!({
                "key": param.key,
                "label": param.label,
                "kind": param_kind(&param.ty),
                "default": param.default_json(),
                "help": param.help,
                "min": min,
                "max": max,
                "choices": choices,
            })
        }).collect::<Vec<_>>(),
    })
}

fn param_kind(ty: &ParamType) -> &'static str {
    match ty {
        ParamType::Int { .. } => "int",
        ParamType::Float { .. } => "float",
        ParamType::Percent { .. } => "percent",
        ParamType::Angle { .. } => "angle",
        ParamType::Bool { .. } => "bool",
        ParamType::String { .. } => "string",
        ParamType::Enum { .. } => "enum",
        ParamType::Color { .. } => "color",
        ParamType::Point { .. } => "point",
        ParamType::Rect { .. } => "rect",
        ParamType::Size { .. } => "size",
        ParamType::Range { .. } => "range",
        ParamType::Path { .. } => "path",
        ParamType::Curve { .. } => "curve",
        ParamType::ColorList { .. } => "colorlist",
        ParamType::Font { .. } => "font",
    }
}

fn category_name(category: Category) -> &'static str {
    match category {
        Category::Geometry => "Geometry",
        Category::Values => "Values",
        Category::Selection => "Selection",
        Category::ColorTone => "Color and tone",
        Category::Filters => "Filters",
        Category::Compositing => "Compositing",
        Category::Metadata => "Metadata",
        Category::Flow => "Flow",
        Category::Output => "Output",
    }
}

fn backend_name(backend: Backend) -> &'static str {
    match backend {
        Backend::Native => "native",
        Backend::Magick => "magick",
        Backend::Ffmpeg => "ffmpeg",
    }
}

fn params_from(value: &Value) -> Params {
    let mut params = Params::new();
    if let Some(map) = value.as_object() {
        for (key, item) in map {
            params.insert(key, item.clone());
        }
    }
    params
}

fn required_str(value: &Value, key: &str) -> Result<String, EngineError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| EngineError::new(ErrorCode::Usage, format!("{key} is required")))
}

fn json_index(value: &Value) -> Result<usize, EngineError> {
    let number = value.as_u64().ok_or_else(|| {
        EngineError::new(ErrorCode::Usage, "an index must be a non-negative number")
    })?;
    usize::try_from(number).map_err(|_| EngineError::new(ErrorCode::Usage, "an index is too large"))
}

fn fail(err: EngineError) -> String {
    json!({
        "ok": false,
        "code": err.code.as_str(),
        "message": err.message,
    })
    .to_string()
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut index = 0;
    while index + 3 <= data.len() {
        let chunk = u32::from(data[index]) << 16
            | u32::from(data[index + 1]) << 8
            | u32::from(data[index + 2]);
        out.push(TABLE[((chunk >> 18) & 63) as usize] as char);
        out.push(TABLE[((chunk >> 12) & 63) as usize] as char);
        out.push(TABLE[((chunk >> 6) & 63) as usize] as char);
        out.push(TABLE[(chunk & 63) as usize] as char);
        index += 3;
    }
    let rest = data.len() - index;
    if rest == 1 {
        let chunk = u32::from(data[index]) << 16;
        out.push(TABLE[((chunk >> 18) & 63) as usize] as char);
        out.push(TABLE[((chunk >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rest == 2 {
        let chunk = u32::from(data[index]) << 16 | u32::from(data[index + 1]) << 8;
        out.push(TABLE[((chunk >> 18) & 63) as usize] as char);
        out.push(TABLE[((chunk >> 12) & 63) as usize] as char);
        out.push(TABLE[((chunk >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_insert_preview_and_batch() {
        let mut session = Session::new();
        let catalog = call_session(&mut session, r#"{"op":"catalog"}"#);
        assert!(catalog.contains("resize_pct"));
        assert!(catalog.contains("\"ok\":true"));

        let inserted = call_session(&mut session, r#"{"op":"insert","fn":"resize_pct"}"#);
        assert!(inserted.contains("resize_pct"));

        let root = std::env::temp_dir().join(format!("bedabelizer-gui-{}", std::process::id()));
        let input = root.join("in");
        let output = root.join("out");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&input).unwrap();
        let image =
            bedabelizer_core::Image::from_rgba8(4, 2, [200, 10, 10, 255].repeat(8)).unwrap();
        let format = FormatState {
            format: OutputFormat::Png,
            quality: 80,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        let source = input.join("photo.png");
        std::fs::write(&source, io::encode(&image, &format).unwrap()).unwrap();

        let opened = call_session(
            &mut session,
            &json!({"op": "open_image", "path": source}).to_string(),
        );
        let opened: Value = serde_json::from_str(&opened).unwrap();
        assert_eq!(opened["ok"], true);
        assert_eq!(opened["preview"]["source_width"], 4);
        assert!(
            opened["preview"]["png"]
                .as_str()
                .unwrap()
                .starts_with("iVBOR")
        );

        call_session(&mut session, r#"{"op":"insert","fn":"set_format"}"#);
        call_session(&mut session, r#"{"op":"insert","fn":"save"}"#);
        let report = call_session(
            &mut session,
            &json!({
                "op": "batch",
                "input": input,
                "output": output,
            })
            .to_string(),
        );
        let report: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(report["ok"], true, "{report}");
        assert!(
            output.join("photo.png").is_file()
                || std::fs::read_dir(&output).unwrap().next().is_some()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_panic_inside_a_call_becomes_an_error_response() {
        let response: Value =
            serde_json::from_str(&call_guarded(r#"{"op":"panic_for_test"}"#)).unwrap();
        assert_eq!(response["ok"], false);
        assert_eq!(response["code"], "E_BACKEND_FAILED");
        // The session still answers afterwards, even though the panic poisoned its lock.
        let after: Value = serde_json::from_str(&call_guarded(r#"{"op":"state"}"#)).unwrap();
        assert_eq!(after["ok"], true);
    }

    #[test]
    fn progress_and_cancel_do_not_wait_for_the_session_lock() {
        let _held = SESSION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let progress: Value = serde_json::from_str(&call(r#"{"op":"batch_progress"}"#)).unwrap();
        assert_eq!(progress["ok"], true);
        assert_eq!(progress["batch"]["running"], false);
        let cancel: Value = serde_json::from_str(&call(r#"{"op":"batch_cancel"}"#)).unwrap();
        assert_eq!(cancel["ok"], true);
    }

    fn call_json(session: &mut Session, request: Value) -> Value {
        serde_json::from_str(&call_session(session, &request.to_string())).unwrap()
    }

    #[test]
    fn repeated_previews_come_from_the_cache_and_a_bad_image_keeps_the_open_one() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let image =
            bedabelizer_core::Image::from_rgba8(8, 8, [30, 60, 90, 255].repeat(64)).unwrap();
        let format = FormatState {
            format: OutputFormat::Png,
            quality: 80,
            lossless: true,
            background: Rgba::new(255, 255, 255, 255),
        };
        let good = dir.join("good.png");
        std::fs::write(&good, io::encode(&image, &format).unwrap()).unwrap();
        let bad = dir.join("bad.png");
        std::fs::write(&bad, b"not an image").unwrap();

        let mut session = Session::new();
        call_json(&mut session, json!({"op": "insert", "fn": "flip_h"}));
        call_json(&mut session, json!({"op": "insert", "fn": "flip_v"}));
        let first = call_json(&mut session, json!({"op": "open_image", "path": good}));
        assert_eq!(first["preview"]["computed"], 2);
        assert_eq!(first["preview"]["cache_hit"], false);

        let again = call_json(&mut session, json!({"op": "preview"}));
        assert_eq!(again["preview"]["computed"], 0);
        assert_eq!(again["preview"]["cache_hit"], true);

        call_json(&mut session, json!({"op": "select", "index": 0}));
        let earlier = call_json(&mut session, json!({"op": "preview"}));
        assert_eq!(earlier["preview"]["computed"], 0);

        let refused = call_json(&mut session, json!({"op": "open_image", "path": bad}));
        assert_eq!(refused["ok"], false);
        let still = call_json(&mut session, json!({"op": "state"}));
        assert_eq!(still["state"]["image"], good.display().to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_png(path: &std::path::Path, width: u32, height: u32) {
        let image = bedabelizer_core::Image::from_rgba8(
            width,
            height,
            [30, 60, 90, 255].repeat((width * height) as usize),
        )
        .unwrap();
        let format = FormatState {
            format: OutputFormat::Png,
            quality: 80,
            lossless: true,
            background: Rgba::new(255, 255, 255, 255),
        };
        std::fs::write(path, io::encode(&image, &format).unwrap()).unwrap();
    }

    #[test]
    fn a_proxy_preview_is_small_and_a_full_preview_still_reports_the_real_size() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-proxy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.png");
        write_png(&big, 400, 300);

        let mut session = Session::new();
        session.settings.proxy_long_edge = 100;
        call_json(&mut session, json!({"op": "insert", "fn": "flip_h"}));
        let proxy = call_json(
            &mut session,
            json!({"op": "open_image", "path": big, "quality": "proxy"}),
        );
        assert_eq!(proxy["preview"]["proxy"], true, "{proxy}");
        assert_eq!(proxy["preview"]["width"], 100);
        assert_eq!(proxy["preview"]["source_width"], 400);

        let full = call_json(&mut session, json!({"op": "preview", "quality": "full"}));
        assert_eq!(full["preview"]["proxy"], false);
        assert_eq!(full["preview"]["source_width"], 400);
        assert_eq!(
            full["preview"]["computed"], 1,
            "the proxy result is not reused for the full render"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_preview_or_any_edit_cancels_the_one_that_is_running() {
        let first = begin_preview();
        let second = begin_preview();
        assert!(
            first.is_cancelled(),
            "a newer request cancels the older one"
        );
        assert!(!second.is_cancelled());

        call(r#"{"op":"preview_cancel"}"#);
        assert!(second.is_cancelled());

        let third = begin_preview();
        call(r#"{"op":"select","index":null}"#);
        assert!(
            third.is_cancelled(),
            "an edit makes the running preview stale"
        );

        let untouched = begin_preview();
        call(r#"{"op":"batch_progress"}"#);
        call(r#"{"op":"catalog"}"#);
        assert!(!untouched.is_cancelled(), "reads leave the preview alone");
    }

    #[test]
    fn a_cancelled_preview_reports_the_cancel_code_and_leaves_the_session_alone() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        write_png(&path, 8, 8);
        let mut session = Session::new();
        call_json(&mut session, json!({"op": "insert", "fn": "flip_h"}));
        call_json(&mut session, json!({"op": "open_image", "path": path}));

        let job = make_job(&session, Quality::Full).unwrap();
        let token = CancelToken::new();
        token.cancel();
        let err = run_preview(&job, &token).unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
        let after = call_json(&mut session, json!({"op": "state"}));
        assert_eq!(after["state"]["image"], path.display().to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
