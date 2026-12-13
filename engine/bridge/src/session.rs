//! One open stack, the image being previewed, and the calls the UI makes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

use bedabelizer_core::CancelToken;
use bedabelizer_core::batch::{BatchControl, BatchRequest, run_batch_with};
use bedabelizer_core::components;
use bedabelizer_core::control::{ControlServer, control_dir};
use bedabelizer_core::error::{EngineError, ErrorCode};
use bedabelizer_core::io;
use bedabelizer_core::ops::{builtin_registry, fit_long_edge};
use bedabelizer_core::output::{FormatState, OutputFormat};
use bedabelizer_core::params::{Params, validate_params};
use bedabelizer_core::preview::{PreviewCache, Quality, render, tint_selection};
use bedabelizer_core::registry::{Backends, Registry};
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

/// Counts changes to the document. A client that watches the app (the window itself, or an
/// agent) asks whether the count moved since it last looked.
static REVISION: LazyLock<(Mutex<u64>, Condvar)> =
    LazyLock::new(|| (Mutex::new(0), Condvar::new()));

/// Component downloads that are running or have run, by component id. Read without the
/// session lock so the Settings panel can show progress while a preview runs.
static INSTALLS: LazyLock<
    Mutex<std::collections::HashMap<&'static str, Arc<components::Install>>>,
> = LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

/// The running control socket, when agent control is switched on.
static CONTROL: Mutex<Option<ControlServer>> = Mutex::new(None);

/// Calls that leave the document as it was. Every other successful call bumps the revision.
const READ_ONLY_OPS: &[&str] = &[
    "state",
    "catalog",
    "preview",
    "batch",
    "batch_progress",
    "batch_cancel",
    "model_status",
    "preview_cancel",
    "inspect_image",
    "list_images",
    "info",
    "wait_change",
    "control_start",
    "control_stop",
    "control_status",
];

fn revision() -> u64 {
    *REVISION
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn bump_revision() {
    let mut rev = REVISION
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *rev += 1;
    REVISION.1.notify_all();
}

/// Block until the revision is past `since` or `timeout` runs out. Returns the revision.
fn wait_for_revision(since: u64, timeout: std::time::Duration) -> u64 {
    let guard = REVISION
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (guard, _) = REVISION
        .1
        .wait_timeout_while(guard, timeout, |rev| *rev <= since)
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard
}

fn control_status() -> Value {
    let guard = CONTROL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    json!({
        "running": guard.is_some(),
        "socket": guard.as_ref().map(|server| server.path().display().to_string()),
    })
}

/// Calls that change what a preview would show. They stop a render that is still going.
const EDITING_OPS: &[&str] = &[
    "insert",
    "remove",
    "enable",
    "select",
    "params",
    "move",
    "undo",
    "redo",
    "load",
    "new",
    "set_alpha_backdrop",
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
        ("components", _) => return components_status(),
        ("component_install", Some(value)) => return wrap(component_install(value)),
        ("component_update", Some(value)) => return wrap(component_update(value)),
        ("components_check", _) => return wrap(components_check()),
        ("component_cancel", Some(value)) => return wrap(component_cancel(value)),
        ("component_remove", Some(value)) => return wrap(component_remove(value)),
        ("components_settings", Some(value)) => return wrap(components_settings(value)),
        ("batch_progress", _) => return batch_progress(),
        ("model_status", _) => return model_status(),
        ("batch_cancel", _) => return batch_cancel(),
        ("batch", Some(value)) => return call_batch(value),
        ("preview", Some(value)) => return call_preview(value),
        ("open_image", Some(value)) => return call_open_image(value),
        ("video_frame", Some(value)) => return call_video_frame(value),
        ("video_peek", Some(value)) => return call_video_peek(value),
        ("export_image", Some(value)) => return call_export_image(value),
        ("wait_change", Some(value)) => {
            let since = value.get("since").and_then(Value::as_u64).unwrap_or(0);
            let wait_ms = value
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(25_000)
                .min(30_000);
            let rev = wait_for_revision(since, std::time::Duration::from_millis(wait_ms));
            return json!({ "ok": true, "rev": rev, "changed": rev > since }).to_string();
        }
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
    bedabelizer_core::interrupt_model();
}

/// Cancel the running preview and return the token for a new one.
fn begin_preview() -> Arc<CancelToken> {
    let mut current = PREVIEW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    current.cancel();
    bedabelizer_core::interrupt_model();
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
    /// Last line to apply. `None` renders the untouched source.
    through: Option<usize>,
    /// Tint the pixels the shown line's selection covers.
    show_selection: bool,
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
        through: session.stack.selection(),
        show_selection: true,
    })
}

/// Per-request options on a preview call. `through` is a line index, `"end"` for the whole
/// stack, or `"source"` for the untouched image, and replaces the window's selection for
/// this render only. `max_edge` caps the long edge of the returned picture.
fn apply_preview_options(job: &mut PreviewJob, value: &Value) {
    match value.get("through") {
        Some(Value::String(word)) if word == "source" => job.through = None,
        Some(Value::String(word)) if word == "end" => {
            job.through = job.stack.lines().len().checked_sub(1);
        }
        Some(Value::Number(number)) => job.through = number.as_u64().map(|n| n as usize),
        _ => {}
    }
    if let Some(show) = value.get("show_selection").and_then(Value::as_bool) {
        job.show_selection = show;
    }
    if let Some(edge) = value.get("max_edge").and_then(Value::as_u64) {
        job.settings.proxy_long_edge = u32::try_from(edge.clamp(16, 8192)).unwrap_or(1600);
    }
}

fn call_preview(value: &Value) -> String {
    let quality = quality_of(value);
    let token = begin_preview();
    let job = make_job(&lock_session(), quality).map(|mut job| {
        apply_preview_options(&mut job, value);
        job
    });
    let result = match job {
        Some(job) => run_preview(&job, &token),
        None => Ok(Value::Null),
    };
    respond(
        &lock_session(),
        result.map(|preview| json!({ "preview": preview })),
    )
}

/// Save the open image through the whole stack (or `through`) to `path`, at full size.
/// The format comes from the file extension. Lines with alerts are skipped, as in the
/// preview, and Save lines in the stack do not run.
fn call_export_image(value: &Value) -> String {
    let path = match required_str(value, "path") {
        Ok(path) => PathBuf::from(path),
        Err(err) => return fail(err),
    };
    let job = make_job(&lock_session(), Quality::Full).map(|mut job| {
        job.through = job.stack.lines().len().checked_sub(1);
        apply_preview_options(&mut job, value);
        job.show_selection = false;
        job
    });
    let result = match job {
        Some(job) => export_image(&job, &path),
        None => Err(EngineError::new(
            ErrorCode::Usage,
            "open an image before saving one",
        )),
    };
    respond(&lock_session(), result)
}

fn export_image(job: &PreviewJob, path: &std::path::Path) -> Result<Value, EngineError> {
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    let format = OutputFormat::parse(extension).ok_or_else(|| {
        EngineError::new(
            ErrorCode::Usage,
            format!("\"{extension}\" is not a format this app can write; use .png, .jpg, .webp or another listed format"),
        )
    })?;
    let mut cache = job
        .cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let rendered = render(
        &mut cache,
        &job.stack,
        &job.registry,
        &Backends::available(),
        &job.settings,
        &job.path,
        job.through,
        Quality::Full,
        &CancelToken::new(),
    )?;
    drop(cache);
    let flatten_onto = job
        .stack
        .alpha_backdrop()
        .unwrap_or_else(|| Rgba::new(255, 255, 255, 255));
    let bytes = io::encode(
        &rendered.image,
        &FormatState {
            format,
            quality: 90,
            lossless: true,
            background: flatten_onto,
        },
    )?;
    io::atomic_write(path, &bytes)?;
    Ok(json!({
        "path": path.display().to_string(),
        "width": rendered.image.width(),
        "height": rendered.image.height(),
        "skipped": rendered
            .alerts
            .iter()
            .map(|alert| alert.line_id.clone())
            .collect::<Vec<_>>(),
    }))
}

/// The raw frame at proxy size, for the window to show while the user scrubs. It does not
/// run the stack and does not open the frame, so the document is untouched. A render
/// that is still going is for an older frame, so it is cancelled first.
fn call_video_peek(value: &Value) -> String {
    let source = match required_str(value, "path") {
        Ok(path) => PathBuf::from(path),
        Err(err) => return fail(err),
    };
    let requested = value.get("frame").and_then(Value::as_u64).unwrap_or(0);
    cancel_preview();
    let (ffmpeg, settings) = {
        let session = lock_session();
        (
            session.settings.ffmpeg_path.clone(),
            session.settings.clone(),
        )
    };
    let result = (|| {
        let info = bedabelizer_core::video::probe(&source, ffmpeg.as_deref())?;
        let index = u32::try_from(requested)
            .unwrap_or(u32::MAX)
            .min(info.frames.saturating_sub(1));
        let file = bedabelizer_core::video::cached_frame(&source, index, &info, ffmpeg.as_deref())?;
        let (image, _) = io::decode(&file, &settings)?;
        let shown = fit_long_edge(&image, settings.proxy_long_edge)?;
        let bytes = io::encode(
            &shown,
            &FormatState {
                format: OutputFormat::Png,
                quality: 80,
                lossless: true,
                background: Rgba::new(255, 255, 255, 255),
            },
        )?;
        let scale = f64::from(shown.width()) / f64::from(image.width().max(1));
        Ok::<_, EngineError>(json!({
            "preview": {
                "png": base64(&bytes),
                "width": shown.width(),
                "height": shown.height(),
                "line_width": image.width(),
                "line_height": image.height(),
                "source_width": image.width(),
                "source_height": image.height(),
                "proxy": scale < 1.0,
                "selection": false,
                "selection_shown": false,
                "scale": scale,
                "marks": [],
                "raw": true,
            },
            "video": {
                "path": source.display().to_string(),
                "frame": index,
                "frames": info.frames,
                "fps": info.fps,
                "width": info.width,
                "height": info.height,
            },
        }))
    })();
    match result {
        Ok(mut body) => {
            body["ok"] = json!(true);
            body.to_string()
        }
        Err(err) => fail(err),
    }
}

/// Read one frame of a video and open it as the picture, so the stack and Save
/// apply to that frame. The reply also names the video and where the frame sits.
fn call_video_frame(value: &Value) -> String {
    let source = match required_str(value, "path") {
        Ok(path) => PathBuf::from(path),
        Err(err) => return fail(err),
    };
    let requested = value.get("frame").and_then(Value::as_u64).unwrap_or(0);
    // A render of an earlier frame is stale now. Stop it before this call spends time
    // reading the frame, so it does not compete for the model or the processor.
    cancel_preview();
    let ffmpeg = {
        let session = lock_session();
        session.settings.ffmpeg_path.clone()
    };
    let info = match bedabelizer_core::video::probe(&source, ffmpeg.as_deref()) {
        Ok(info) => info,
        Err(err) => return fail(err),
    };
    let index = u32::try_from(requested)
        .unwrap_or(u32::MAX)
        .min(info.frames.saturating_sub(1));
    let frame_path =
        match bedabelizer_core::video::cached_frame(&source, index, &info, ffmpeg.as_deref()) {
            Ok(path) => path,
            Err(err) => return fail(err),
        };
    let mut request = value.clone();
    if let Some(map) = request.as_object_mut() {
        map.insert("path".to_owned(), json!(frame_path.display().to_string()));
    }
    let opened = call_open_image(&request);
    let mut response: Value =
        serde_json::from_str(&opened).unwrap_or_else(|_| json!({ "ok": false }));
    if response.get("ok").and_then(Value::as_bool) == Some(true) {
        response["video"] = json!({
            "path": source.display().to_string(),
            "frame": index,
            "frames": info.frames,
            "fps": info.fps,
            "width": info.width,
            "height": info.height,
        });
    }
    response.to_string()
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
    if result.is_ok() {
        bump_revision();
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
            body["rev"] = json!(revision());
            body.to_string()
        }
        Err(err) => fail(err),
    }
}

fn installs()
-> std::sync::MutexGuard<'static, std::collections::HashMap<&'static str, Arc<components::Install>>>
{
    INSTALLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn components_status() -> String {
    let running = installs().clone();
    let mut status = components::status_json(&|id| {
        running.get(id.as_str()).map(|install| {
            json!({
                "running": install.running.load(Ordering::SeqCst),
                "done": install.done.load(Ordering::SeqCst),
                "total": install.total.load(Ordering::SeqCst),
                "error": install
                    .error
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
            })
        })
    });
    let mut gpu = bedabelizer_core::gpu::status_json();
    gpu["operations"] = json!(
        builtin_registry()
            .list(Backends::available())
            .iter()
            .filter(|spec| spec.gpu)
            .map(|spec| json!({ "id": spec.id, "name": spec.name }))
            .collect::<Vec<_>>()
    );
    status["gpu"] = gpu;
    status["ok"] = json!(true);
    status.to_string()
}

fn wrap(result: Result<(), EngineError>) -> String {
    match result {
        Ok(()) => components_status(),
        Err(err) => fail(err),
    }
}

fn component_id(value: &Value) -> Result<components::Id, EngineError> {
    components::Id::parse(value.get("id").and_then(Value::as_str).unwrap_or(""))
}

/// Start a download on its own thread. The reply comes at once; `components` reports
/// progress. The license must be accepted in this call or an earlier one.
fn component_install(value: &Value) -> Result<(), EngineError> {
    let id = component_id(value)?;
    let accept = value
        .get("accept_license")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !accept && !components::choices().accepted.contains(id.as_str()) {
        return Err(EngineError::new(
            ErrorCode::Usage,
            "accept the license to download this component",
        ));
    }
    spawn_install(id, move |progress| {
        components::install(id, accept, progress)
    })
}

/// Install the newer version found by "Check for models", on its own thread. Only ever
/// started by the user's click on that component's Update button.
fn component_update(value: &Value) -> Result<(), EngineError> {
    let id = component_id(value)?;
    spawn_install(id, move |progress| components::update(id, progress))
}

/// Look up the latest pinned versions on its own thread. Downloads no model.
fn components_check() -> Result<(), EngineError> {
    std::thread::Builder::new()
        .name("bedabelizer-check-models".to_owned())
        .spawn(components::check_for_updates)
        .map(|_| ())
        .map_err(|err| EngineError::new(ErrorCode::Io, err.to_string()))
}

fn spawn_install(
    id: components::Id,
    job: impl FnOnce(&components::Install) -> Result<(), EngineError> + Send + 'static,
) -> Result<(), EngineError> {
    let mut running = installs();
    if running
        .get(id.as_str())
        .is_some_and(|install| install.running.load(Ordering::SeqCst))
    {
        return Ok(());
    }
    let install = Arc::new(components::Install::default());
    install.running.store(true, Ordering::SeqCst);
    running.insert(id.as_str(), Arc::clone(&install));
    drop(running);
    let worker = Arc::clone(&install);
    std::thread::Builder::new()
        .name(format!("bedabelizer-install-{}", id.as_str()))
        .spawn(move || {
            if let Err(err) = job(&worker) {
                *worker
                    .error
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(err.message);
            }
            worker.running.store(false, Ordering::SeqCst);
        })
        .map_err(|err| {
            install.running.store(false, Ordering::SeqCst);
            EngineError::new(ErrorCode::Io, err.to_string())
        })?;
    Ok(())
}

fn component_cancel(value: &Value) -> Result<(), EngineError> {
    let id = component_id(value)?;
    if let Some(install) = installs().get(id.as_str()) {
        install.cancel.cancel();
    }
    Ok(())
}

fn component_remove(value: &Value) -> Result<(), EngineError> {
    let id = component_id(value)?;
    let mut running = installs();
    if running
        .get(id.as_str())
        .is_some_and(|install| install.running.load(Ordering::SeqCst))
    {
        return Err(EngineError::new(
            ErrorCode::Usage,
            "this component is still downloading; cancel it first",
        ));
    }
    running.remove(id.as_str());
    drop(running);
    components::remove(id)
}

fn components_settings(value: &Value) -> Result<(), EngineError> {
    let mut choices = components::choices();
    if let Some(on) = value.get("coreml").and_then(Value::as_bool) {
        choices.coreml = on;
    }
    if let Some(on) = value.get("gpu").and_then(Value::as_bool) {
        choices.gpu = on;
        bedabelizer_core::gpu::set_enabled(on);
        // Cached previews were made the other way; they differ by a level here and there.
        lock_session()
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
    components::save_choices(&choices)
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

/// What the AI model is doing (`model` is null when it is idle). Reads no session lock,
/// so it answers while a load or a run is in progress.
fn model_status() -> String {
    json!({ "ok": true, "model": bedabelizer_core::model_status() }).to_string()
}

fn batch_cancel() -> String {
    BATCH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .cancel();
    json!({ "ok": true }).to_string()
}

/// A batch call names either a folder (`input`, and an `output` folder) or a list of images
/// (`files`). With a list and no `output`, each result is saved next to its original.
fn batch_request(session: &Session, value: &Value) -> Result<BatchRequest, EngineError> {
    let files: Vec<PathBuf> = value
        .get("files")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default();
    let output = value
        .get("output")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty());
    let input = value.get("input").and_then(Value::as_str);
    if files.is_empty() && input.is_none() {
        return Err(EngineError::new(
            ErrorCode::Usage,
            "input or files is required",
        ));
    }
    if files.is_empty() && output.is_none() {
        return Err(EngineError::new(
            ErrorCode::Usage,
            "output is required when running a folder",
        ));
    }
    Ok(BatchRequest {
        stack: session.stack.clone(),
        input: PathBuf::from(input.unwrap_or_default()),
        output: PathBuf::from(output.unwrap_or_default()),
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
        beside_sources: !files.is_empty() && output.is_none(),
        files,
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
    Ok(json!({
        "report": report.to_text(),
        "cancelled": report.cancelled,
        "result": report.to_value(),
    }))
}

/// Call a specific session. Tests use this so they do not share the UI document.
pub fn call_session(session: &mut Session, request: &str) -> String {
    let value: Value = match serde_json::from_str(request) {
        Ok(value) => value,
        Err(err) => return fail(EngineError::new(ErrorCode::Usage, err.to_string())),
    };
    let op = value.get("op").and_then(Value::as_str).unwrap_or("");
    let result = dispatch(session, op, &value);
    if result.is_ok() && !READ_ONLY_OPS.contains(&op) {
        bump_revision();
    }
    respond(session, result)
}

fn dispatch(session: &mut Session, op: &str, value: &Value) -> Result<Value, EngineError> {
    match op {
        "catalog" => Ok(json!({ "catalog": catalog(&session.registry) })),
        "state" | "new" => {
            if op == "new" {
                session.stack.replace_with(Stack::new());
            }
            Ok(json!({}))
        }
        "load" => {
            let text = match (value.get("path"), value.get("json")) {
                (_, Some(Value::String(text))) => text.clone(),
                (_, Some(other)) if !other.is_null() => other.to_string(),
                (Some(Value::String(path)), _) => std::fs::read_to_string(path)
                    .map_err(|err| EngineError::new(ErrorCode::Io, format!("{path}: {err}")))?,
                _ => {
                    return Err(EngineError::new(
                        ErrorCode::Usage,
                        "path or json is required",
                    ));
                }
            };
            let loaded = Stack::from_json(&text)?;
            session.stack.replace_with(loaded);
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
            // Parameters the caller names replace the defaults. Null keeps the default.
            if let Some(given) = value.get("params").and_then(Value::as_object) {
                reject_unknown_params(&spec, given.keys())?;
                for (key, item) in given.iter().filter(|(_, item)| !item.is_null()) {
                    params.insert(key, item.clone());
                }
            }
            validate_params(&spec.params, &params)?;
            let id = match value.get("after").and_then(Value::as_str) {
                None => session.stack.insert_below(func, params),
                Some("start") => session.stack.insert_at(0, func, params),
                Some("end") => {
                    let end = session.stack.lines().len();
                    session.stack.insert_at(end, func, params)
                }
                Some(after) => {
                    let position = line_position(session, after)?;
                    session.stack.insert_at(position + 1, func, params)
                }
            };
            Ok(json!({ "id": id }))
        }
        "remove" => {
            match value.get("id").and_then(Value::as_str) {
                Some(id) => {
                    line_position(session, id)?;
                    session.stack.remove_id(id);
                }
                None => session.stack.remove_selected(),
            }
            Ok(json!({}))
        }
        "enable" => {
            let id = required_str(value, "id")?;
            line_position(session, &id)?;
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
            let position = line_position(session, &id)?;
            let mut params = params_from(value.get("params").unwrap_or(&Value::Null));
            if let (Some(given), Some(spec)) = (
                value.get("params").and_then(Value::as_object),
                session.registry.spec(&session.stack.lines()[position].func),
            ) {
                reject_unknown_params(&spec, given.keys())?;
            }
            if value.get("merge").and_then(Value::as_bool).unwrap_or(false) {
                // Merge onto the current values. A null value drops the key, which puts the
                // parameter back to its default.
                let mut merged = session.stack.lines()[position].params.clone();
                for (key, item) in value
                    .get("params")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                {
                    if item.is_null() {
                        merged.remove(key);
                    } else {
                        merged.insert(key, item.clone());
                    }
                }
                params = merged;
            }
            if let Some(spec) = session.registry.spec(&session.stack.lines()[position].func) {
                validate_params(&spec.params, &params)?;
            }
            session.stack.set_params(&id, params);
            Ok(json!({}))
        }
        "bind" => {
            let id = required_str(value, "id")?;
            let slot = required_str(value, "slot")?;
            line_position(session, &id)?;
            let producer = match value.get("producer") {
                None | Some(Value::Null) => None,
                Some(Value::String(producer)) => {
                    line_position(session, producer)?;
                    Some(producer.clone())
                }
                Some(_) => {
                    return Err(EngineError::new(
                        ErrorCode::Usage,
                        "producer must be a line id or null",
                    ));
                }
            };
            session.stack.set_binding(&id, &slot, producer);
            Ok(json!({}))
        }
        "move" => {
            let from = match value.get("id").and_then(Value::as_str) {
                Some(id) => line_position(session, id)?,
                None => json_index(value.get("from").unwrap_or(&Value::Null))?,
            };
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
        "set_alpha_backdrop" => {
            let color = match value.get("color") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(Rgba::parse_hex(text)?),
                _ => {
                    return Err(EngineError::new(
                        ErrorCode::Usage,
                        "color must be a hex string or null",
                    ));
                }
            };
            session.stack.set_alpha_backdrop(color);
            Ok(json!({}))
        }
        "open_image" => {
            let path = PathBuf::from(required_str(value, "path")?);
            // An image that cannot be decoded must not replace the one already open.
            let previous = session.image.replace(path);
            match preview_now(session, quality_of(value), value) {
                Ok(preview) => Ok(json!({ "preview": preview })),
                Err(err) => {
                    session.image = previous;
                    Err(err)
                }
            }
        }
        "preview" => Ok(json!({ "preview": preview_now(session, quality_of(value), value)? })),
        "list_images" => {
            let folder = PathBuf::from(required_str(value, "path")?);
            let recursive = value
                .get("recursive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let images = bedabelizer_core::list_images(&folder, recursive)?;
            Ok(json!({
                "images": images
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>(),
            }))
        }
        "close_image" => {
            session.image = None;
            Ok(json!({}))
        }
        "info" => Ok(json!({
            "app": "BeDabelizer",
            "version": bedabelizer_core::version(),
            "pid": std::process::id(),
            "backends": {
                "native": true,
                "magick": false,
                "ffmpeg": false,
                "opencv": Backends::available().opencv,
            },
            "max_pixels": session.settings.max_pixels,
            "control": control_status(),
        })),
        "inspect_image" => inspect_image(session, &required_str(value, "path")?),
        "control_start" => {
            let mut guard = CONTROL
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.is_none() {
                let handler: bedabelizer_core::control::Handler = Arc::new(call_guarded);
                *guard = Some(ControlServer::start(&control_dir(), handler)?);
            }
            drop(guard);
            Ok(json!({ "control": control_status() }))
        }
        "control_stop" => {
            let server = CONTROL
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(server) = server {
                server.stop();
            }
            Ok(json!({ "control": control_status() }))
        }
        "control_status" => Ok(json!({ "control": control_status() })),
        "batch" => run_batch_op(batch_request(session, value)?),
        "batch_progress" | "batch_cancel" | "model_status" => Ok(json!({})),
        #[cfg(test)]
        "panic_for_test" => panic!("forced panic"),
        _ => Err(EngineError::new(
            ErrorCode::Usage,
            format!("unknown call \"{op}\""),
        )),
    }
}

/// A parameter name that the operation does not have is a mistake, and ignoring it would
/// leave the caller thinking a setting took effect. Stack files keep unknown keys, but
/// an edit made through the engine is refused.
fn reject_unknown_params<'a>(
    spec: &bedabelizer_core::registry::OpSpec,
    given: impl Iterator<Item = &'a String>,
) -> Result<(), EngineError> {
    for key in given {
        if spec.param_named(key).is_none() {
            let valid: Vec<&str> = spec.params.iter().map(|param| param.key).collect();
            return Err(EngineError::param(
                key,
                format!(
                    "{} has no parameter \"{key}\". Its parameters are: {}",
                    spec.id,
                    if valid.is_empty() {
                        "none".to_owned()
                    } else {
                        valid.join(", ")
                    }
                ),
            ));
        }
    }
    Ok(())
}

/// Index of the line with this id, or an error the caller can show.
fn line_position(session: &Session, id: &str) -> Result<usize, EngineError> {
    session.stack.position_of(id).ok_or_else(|| {
        EngineError::new(
            ErrorCode::Usage,
            format!("there is no line with id \"{id}\""),
        )
    })
}

fn inspect_image(session: &Session, path: &str) -> Result<Value, EngineError> {
    let path = PathBuf::from(path);
    let bytes = std::fs::metadata(&path)
        .map_err(|err| EngineError::new(ErrorCode::Io, format!("{}: {err}", path.display())))?
        .len();
    let (image, format) = io::decode(&path, &session.settings)?;
    Ok(json!({
        "path": path.display().to_string(),
        "width": image.width(),
        "height": image.height(),
        "format": format,
        "bytes": bytes,
        "sixteen_bit": image.is_rgba16(),
        "has_exif": image.metadata.exif.is_some(),
        "has_icc": image.metadata.icc.is_some(),
    }))
}

fn preview_now(session: &Session, quality: Quality, value: &Value) -> Result<Value, EngineError> {
    match make_job(session, quality) {
        Some(mut job) => {
            apply_preview_options(&mut job, value);
            run_preview(&job, &CancelToken::new())
        }
        None => Ok(Value::Null),
    }
}

const RESTORE_PROXY_NOTE: &str =
    "Preview shows a plain resize; the AI result appears when edits settle";

/// Whether an enabled Restore / upscale line is at or above the line shown.
fn uses_restoration(stack: &bedabelizer_core::Stack, through: Option<usize>) -> bool {
    let end = through.map_or(stack.lines().len(), |stop| stop + 1);
    stack
        .lines()
        .iter()
        .take(end)
        .any(|line| line.enabled && line.func == "restore_upscale")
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
        &Backends::available(),
        &job.settings,
        &job.path,
        job.through,
        job.quality,
        cancel,
    )?;
    let stats = cache.stats();
    drop(cache);
    cancel.check()?;
    let tinted = match (&rendered.mask, job.show_selection) {
        (Some(mask), true) => Some(tint_selection(&rendered.image, mask)),
        _ => None,
    };
    let shown = fit_long_edge(
        tinted.as_ref().unwrap_or(&rendered.image),
        job.settings.proxy_long_edge,
    )?;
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
        // Size of the picture at the line shown, in that line's own pixels. Coordinates a line
        // works with (a point, a box) are in this space; `width` is the shown size.
        "line_width": (f64::from(rendered.image.width()) / rendered.scale).round(),
        "line_height": (f64::from(rendered.image.height()) / rendered.scale).round(),
        "source_width": rendered.source_width,
        "source_height": rendered.source_height,
        "proxy": rendered.scale < 1.0,
        // A proxy shows a plain resize for Restore / upscale; the AI result comes with the
        // settled full render.
        "restore_note": (rendered.scale < 1.0 && uses_restoration(&job.stack, job.through))
            .then_some(RESTORE_PROXY_NOTE),
        // The shown line has a selection. `selection_shown` says it was tinted on the picture.
        "selection": rendered.mask.is_some(),
        "selection_shown": tinted.is_some(),
        "scale": rendered.scale,
        // What a find line found: points, lines and boxes in the line's own pixels.
        "marks": bedabelizer_core::describe::marks_json(&rendered.marks, rendered.scale),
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
        .alerts(&session.registry, &Backends::available());
    // Which line feeds each input, so the window can say "fill from Color preset" instead of
    // a value quietly coming from somewhere else.
    if let Some(lines) = value["lines"].as_array_mut() {
        for (index, line) in lines.iter_mut().enumerate() {
            let fed: serde_json::Map<String, Value> = session
                .stack
                .resolved_inputs(&session.registry, index)
                .into_iter()
                .filter_map(|(slot, producer)| {
                    let id = session.stack.lines().get(producer?)?.id.clone();
                    Some((slot, json!(id)))
                })
                .collect();
            if !fed.is_empty() {
                line["fed_by"] = Value::Object(fed);
            }
        }
    }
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
        .list(Backends::available())
        .iter()
        .map(bedabelizer_core::describe::spec_json)
        .collect()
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
        let _serial = GLOBAL_TESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let _serial = GLOBAL_TESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _held = SESSION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let progress: Value = serde_json::from_str(&call(r#"{"op":"batch_progress"}"#)).unwrap();
        assert_eq!(progress["ok"], true);
        // Another test may be running a batch right now, so only the shape is stable.
        assert!(progress["batch"]["running"].is_boolean());
        let cancel: Value = serde_json::from_str(&call(r#"{"op":"batch_cancel"}"#)).unwrap();
        assert_eq!(cancel["ok"], true);
    }

    /// Tests that edit through the process-wide `call` share one preview token, so they
    /// run one at a time.
    static GLOBAL_TESTS: Mutex<()> = Mutex::new(());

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
        let _serial = GLOBAL_TESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    #[test]
    fn agents_can_edit_the_stack_by_line_id() {
        let mut session = Session::new();
        let a = call_json(
            &mut session,
            json!({"op": "insert", "fn": "flip_h", "after": "end"}),
        );
        let a = a["id"].as_str().unwrap().to_owned();
        let c = call_json(
            &mut session,
            json!({"op": "insert", "fn": "flip_v", "after": "end"}),
        );
        let c = c["id"].as_str().unwrap().to_owned();
        let b = call_json(
            &mut session,
            json!({"op": "insert", "fn": "resize_pct", "after": a, "params": {"percent": 25}}),
        );
        let b = b["id"].as_str().unwrap().to_owned();
        let ids = |session: &mut Session| -> Vec<String> {
            call_json(session, json!({"op": "state"}))["state"]["lines"]
                .as_array()
                .unwrap()
                .iter()
                .map(|line| line["id"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(ids(&mut session), vec![a.clone(), b.clone(), c.clone()]);

        let first = call_json(
            &mut session,
            json!({"op": "insert", "fn": "flip_h", "after": "start"}),
        );
        assert_eq!(ids(&mut session)[0], first["id"].as_str().unwrap());

        // Merging keeps the other values. Null puts a value back to its default.
        call_json(
            &mut session,
            json!({"op": "params", "id": b, "merge": true, "params": {"filter": "nearest"}}),
        );
        let state = call_json(&mut session, json!({"op": "state"}));
        let line = state["state"]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == b.as_str())
            .unwrap()
            .clone();
        assert_eq!(line["params"]["percent"], 25);
        assert_eq!(line["params"]["filter"], "nearest");

        // Bad input is refused with a reason instead of being ignored.
        let bad = call_json(
            &mut session,
            json!({"op": "params", "id": b, "merge": true, "params": {"percent": 0}}),
        );
        assert_eq!(bad["ok"], false, "{bad}");
        let missing = call_json(&mut session, json!({"op": "remove", "id": "nope"}));
        assert_eq!(missing["ok"], false);

        call_json(&mut session, json!({"op": "remove", "id": b}));
        assert_eq!(ids(&mut session).len(), 3);
        call_json(&mut session, json!({"op": "move", "id": c, "to": 0}));
        assert_eq!(ids(&mut session)[0], c);
    }

    #[test]
    fn a_stack_can_be_loaded_from_inline_json_and_inspected() {
        let mut session = Session::new();
        let loaded = call_json(
            &mut session,
            json!({"op": "load", "json": {"version": 1, "lines": [{"id": "x1", "fn": "flip_h"}]}}),
        );
        assert_eq!(loaded["ok"], true, "{loaded}");
        assert_eq!(loaded["state"]["lines"][0]["id"], "x1");

        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-inspect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_png(&dir.join("i.png"), 6, 4);
        let info = call_json(
            &mut session,
            json!({"op": "inspect_image", "path": dir.join("i.png")}),
        );
        assert_eq!(
            (info["width"].as_u64(), info["height"].as_u64()),
            (Some(6), Some(4))
        );
        assert_eq!(info["format"], "png");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_revision_moves_on_edits_and_wait_change_wakes_up() {
        // The revision is process-wide and other tests edit sessions at the same time, so
        // these checks only rely on it never going backwards.
        for read in [
            "state",
            "catalog",
            "preview",
            "info",
            "inspect_image",
            "batch_progress",
        ] {
            assert!(
                READ_ONLY_OPS.contains(&read),
                "{read} must not bump the revision"
            );
        }
        for edit in [
            "insert",
            "remove",
            "params",
            "enable",
            "move",
            "undo",
            "redo",
            "load",
            "new",
            "bind",
            "open_image",
        ] {
            assert!(
                !READ_ONLY_OPS.contains(&edit),
                "{edit} must bump the revision"
            );
        }
        let mut session = Session::new();
        let before = call_json(&mut session, json!({"op": "state"}))["rev"]
            .as_u64()
            .unwrap();
        let after = call_json(&mut session, json!({"op": "insert", "fn": "flip_h"}))["rev"]
            .as_u64()
            .unwrap();
        assert!(after > before);

        let behind: Value = serde_json::from_str(&call(
            &json!({"op": "wait_change", "since": 0, "timeout_ms": 50}).to_string(),
        ))
        .unwrap();
        assert_eq!(
            behind["changed"], true,
            "a waiter that is behind returns at once"
        );

        let now = revision();
        let waiter = std::thread::spawn(move || {
            serde_json::from_str::<Value>(&call(
                &json!({"op": "wait_change", "since": now, "timeout_ms": 5000}).to_string(),
            ))
            .unwrap()
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        bump_revision();
        let woke = waiter.join().unwrap();
        assert_eq!(woke["changed"], true);
    }

    #[test]
    #[cfg(unix)]
    fn an_outside_client_can_drive_the_app_through_the_control_socket() {
        let _serial = GLOBAL_TESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("bdc-bridge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::set_var("BEDABELIZER_CONTROL_DIR", &dir) };
        let mut session = Session::new();
        let started = call_json(&mut session, json!({"op": "control_start"}));
        assert_eq!(started["control"]["running"], true, "{started}");
        let socket = started["control"]["socket"].as_str().unwrap().to_owned();

        let ask = |request: Value| -> Value {
            serde_json::from_str(
                &bedabelizer_core::control::request(
                    std::path::Path::new(&socket),
                    &request.to_string(),
                    None,
                )
                .unwrap(),
            )
            .unwrap()
        };
        let info = ask(json!({"op": "info"}));
        assert_eq!(info["app"], "BeDabelizer");
        assert_eq!(info["control"]["running"], true);
        // The client edits the same document the window shows.
        let added = ask(json!({"op": "insert", "fn": "flip_v"}));
        assert_eq!(added["ok"], true);
        let shown = call(&json!({"op": "state"}).to_string());
        assert!(shown.contains("flip_v"), "{shown}");

        let stopped = call_json(&mut session, json!({"op": "control_stop"}));
        assert_eq!(stopped["control"]["running"], false);
        assert!(!std::path::Path::new(&socket).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_misspelled_parameter_is_refused_instead_of_silently_ignored() {
        let mut session = Session::new();
        let bad = call_json(
            &mut session,
            json!({"op": "insert", "fn": "sel_opacity", "params": {"amount": 50}}),
        );
        assert_eq!(bad["ok"], false, "{bad}");
        assert_eq!(bad["code"], "E_PARAM_INVALID");
        assert!(
            bad["message"].as_str().unwrap().contains("opacity"),
            "the reply names the valid keys: {bad}"
        );
        let id = call_json(&mut session, json!({"op": "insert", "fn": "blur_gauss"}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let bad = call_json(
            &mut session,
            json!({"op": "params", "id": id, "merge": true, "params": {"sigma": 3}}),
        );
        assert_eq!(bad["ok"], false);
        let good = call_json(
            &mut session,
            json!({"op": "params", "id": id, "merge": true, "params": {"radius": 3}}),
        );
        assert_eq!(good["ok"], true, "{good}");
    }

    #[test]
    fn closing_the_image_leaves_the_stack_and_empties_the_preview() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-close-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_png(&dir.join("a.png"), 4, 4);
        let mut session = Session::new();
        call_json(&mut session, json!({"op": "insert", "fn": "flip_h"}));
        let opened = call_json(
            &mut session,
            json!({"op": "open_image", "path": dir.join("a.png")}),
        );
        assert!(opened["preview"]["png"].is_string());
        let closed = call_json(&mut session, json!({"op": "close_image"}));
        assert_eq!(closed["state"]["image"], Value::Null);
        assert_eq!(
            closed["state"]["lines"].as_array().unwrap().len(),
            1,
            "the stack stays"
        );
        assert_eq!(
            call_json(&mut session, json!({"op": "preview"}))["preview"],
            Value::Null
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_can_be_listed_for_stepping_through() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_png(&dir.join("b2.png"), 2, 2);
        write_png(&dir.join("b10.png"), 2, 2);
        write_png(&dir.join("a1.png"), 2, 2);
        let mut session = Session::new();
        let reply = call_json(&mut session, json!({"op": "list_images", "path": dir}));
        let names: Vec<String> = reply["images"]
            .as_array()
            .unwrap()
            .iter()
            .map(|path| {
                path.as_str()
                    .unwrap()
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(names, ["a1.png", "b2.png", "b10.png"]);
        assert_eq!(
            call_json(
                &mut session,
                json!({"op": "list_images", "path": dir.join("a1.png")})
            )["ok"],
            false
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_batch_call_with_a_list_and_no_output_saves_beside_the_originals() {
        let _serial = GLOBAL_TESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-beside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_png(&dir.join("one.png"), 4, 4);
        write_png(&dir.join("two.png"), 4, 4);
        let mut session = Session::new();
        call_json(
            &mut session,
            json!({"op": "insert", "fn": "set_name", "params": {"suffix": "-small"}}),
        );
        call_json(&mut session, json!({"op": "insert", "fn": "save"}));
        let reply = call_json(
            &mut session,
            json!({"op": "batch", "files": [dir.join("one.png"), dir.join("two.png")]}),
        );
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["result"]["written"], 2);
        assert!(dir.join("one-small.png").is_file() && dir.join("two-small.png").is_file());

        let no_output = call_json(&mut session, json!({"op": "batch", "input": dir}));
        assert_eq!(
            no_output["ok"], false,
            "a folder run still needs an output folder"
        );
        let nothing = call_json(&mut session, json!({"op": "batch"}));
        assert_eq!(nothing["ok"], false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_settings_panel_lists_components_and_refuses_an_unaccepted_download() {
        let status: Value = serde_json::from_str(&call(r#"{"op":"components"}"#)).unwrap();
        assert_eq!(status["ok"], true, "{status}");
        let ids: Vec<&str> = status["components"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            [
                "onnxruntime",
                "birefnet_lite",
                "birefnet",
                "ben3",
                "realesrgan_x4",
                "swinir_real_x4",
                "swin2sr_real_x4",
                "ffmpeg"
            ]
        );
        for entry in status["components"].as_array().unwrap() {
            let text = entry["license_text"].as_str().unwrap();
            if entry["id"] == "ffmpeg" {
                assert!(text.contains("GNU LESSER GENERAL PUBLIC LICENSE"));
            } else if entry["id"] == "ben3" {
                // BEN3 ships no MIT text; its entry carries Meta's DINOv3 licence too.
                assert!(text.contains("DINOv3 License"));
            } else if entry["id"] == "realesrgan_x4" {
                assert_eq!(entry["license"], "BSD-3-Clause");
                assert!(text.contains("Redistribution and use in source and binary forms"));
            } else if entry["id"] == "swinir_real_x4" || entry["id"] == "swin2sr_real_x4" {
                assert_eq!(entry["license"], "Apache-2.0");
                assert!(text.contains("Apache License"));
            } else {
                assert_eq!(entry["license"], "MIT");
                assert!(text.contains("Permission is hereby granted"));
            }
        }
        let planned: Vec<&str> = status["planned"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["id"].as_str().unwrap())
            .collect();
        assert_eq!(planned, ["imagemagick", "opencv"]);
        let gpu_ops: Vec<&str> = status["gpu"]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|op| op["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            gpu_ops,
            [
                "blur_gauss",
                "blur_gauss_pct",
                "blur_box",
                "sharpen_simple",
                "sharpen_unsharp",
                "drop_shadow",
                "glow"
            ]
        );
        assert!(status["gpu"]["available"].is_boolean());

        let unknown: Value =
            serde_json::from_str(&call(r#"{"op":"component_install","id":"nope"}"#)).unwrap();
        assert_eq!(unknown["ok"], false);
        if status["components"][2]["accepted"] == false {
            let refused: Value =
                serde_json::from_str(&call(r#"{"op":"component_install","id":"birefnet"}"#))
                    .unwrap();
            assert_eq!(refused["ok"], false, "no download without the license");
        }
    }

    #[test]
    fn export_saves_the_open_image_through_the_stack_in_the_chosen_format() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _serial = GLOBAL_TESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        write_png(&dir.join("in.png"), 6, 4);
        // `export_image` goes through the process-wide session, like the window.
        call(r#"{"op":"new"}"#);
        // Two inverts cancel. The window shows only the first, but saving runs them both.
        call(&json!({"op": "insert", "fn": "invert_color"}).to_string());
        call(&json!({"op": "insert", "fn": "invert_color"}).to_string());
        call(&json!({"op": "select", "index": 0}).to_string());
        call(&json!({"op": "open_image", "path": dir.join("in.png")}).to_string());
        for name in ["out.png", "out.jpg", "out.webp"] {
            let target = dir.join(name);
            let reply: Value = serde_json::from_str(&call(
                &json!({"op": "export_image", "path": target}).to_string(),
            ))
            .unwrap();
            assert_eq!(reply["ok"], true, "{reply}");
            assert_eq!(
                (reply["width"].as_u64(), reply["height"].as_u64()),
                (Some(6), Some(4))
            );
            let (image, _) = io::decode(&target, &Settings::default()).unwrap();
            let pixel = image.pixel(2, 2);
            // The source is (30, 60, 90), and the whole stack gives it back.
            assert!(
                pixel[0].abs_diff(30) <= 3 && pixel[2].abs_diff(90) <= 3,
                "{name}: {pixel:?}"
            );
        }
        let shown: Value = serde_json::from_str(&call(
            &json!({"op": "export_image", "path": dir.join("first.png"), "through": 0}).to_string(),
        ))
        .unwrap();
        assert_eq!(shown["ok"], true);
        let (first, _) = io::decode(&dir.join("first.png"), &Settings::default()).unwrap();
        assert!(
            first.pixel(0, 0)[0].abs_diff(225) <= 3,
            "through the first line only"
        );
        let bad: Value = serde_json::from_str(&call(
            &json!({"op": "export_image", "path": dir.join("out.xyz")}).to_string(),
        ))
        .unwrap();
        assert_eq!(bad["ok"], false);
        call(r#"{"op":"close_image"}"#);
        let closed: Value = serde_json::from_str(&call(
            &json!({"op": "export_image", "path": dir.join("again.png")}).to_string(),
        ))
        .unwrap();
        assert_eq!(closed["ok"], false, "nothing is open");
        call(r#"{"op":"new"}"#);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_find_line_sends_what_it_found_with_the_preview() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-marks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_png(&dir.join("m.png"), 8, 6);
        let mut session = Session::new();
        call_json(
            &mut session,
            json!({"op": "insert", "fn": "find_regions", "params": {"find": "visible", "min_area": 1}}),
        );
        let shown = call_json(
            &mut session,
            json!({"op": "open_image", "path": dir.join("m.png")}),
        );
        assert_eq!(
            shown["preview"]["marks"]["boxes"],
            json!([[0.0, 0.0, 8.0, 6.0]])
        );
        assert_eq!(shown["preview"]["marks"]["points"], json!([]));
        let info = call_json(&mut session, json!({"op": "info"}));
        assert_eq!(info["backends"]["opencv"], cfg!(feature = "opencv"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_selection_is_tinted_red_on_the_preview_and_can_be_turned_off() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-bridge-tint-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_png(&dir.join("t.png"), 8, 8);
        let mut session = Session::new();
        call_json(
            &mut session,
            json!({"op": "insert", "fn": "rect", "params": {"rect": [0, 0, 4, 8]}}),
        );
        call_json(&mut session, json!({"op": "insert", "fn": "select_rect"}));
        let shown = call_json(
            &mut session,
            json!({"op": "open_image", "path": dir.join("t.png")}),
        );
        assert_eq!(shown["preview"]["selection"], true);
        assert_eq!(shown["preview"]["selection_shown"], true);
        let plain = call_json(
            &mut session,
            json!({"op": "preview", "show_selection": false}),
        );
        assert_eq!(plain["preview"]["selection"], true);
        assert_eq!(plain["preview"]["selection_shown"], false);
        assert_ne!(
            shown["preview"]["png"], plain["preview"]["png"],
            "the tint changes the picture"
        );
        call_json(&mut session, json!({"op": "select", "index": 0}));
        let rect = call_json(&mut session, json!({"op": "preview"}));
        assert_eq!(rect["preview"]["selection"], false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_state_says_which_line_feeds_each_input() {
        let mut session = Session::new();
        let preset = call_json(
            &mut session,
            json!({"op": "insert", "fn": "color_preset", "params": {"color": "red"}}),
        );
        let preset = preset["id"].as_str().unwrap().to_owned();
        let state = call_json(
            &mut session,
            json!({"op": "insert", "fn": "extend_px", "params": {"left": 2}}),
        );
        let lines = state["state"]["lines"].as_array().unwrap();
        assert_eq!(lines[1]["fed_by"]["color"], preset.as_str());
        assert!(lines[0].get("fed_by").is_none());
        // Loading and saving a stack must not keep the derived field.
        let saved = session.stack.to_json().unwrap();
        assert!(!saved.contains("fed_by"), "{saved}");
    }
}

#[cfg(test)]
#[path = "restoration_tests.rs"]
mod restoration_tests;
