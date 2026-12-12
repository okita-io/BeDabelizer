//! JSON descriptions of operations and alerts, shared by the app bridge, the command
//! line and the MCP server so every client sees the same catalog.

use serde_json::{Value, json};

use crate::error::Alert;
use crate::params::ParamType;
use crate::registry::{Backend, Category, OpSpec};

pub fn spec_json(spec: &OpSpec) -> Value {
    json!({
        "id": spec.id,
        "name": spec.name,
        "family": spec.family,
        "category": category_name(spec.category),
        "backend": backend_name(spec.backend),
        "changes_geometry": spec.changes_geometry,
        "gpu": spec.gpu,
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
                "pixels": param.pixels,
                "pixel_area": param.pixel_area,
            })
        }).collect::<Vec<_>>(),
    })
}

pub fn param_kind(ty: &ParamType) -> &'static str {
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

pub fn category_name(category: Category) -> &'static str {
    match category {
        Category::Geometry => "Geometry",
        Category::Values => "Values",
        Category::Selection => "Selection",
        Category::ColorTone => "Color and tone",
        Category::Filters => "Filters",
        Category::Features => "Features",
        Category::Compositing => "Compositing",
        Category::Metadata => "Metadata",
        Category::Flow => "Flow",
        Category::Output => "Output",
    }
}

pub fn backend_name(backend: Backend) -> &'static str {
    match backend {
        Backend::Native => "native",
        Backend::Magick => "magick",
        Backend::Ffmpeg => "ffmpeg",
        Backend::OpenCv => "opencv",
        Backend::Onnx => "onnx",
        Backend::OnnxRestore => "onnx_restore",
    }
}

/// One alert as JSON.
#[must_use]
pub fn alert_json(alert: &Alert) -> Value {
    json!({
        "line_id": alert.line_id,
        "code": alert.code.as_str(),
        "message": alert.message,
    })
}

/// Most marks of each kind sent with one preview, so a busy result stays a small reply.
pub const MARKS_LIMIT: usize = 2000;

/// Point, line and box lists as JSON, divided by `scale` so a proxy render reports them
/// in the line's own pixels, like every other coordinate.
#[must_use]
pub fn marks_json(values: &[crate::value::Value], scale: f64) -> Value {
    use crate::value::Value as V;
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let at = |v: f64| (v / scale * 100.0).round() / 100.0;
    let (mut points, mut lines, mut boxes) = (Vec::new(), Vec::new(), Vec::new());
    for value in values {
        match value {
            V::PointList(list) => points.extend(list.iter().map(|p| json!([at(p.x), at(p.y)]))),
            V::LineList(list) => lines.extend(
                list.iter()
                    .map(|l| json!([at(l.x1), at(l.y1), at(l.x2), at(l.y2)])),
            ),
            V::RectList(list) => boxes.extend(
                list.iter()
                    .map(|r| json!([at(r.x), at(r.y), at(r.width), at(r.height)])),
            ),
            _ => {}
        }
    }
    points.truncate(MARKS_LIMIT);
    lines.truncate(MARKS_LIMIT);
    boxes.truncate(MARKS_LIMIT);
    json!({ "points": points, "lines": lines, "boxes": boxes })
}
