//! One open stack, the image being previewed, and the calls the UI makes.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use bedabelizer_core::batch::{BatchRequest, run_batch};
use bedabelizer_core::error::{EngineError, ErrorCode};
use bedabelizer_core::io::{self, decode};
use bedabelizer_core::ops::{builtin_registry, fit_long_edge};
use bedabelizer_core::output::{FormatState, OutputFormat};
use bedabelizer_core::params::{ParamType, Params, validate_params};
use bedabelizer_core::pipeline::{SourceInfo, execute};
use bedabelizer_core::registry::{Backend, Backends, Category, OpSpec, Registry};
use bedabelizer_core::settings::Settings;
use bedabelizer_core::stack::Stack;
use bedabelizer_core::value::Rgba;
use serde_json::{Value, json};

static SESSION: LazyLock<Mutex<Session>> = LazyLock::new(|| Mutex::new(Session::new()));

/// The document the window is editing.
pub struct Session {
    stack: Stack,
    image: Option<PathBuf>,
    settings: Settings,
    registry: Registry,
}

impl Session {
    #[must_use]
    pub fn new() -> Self {
        Self {
            stack: Stack::new(),
            image: None,
            settings: Settings::default(),
            registry: builtin_registry(),
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

/// Call the process-wide session. The UI has one document.
pub fn call(request: &str) -> String {
    let mut session = SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    call_session(&mut session, request)
}

/// Call a specific session. Tests use this so they do not share the UI document.
pub fn call_session(session: &mut Session, request: &str) -> String {
    let value: Value = match serde_json::from_str(request) {
        Ok(value) => value,
        Err(err) => return fail(EngineError::new(ErrorCode::Usage, err.to_string())),
    };
    let op = value.get("op").and_then(Value::as_str).unwrap_or("");
    let result = dispatch(session, op, &value);
    match result {
        Ok(mut body) => {
            body["ok"] = json!(true);
            body["state"] = state(session);
            body.to_string()
        }
        Err(err) => fail(err),
    }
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
            decode(&path, &session.settings)?;
            session.image = Some(path);
            Ok(json!({ "preview": preview(session)? }))
        }
        "preview" => Ok(json!({ "preview": preview(session)? })),
        "batch" => {
            let input = PathBuf::from(required_str(value, "input")?);
            let output = PathBuf::from(required_str(value, "output")?);
            let report = run_batch(&BatchRequest {
                stack: session.stack.clone(),
                input,
                output,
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
            })?;
            Ok(json!({ "report": report.to_text() }))
        }
        _ => Err(EngineError::new(
            ErrorCode::Usage,
            format!("unknown call \"{op}\""),
        )),
    }
}

fn preview(session: &Session) -> Result<Value, EngineError> {
    let Some(path) = &session.image else {
        return Ok(Value::Null);
    };
    let (image, format_name) = decode(path, &session.settings)?;
    let source_width = image.width();
    let source_height = image.height();
    let rendered = if let Some(stop) = session.stack.selection() {
        execute(
            &session.stack,
            &session.registry,
            &Backends::native_only(),
            image,
            &source_info(path, &format_name),
            &session.settings,
            Vec::new(),
            false,
            Some(stop),
        )?
        .image
    } else {
        image
    };
    let shown = fit_long_edge(&rendered, session.settings.proxy_long_edge)?;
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
        "source_width": source_width,
        "source_height": source_height,
    }))
}

fn source_info(path: &Path, format_name: &str) -> SourceInfo {
    SourceInfo {
        path: path.to_path_buf(),
        file_name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".to_owned()),
        stem: path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".to_owned()),
        format_name: format_name.to_owned(),
        relative_dir: PathBuf::new(),
        index: 0,
    }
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
}
