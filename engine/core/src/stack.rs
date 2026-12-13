//! The stack document: edits, undo, bindings, alerts, and `.bdstack` files.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Alert, EngineError, ErrorCode, Result};
use crate::params::{Params, validate_params};
use crate::registry::{Backends, Registry};
use crate::value::{Value as SlotValue, ValueKind};

fn default_enabled() -> bool {
    true
}

/// One operation line. `extra` holds unknown JSON fields so they survive a round trip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub id: String,
    #[serde(rename = "fn")]
    pub func: String,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    pub params: Params,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, String>,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug)]
struct Snapshot {
    lines: Vec<Line>,
    selection: Option<usize>,
    /// The stack-level settings, such as the alpha backdrop, so undo brings them back too.
    extra: BTreeMap<String, Value>,
}

#[derive(Clone, Serialize, Deserialize)]
struct StackFile {
    version: u32,
    lines: Vec<Line>,
    #[serde(default, flatten)]
    extra: BTreeMap<String, Value>,
}

/// Ordered lines plus selection and undo history.
#[derive(Clone, Debug)]
pub struct Stack {
    lines: Vec<Line>,
    selection: Option<usize>,
    next_id: u64,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    version: u32,
    extra: BTreeMap<String, Value>,
}

impl Default for Stack {
    fn default() -> Self {
        Self::new()
    }
}

impl Stack {
    #[must_use]
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            selection: None,
            next_id: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            version: 1,
            extra: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    #[must_use]
    pub fn selection(&self) -> Option<usize> {
        self.selection
    }

    #[must_use]
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    #[must_use]
    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// Move the selection. This is not an edit and is not undoable.
    pub fn select(&mut self, index: Option<usize>) {
        self.selection = index.filter(|index| *index < self.lines.len());
    }

    pub fn insert_below(&mut self, func: impl Into<String>, params: Params) -> String {
        let id = self.alloc_id();
        let line = Line {
            id: id.clone(),
            func: func.into(),
            params,
            inputs: BTreeMap::new(),
            enabled: true,
            note: None,
            extra: BTreeMap::new(),
        };
        self.edit(|stack| {
            let index = stack
                .selection
                .map_or(stack.lines.len(), |selected| selected + 1);
            let index = index.min(stack.lines.len());
            stack.lines.insert(index, line);
            stack.selection = Some(index);
        });
        id
    }

    /// Insert a new line at `index` (clamped to the end) and select it.
    pub fn insert_at(&mut self, index: usize, func: impl Into<String>, params: Params) -> String {
        let id = self.alloc_id();
        let line = Line {
            id: id.clone(),
            func: func.into(),
            params,
            inputs: BTreeMap::new(),
            enabled: true,
            note: None,
            extra: BTreeMap::new(),
        };
        self.edit(|stack| {
            let index = index.min(stack.lines.len());
            stack.lines.insert(index, line);
            stack.selection = Some(index);
        });
        id
    }

    /// Replace every line with those of `other`, as one undoable edit. Loading a stack and
    /// starting a new one both use this, so neither throws the history away.
    pub fn replace_with(&mut self, other: Stack) {
        let Stack {
            lines,
            selection,
            extra,
            version,
            next_id,
            ..
        } = other;
        self.next_id = self.next_id.max(next_id);
        self.edit(|stack| {
            stack.lines = lines;
            stack.selection = selection;
            stack.extra = extra;
            stack.version = version;
        });
    }

    /// Which line feeds each input of the line at `index`, as (slot, producer position).
    /// `None` means the input is empty and the line uses its own setting.
    #[must_use]
    pub fn resolved_inputs(
        &self,
        registry: &Registry,
        index: usize,
    ) -> Vec<(String, Option<usize>)> {
        let Some(spec) = self
            .lines
            .get(index)
            .and_then(|line| registry.spec(&line.func))
        else {
            return Vec::new();
        };
        spec.inputs
            .iter()
            .map(|slot| {
                let producer =
                    find_producer(self, registry, index, slot.name, slot.ty, slot.required)
                        .ok()
                        .flatten();
                (slot.name.to_owned(), producer)
            })
            .collect()
    }

    /// Position of the line with this id.
    #[must_use]
    pub fn position_of(&self, id: &str) -> Option<usize> {
        self.lines.iter().position(|line| line.id == id)
    }

    pub fn remove_selected(&mut self) {
        let Some(index) = self.selection else {
            return;
        };
        if index >= self.lines.len() {
            return;
        }
        self.edit(|stack| {
            stack.lines.remove(index);
            stack.selection = if stack.lines.is_empty() {
                None
            } else {
                Some(stack.lines.len() - 1)
            };
        });
    }

    pub fn remove_id(&mut self, id: &str) {
        let Some(index) = self.lines.iter().position(|line| line.id == id) else {
            return;
        };
        self.edit(|stack| {
            stack.lines.remove(index);
            stack.selection = if stack.lines.is_empty() {
                None
            } else if index >= stack.lines.len() {
                Some(stack.lines.len() - 1)
            } else {
                Some(index)
            };
        });
    }

    /// Move a line. `to` is the index in the list after the line has been removed.
    pub fn move_line(&mut self, from: usize, to: usize) {
        if from >= self.lines.len() || to >= self.lines.len() || from == to {
            return;
        }
        self.edit(|stack| {
            let line = stack.lines.remove(from);
            let to = to.min(stack.lines.len());
            stack.lines.insert(to, line);
            stack.selection = Some(to);
        });
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        if !self.lines.iter().any(|line| line.id == id) {
            return;
        }
        self.edit(|stack| {
            if let Some(line) = stack.lines.iter_mut().find(|line| line.id == id) {
                line.enabled = enabled;
            }
        });
    }

    pub fn set_params(&mut self, id: &str, params: Params) {
        if !self.lines.iter().any(|line| line.id == id) {
            return;
        }
        self.edit(|stack| {
            if let Some(line) = stack.lines.iter_mut().find(|line| line.id == id) {
                line.params = params;
            }
        });
    }

    /// `None` clears an explicit binding so the slot uses the nearest producer above.
    pub fn set_binding(&mut self, id: &str, slot: &str, producer: Option<String>) {
        if !self.lines.iter().any(|line| line.id == id) {
            return;
        }
        let slot = slot.to_owned();
        self.edit(|stack| {
            if let Some(line) = stack.lines.iter_mut().find(|line| line.id == id) {
                match producer {
                    Some(producer) => {
                        line.inputs.insert(slot, producer);
                    }
                    None => {
                        line.inputs.remove(&slot);
                    }
                }
            }
        });
    }

    pub fn set_note(&mut self, id: &str, note: impl Into<String>) {
        let note = note.into();
        if !self.lines.iter().any(|line| line.id == id) {
            return;
        }
        self.edit(|stack| {
            if let Some(line) = stack.lines.iter_mut().find(|line| line.id == id) {
                line.note = Some(note);
            }
        });
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.snapshot());
        self.lines = previous.lines;
        self.selection = previous.selection;
        self.extra = previous.extra;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.snapshot());
        self.lines = next.lines;
        self.selection = next.selection;
        self.extra = next.extra;
        true
    }

    pub fn alerts(&self, registry: &Registry, backends: &Backends) -> Vec<Alert> {
        let mut alerts = Vec::new();
        for (index, line) in self.lines.iter().enumerate() {
            if !line.enabled {
                continue;
            }
            let Some(spec) = registry.spec(&line.func) else {
                alerts.push(Alert::new(
                    &line.id,
                    index,
                    ErrorCode::UnknownFn,
                    format!("unknown operation \"{}\"", line.func),
                ));
                continue;
            };
            if !backends.allows(spec.backend) {
                alerts.push(Alert::new(
                    &line.id,
                    index,
                    ErrorCode::BackendMissing,
                    format!("{} needs {}", spec.name, backend_name(spec.backend)),
                ));
            }
            if spec.id == "restore_upscale"
                && backends.allows(crate::registry::Backend::OnnxRestore)
                && let Some((code, text)) = crate::restore::line_alert(&line.params)
            {
                alerts.push(Alert::new(&line.id, index, code, text));
            }
            if spec.id == "background_to_alpha"
                && !backends.allows(crate::registry::Backend::Onnx)
                && line
                    .params
                    .get("protect_subject")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false)
            {
                alerts.push(Alert::new(
                    &line.id,
                    index,
                    ErrorCode::BackendMissing,
                    format!(
                        "{} (Protect subject) needs {}",
                        spec.name,
                        backend_name(crate::registry::Backend::Onnx)
                    ),
                ));
            }
            if let Err(err) = validate_params(&spec.params, &line.params) {
                alerts.push(Alert::new(&line.id, index, err.code, err.message));
            }
            for param in &spec.params {
                if let crate::params::ParamType::Path { .. } = &param.ty
                    && let Some(path) = line.params.get(param.key).and_then(|value| value.as_str())
                    && !path.is_empty()
                    && !std::path::Path::new(path).exists()
                {
                    alerts.push(Alert::new(
                        &line.id,
                        index,
                        ErrorCode::FileMissing,
                        format!("parameter \"{}\" file \"{path}\" does not exist", param.key),
                    ));
                }
            }
            for slot in &spec.inputs {
                if let Err((code, message)) =
                    find_producer(self, registry, index, slot.name, slot.ty, slot.required)
                {
                    alerts.push(Alert::new(&line.id, index, code, message));
                }
            }
        }
        let skip = alerts
            .iter()
            .map(|alert| alert.line_id.as_str())
            .collect::<std::collections::HashSet<_>>();
        alerts.extend(crate::layers::layer_alerts(&self.lines, &skip));
        alerts.sort_by(|left, right| {
            left.position
                .cmp(&right.position)
                .then(left.code.as_str().cmp(right.code.as_str()))
        });
        alerts
    }

    /// The value bound to `slot` on the line at `index`, if that producer already ran.
    #[must_use]
    pub fn bound_value(
        &self,
        registry: &Registry,
        produced: &BTreeMap<String, BTreeMap<String, SlotValue>>,
        index: usize,
        slot: &str,
        kind: ValueKind,
        required: bool,
    ) -> Option<SlotValue> {
        let Ok(Some(position)) = find_producer(self, registry, index, slot, kind, required) else {
            return None;
        };
        let id = &self.lines[position].id;
        produced.get(id).and_then(|slots| {
            slots
                .get(slot)
                .cloned()
                .or_else(|| slots.values().find(|value| value.kind() == kind).cloned())
        })
    }

    pub fn to_json(&self) -> Result<String> {
        let file = StackFile {
            version: self.version,
            lines: self.lines.clone(),
            extra: self.extra.clone(),
        };
        let mut text = serde_json::to_string_pretty(&file).map_err(|err| {
            EngineError::new(ErrorCode::Io, format!("could not write the stack: {err}"))
        })?;
        text.push('\n');
        Ok(text)
    }

    pub fn from_json(text: &str) -> Result<Self> {
        // Notepad and PowerShell 5.1 write a UTF-8 BOM; serde_json rejects it.
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let file: StackFile = serde_json::from_str(text).map_err(|err| {
            EngineError::new(
                ErrorCode::Usage,
                format!("stack file is not valid JSON: {err}"),
            )
        })?;
        if file.version == 0 || file.version > 1 {
            return Err(EngineError::new(
                ErrorCode::Usage,
                format!("stack version {} is not supported", file.version),
            ));
        }
        let mut seen = BTreeMap::<String, ()>::new();
        for line in &file.lines {
            if seen.insert(line.id.clone(), ()).is_some() {
                return Err(EngineError::new(
                    ErrorCode::Usage,
                    format!("duplicate line id \"{}\"", line.id),
                ));
            }
        }
        let mut stack = Self::new();
        stack.lines = file.lines;
        stack.extra = file.extra;
        stack.version = file.version;
        stack.next_id = max_generated_id(&stack.lines);
        stack.selection = if stack.lines.is_empty() {
            None
        } else {
            Some(stack.lines.len() - 1)
        };
        Ok(stack)
    }

    pub fn has_enabled_save(&self) -> bool {
        self.lines
            .iter()
            .any(|line| line.enabled && line.func == "save")
    }

    const ALPHA_BACKDROP: &'static str = "alpha_backdrop";

    /// Solid color shown behind transparent pixels in the preview and used when a save
    /// format has no alpha channel. Stored in the stack file. It is always opaque: a color
    /// with transparency cannot flatten a picture, so any alpha in the file is ignored.
    #[must_use]
    pub fn alpha_backdrop(&self) -> Option<crate::value::Rgba> {
        self.extra.get(Self::ALPHA_BACKDROP).and_then(|value| {
            value
                .as_str()
                .and_then(|text| crate::value::Rgba::parse_hex(text).ok())
                .map(|color| crate::value::Rgba::new(color.r, color.g, color.b, 255))
        })
    }

    /// Set or clear the backdrop, as one undoable edit. Setting what is already set is not
    /// an edit.
    pub fn set_alpha_backdrop(&mut self, color: Option<crate::value::Rgba>) {
        let color = color.map(|color| crate::value::Rgba::new(color.r, color.g, color.b, 255));
        if color == self.alpha_backdrop() {
            return;
        }
        self.edit(|stack| match color {
            Some(color) => {
                stack.extra.insert(
                    Self::ALPHA_BACKDROP.to_owned(),
                    Value::String(color.to_hex()),
                );
            }
            None => {
                stack.extra.remove(Self::ALPHA_BACKDROP);
            }
        });
    }

    fn alloc_id(&mut self) -> String {
        loop {
            self.next_id += 1;
            let id = format!("l{}", self.next_id);
            if self.lines.iter().all(|line| line.id != id) {
                return id;
            }
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            lines: self.lines.clone(),
            selection: self.selection,
            extra: self.extra.clone(),
        }
    }

    fn edit(&mut self, change: impl FnOnce(&mut Stack)) {
        self.undo.push(self.snapshot());
        self.redo.clear();
        change(self);
    }
}

fn max_generated_id(lines: &[Line]) -> u64 {
    lines
        .iter()
        .filter_map(|line| line.id.strip_prefix('l')?.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
}

fn backend_name(backend: crate::registry::Backend) -> &'static str {
    match backend {
        crate::registry::Backend::Native => "the native engine",
        crate::registry::Backend::Magick => "ImageMagick",
        crate::registry::Backend::Ffmpeg => "ffmpeg",
        crate::registry::Backend::OpenCv => "OpenCV (build the engine with --features opencv)",
        crate::registry::Backend::Onnx => {
            "background removal (download it in Settings, Components)"
        }
        crate::registry::Backend::OnnxRestore => {
            "image restoration (download a model in Settings, Components)"
        }
    }
}

/// Whether the line asks to use its own color and not the one set above.
fn overrides_color(line: &Line) -> bool {
    line.params
        .get(crate::set_color::OVERRIDE)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

pub(crate) fn find_producer(
    stack: &Stack,
    registry: &Registry,
    index: usize,
    slot: &str,
    kind: ValueKind,
    required: bool,
) -> std::result::Result<Option<usize>, (ErrorCode, String)> {
    let outputs_kind = |position: usize| -> bool {
        registry
            .spec(&stack.lines[position].func)
            .is_some_and(|spec| spec.outputs_kind(kind))
    };
    let geometry_between = |from: usize| -> bool {
        stack.lines[from + 1..index].iter().any(|line| {
            line.enabled
                && registry
                    .spec(&line.func)
                    .is_some_and(|spec| spec.changes_geometry_with(&line.params))
        })
    };
    let line = &stack.lines[index];
    // A line that overrides the set color uses its own, so nothing feeds it and nothing is
    // checked: a color line that has gone missing or stale does not matter to it.
    if kind == ValueKind::Color && slot == "color" && overrides_color(line) {
        return Ok(None);
    }
    if let Some(producer_id) = line.inputs.get(slot) {
        let Some(position) = stack
            .lines
            .iter()
            .position(|candidate| &candidate.id == producer_id)
        else {
            return Err((
                ErrorCode::BindingBroken,
                format!("input \"{slot}\" points at missing line \"{producer_id}\""),
            ));
        };
        let producer = &stack.lines[position];
        if !producer.enabled {
            return Err((
                ErrorCode::BindingBroken,
                format!("input \"{slot}\" points at disabled line \"{producer_id}\""),
            ));
        }
        if position >= index {
            return Err((
                ErrorCode::BindingBroken,
                format!("input \"{slot}\" points at line \"{producer_id}\", which is not above"),
            ));
        }
        if !outputs_kind(position) {
            return Err((
                ErrorCode::BindingBroken,
                format!(
                    "input \"{slot}\" points at \"{producer_id}\", which does not produce {kind}",
                    kind = kind.as_str()
                ),
            ));
        }
        if kind == ValueKind::Mask && geometry_between(position) {
            return Err((
                ErrorCode::MaskStale,
                format!("mask from line \"{producer_id}\" is stale"),
            ));
        }
        return Ok(Some(position));
    }
    let Some(position) = (0..index)
        .rev()
        .find(|position| stack.lines[*position].enabled && outputs_kind(*position))
    else {
        return if required {
            Err((
                ErrorCode::NoProducer,
                format!(
                    "input \"{slot}\" needs a {kind} from a line above",
                    kind = kind.as_str()
                ),
            ))
        } else {
            Ok(None)
        };
    };
    // A mask a later line has already used up does not quietly feed an optional input
    // further down: a mask a delete or fill consumed no longer limits a color tool. Name the
    // producer with an explicit binding to use it again. A color is not used up. It is the
    // set color for every line below it, until another color line above them replaces it.
    if !required && kind != ValueKind::Color {
        let spent = stack.lines[position + 1..index].iter().any(|between| {
            between.enabled
                && registry.spec(&between.func).is_some_and(|spec| {
                    spec.inputs
                        .iter()
                        .any(|input| input.required && input.ty == kind)
                        && !spec.outputs_kind(kind)
                })
        });
        if spent {
            return Ok(None);
        }
    }
    if kind == ValueKind::Mask && geometry_between(position) {
        let id = &stack.lines[position].id;
        return Err((
            ErrorCode::MaskStale,
            format!("mask from line \"{id}\" is stale"),
        ));
    }
    Ok(Some(position))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::{Ctx, Operation};
    use crate::registry::{Backend, Category, OpSpec, Slot};
    use serde_json::json;

    struct SpecOp {
        spec: OpSpec,
    }

    impl Operation for SpecOp {
        fn spec(&self) -> OpSpec {
            self.spec.clone()
        }
        fn run(&self, _ctx: &mut Ctx<'_>) -> Result<()> {
            Ok(())
        }
    }

    fn registry_with(specs: Vec<OpSpec>) -> Registry {
        let mut registry = Registry::empty();
        for spec in specs {
            registry.push(Box::new(SpecOp { spec })).unwrap();
        }
        registry
    }

    #[test]
    fn edits_follow_the_selection_rules_and_do_not_reuse_ids() {
        let mut stack = Stack::new();
        let first = stack.insert_below("flip_h", Params::new());
        let second = stack.insert_below("flip_v", Params::new());
        let third = stack.insert_below("save", Params::new());
        assert_eq!(stack.lines().len(), 3);
        assert_eq!(stack.selection(), Some(2));
        stack.select(Some(0));
        assert_eq!(stack.undo_depth(), 3);
        stack.insert_below("crop_px", Params::new());
        assert_eq!(stack.lines()[1].func, "crop_px");
        assert_eq!(stack.selection(), Some(1));
        stack.remove_id(&third);
        assert_eq!(
            stack.lines().last().unwrap().id,
            stack.lines()[stack.selection().unwrap()].id
        );
        stack.remove_selected();
        assert!(stack.lines().iter().all(|line| line.id != second));
        let before = stack.lines()[0].id.clone();
        stack.undo();
        stack.undo();
        let fresh = stack.insert_below("flip_h", Params::new());
        assert_ne!(fresh, first);
        assert_ne!(fresh, before);
        assert!(stack.undo());
        assert!(stack.redo());
        let depth = stack.undo_depth();
        stack.select(Some(0));
        assert_eq!(stack.undo_depth(), depth);
    }

    #[test]
    fn undo_then_a_new_edit_drops_the_redo_branch() {
        let mut stack = Stack::new();
        stack.insert_below("flip_h", Params::new());
        stack.insert_below("flip_v", Params::new());
        assert!(stack.undo());
        stack.insert_below("save", Params::new());
        assert!(!stack.redo());
        assert_eq!(stack.lines().len(), 2);
        assert_eq!(stack.lines()[1].func, "save");
    }

    #[test]
    fn alerts_cover_unknown_ops_broken_bindings_and_stale_masks() {
        let registry = registry_with(vec![
            OpSpec::new(
                "make_mask",
                "Make mask",
                Category::Selection,
                Backend::Native,
            )
            .output(Slot::required("mask", ValueKind::Mask)),
            OpSpec::new("resize_pct", "Resize", Category::Geometry, Backend::Native).geometry(),
            OpSpec::new("use_mask", "Use mask", Category::Selection, Backend::Native)
                .input(Slot::required("mask", ValueKind::Mask)),
            OpSpec::new("keep", "Keep", Category::ColorTone, Backend::Native),
            OpSpec::new(
                "needs_magick",
                "Deskew",
                Category::Geometry,
                Backend::Magick,
            ),
        ]);
        let mut stack = Stack::new();
        stack.insert_below("make_mask", Params::new());
        stack.insert_below("resize_pct", Params::new());
        let user = stack.insert_below("use_mask", Params::new());
        stack.insert_below("missing", Params::new());
        stack.insert_below("needs_magick", Params::new());
        let alerts = stack.alerts(&registry, &Backends::native_only());
        assert!(
            alerts
                .iter()
                .any(|alert| alert.code == ErrorCode::MaskStale && alert.line_id == user)
        );
        assert!(
            alerts
                .iter()
                .any(|alert| alert.code == ErrorCode::UnknownFn)
        );
        assert!(
            alerts
                .iter()
                .any(|alert| alert.code == ErrorCode::BackendMissing)
        );
        let codes: Vec<_> = alerts.iter().map(|alert| alert.position).collect();
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        assert_eq!(codes, sorted);

        let mut explicit = Stack::new();
        explicit.insert_below("keep", Params::new());
        let id = explicit.insert_below("use_mask", Params::new());
        explicit.set_binding(&id, "mask", Some("missing-line".to_owned()));
        assert!(
            explicit
                .alerts(&registry, &Backends::native_only())
                .iter()
                .any(|alert| alert.code == ErrorCode::BindingBroken)
        );

        let mut disabled = Stack::new();
        let producer = disabled.insert_below("make_mask", Params::new());
        disabled.insert_below("use_mask", Params::new());
        disabled.set_enabled(&producer, false);
        assert!(
            disabled
                .alerts(&registry, &Backends::native_only())
                .iter()
                .any(|alert| alert.code == ErrorCode::NoProducer)
        );
    }

    #[test]
    fn alpha_backdrop_round_trips_in_the_stack_file() {
        let mut stack = Stack::new();
        assert!(stack.alpha_backdrop().is_none());
        let color = crate::value::Rgba::new(240, 240, 240, 255);
        stack.set_alpha_backdrop(Some(color));
        assert_eq!(stack.alpha_backdrop(), Some(color));
        let again = Stack::from_json(&stack.to_json().unwrap()).unwrap();
        assert_eq!(again.alpha_backdrop(), Some(color));
        stack.set_alpha_backdrop(None);
        assert!(stack.alpha_backdrop().is_none());
    }

    #[test]
    fn stack_json_round_trips_and_keeps_unknown_fields() {
        let text = "{\n  \"version\": 1,\n  \"lines\": [\n    {\n      \"id\": \"a1\",\n      \"fn\": \"flip_h\",\n      \"enabled\": true,\n      \"label\": \"keep me\"\n    }\n  ],\n  \"author\": \"ada\"\n}\n";
        let stack = Stack::from_json(text).unwrap();
        assert_eq!(stack.lines()[0].extra.get("label"), Some(&json!("keep me")));
        assert_eq!(stack.extra.get("author"), Some(&json!("ada")));
        let again = Stack::from_json(&stack.to_json().unwrap()).unwrap();
        assert_eq!(again.to_json().unwrap(), stack.to_json().unwrap());
        assert!(Stack::from_json("{\"version\": 2, \"lines\": []}").is_err());
        assert!(Stack::from_json("{").is_err());
    }

    #[test]
    fn from_json_accepts_a_utf8_bom() {
        let text = "\u{feff}{\"version\": 1, \"lines\": []}";
        assert!(Stack::from_json(text).is_ok());
    }

    #[test]
    fn replacing_the_stack_is_one_undoable_edit() {
        let mut stack = Stack::new();
        stack.insert_below("flip_h", Params::new());
        stack.insert_below("flip_v", Params::new());
        let other =
            Stack::from_json(r#"{"version":1,"lines":[{"id":"z","fn":"resize_pct"}]}"#).unwrap();
        stack.replace_with(other);
        assert_eq!(stack.lines().len(), 1);
        assert_eq!(stack.lines()[0].id, "z");
        assert!(stack.undo());
        assert_eq!(stack.lines().len(), 2, "undo brings the old stack back");
        assert!(stack.redo());
        assert_eq!(stack.lines()[0].id, "z");
        stack.replace_with(Stack::new());
        assert!(stack.lines().is_empty());
        assert!(stack.undo());
        assert_eq!(stack.lines().len(), 1);
    }
}
