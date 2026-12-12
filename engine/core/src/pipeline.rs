//! Run a stack on one image, passing values and output state from line to line.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::cancel::CancelToken;
use crate::error::Result;
use crate::image::Image;
use crate::layers::{LayerState, is_layer_op};
use crate::output::OutputState;
use crate::params::{
    Params, read_bool, read_color, read_f64, read_i64, read_numbers, read_string,
    scale_pixel_params,
};
use crate::registry::{Backends, OpSpec, Registry};
use crate::settings::Settings;
use crate::stack::Stack;
use crate::value::{Rgba, Value};

/// Where one `Save` line will write, decided before the parallel run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedSave {
    pub path: PathBuf,
    pub action: SaveAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveAction {
    Write,
    /// The target already exists and the policy says skip.
    SkipExists,
    /// A later file in the same run writes this path, and the policy says overwrite.
    SkipSuperseded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveRecord {
    pub path: PathBuf,
    pub action: SaveAction,
}

/// The source file a run is processing.
#[derive(Debug, Clone)]
pub struct SourceInfo {
    pub path: PathBuf,
    pub file_name: String,
    pub stem: String,
    pub format_name: String,
    pub relative_dir: PathBuf,
    pub index: usize,
}

/// What an operation can see and change.
pub struct Ctx<'a> {
    pub image: &'a mut Image,
    pub params: &'a Params,
    pub spec: &'a OpSpec,
    pub inputs: BTreeMap<String, Value>,
    pub output: &'a mut OutputState,
    pub source: &'a SourceInfo,
    pub settings: &'a Settings,
    pub plan: Option<PlannedSave>,
    pub write: bool,
    pub produced: BTreeMap<String, Value>,
    pub saved: Option<SaveRecord>,
    /// How much the image was reduced for a preview proxy. 1.0 for full size.
    pub scale: f64,
    /// Opened files and layers. Empty until Open file, Create layer, Set layer, or Place runs.
    pub layers: &'a mut LayerState,
}

impl Ctx<'_> {
    pub fn f64(&self, key: &str) -> Result<f64> {
        read_f64(self.param(key)?, self.params)
    }

    pub fn i64(&self, key: &str) -> Result<i64> {
        read_i64(self.param(key)?, self.params)
    }

    pub fn bool(&self, key: &str) -> Result<bool> {
        read_bool(self.param(key)?, self.params)
    }

    pub fn string(&self, key: &str) -> Result<String> {
        read_string(self.param(key)?, self.params)
    }

    pub fn numbers(&self, key: &str, len: usize) -> Result<Vec<f64>> {
        read_numbers(self.param(key)?, self.params, len)
    }

    /// A color setting. When a line above sets a color and this line does not override it,
    /// that color stands in for the line's own `color` or `background` setting.
    pub fn color(&self, key: &str) -> Result<Rgba> {
        if crate::set_color::is_primary(key)
            && let Some(Value::Color(color)) = self.inputs.get("color")
        {
            return Ok(*color);
        }
        read_color(self.param(key)?, self.params)
    }

    pub fn produce(&mut self, slot: &str, value: Value) {
        self.produced.insert(slot.to_owned(), value);
    }

    /// Record a note that does not stop the line. Missing metadata uses this.
    pub fn warn(&mut self, message: impl Into<String>) {
        self.output.warnings.push(message.into());
    }

    fn param(&self, key: &str) -> Result<&crate::params::Param> {
        self.spec
            .param_named(key)
            .ok_or_else(|| crate::error::EngineError::param(key, "is not on this operation"))
    }
}

/// An operation is a spec plus a pure function of the current image, aside from `Save`.
pub trait Operation: Send + Sync {
    fn spec(&self) -> OpSpec;
    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()>;
}

pub struct RunResult {
    pub image: Image,
    pub saves: Vec<SaveRecord>,
    /// Set when a skip rule ended the run. Lines after that rule did not run.
    pub skipped: Option<String>,
    pub warnings: Vec<String>,
}

/// Values lines have produced so far, by line id then slot name.
pub type Produced = BTreeMap<String, BTreeMap<String, Value>>;

/// Everything `run_lines` reads and updates while it walks the stack.
pub(crate) struct RunState<'a> {
    pub image: &'a mut Image,
    pub produced: &'a mut Produced,
    pub output: &'a mut OutputState,
    pub saves: &'a mut Vec<SaveRecord>,
    pub layers: LayerState,
}

/// Run one operation and return the values and save record it produced.
#[allow(clippy::too_many_arguments)]
fn invoke(
    op: &dyn Operation,
    image: &mut Image,
    layers: &mut LayerState,
    params: &Params,
    spec: &OpSpec,
    inputs: BTreeMap<String, Value>,
    output: &mut OutputState,
    source: &SourceInfo,
    settings: &Settings,
    plan: Option<PlannedSave>,
    write: bool,
    scale: f64,
) -> Result<(BTreeMap<String, Value>, Option<SaveRecord>)> {
    let mut ctx = Ctx {
        image,
        params,
        spec,
        inputs,
        output,
        source,
        settings,
        plan,
        write,
        produced: BTreeMap::new(),
        saved: None,
        scale,
        layers,
    };
    op.run(&mut ctx)?;
    Ok((ctx.produced, ctx.saved))
}

/// Run the lines in `range` in order. Disabled lines and lines in `alerted` are skipped.
/// `after_line` sees the image and produced values after each line that ran.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_lines(
    stack: &Stack,
    registry: &Registry,
    alerted: &std::collections::HashSet<String>,
    state: &mut RunState<'_>,
    source: &SourceInfo,
    settings: &Settings,
    plans: &mut std::vec::IntoIter<PlannedSave>,
    write: bool,
    range: std::ops::Range<usize>,
    scale: f64,
    cancel: &CancelToken,
    after_line: &mut dyn FnMut(usize, &Image, &Produced, &LayerState),
) -> Result<()> {
    state.output.backdrop = stack.alpha_backdrop();
    // Slow operations (a model run) poll this render's token through `check_current`.
    let _scope = crate::cancel::scope(cancel);
    for index in range {
        cancel.check()?;
        let line = &stack.lines()[index];
        if !line.enabled || alerted.contains(&line.id) {
            continue;
        }
        let Some(op) = registry.get(&line.func) else {
            continue;
        };
        let spec = op.spec();
        if !write && spec.id == "save" {
            continue;
        }
        let mut inputs = BTreeMap::new();
        for slot in &spec.inputs {
            if let Some(value) = stack.bound_value(
                registry,
                state.produced,
                index,
                slot.name,
                slot.ty,
                slot.required,
            ) {
                inputs.insert(slot.name.to_owned(), value);
            }
        }
        let plan = if spec.id == "save" {
            plans.next()
        } else {
            None
        };
        let scaled = scale_pixel_params(&spec.params, &line.params, scale);
        let line_id = line.id.clone();
        let (produced_now, saved_now, deep_before) =
            // Save writes the picture the preview shows, all layers flattened, not the one
            // layer that happens to be active.
            if state.layers.is_engaged() && !is_layer_op(spec.id) && spec.id != "save" {
                let mut working = state.layers.take_active();
                let deep_before = working.is_rgba16();
                let result = invoke(
                    op,
                    &mut working,
                    &mut state.layers,
                    &scaled,
                    &spec,
                    inputs,
                    state.output,
                    source,
                    settings,
                    plan,
                    write,
                    scale,
                );
                state.layers.restore_active(working);
                let (produced_now, saved_now) = result?;
                state.layers.mark_active_touched();
                state.layers.sync_canvas();
                *state.image = state.layers.flatten();
                (produced_now, saved_now, deep_before)
            } else {
                let deep_before = state.image.is_rgba16();
                let result = invoke(
                    op,
                    state.image,
                    &mut state.layers,
                    &scaled,
                    &spec,
                    inputs,
                    state.output,
                    source,
                    settings,
                    plan,
                    write,
                    scale,
                );
                let (produced_now, saved_now) = result?;
                if state.layers.is_engaged() {
                    state.layers.sync_canvas();
                    *state.image = state.layers.flatten();
                }
                (produced_now, saved_now, deep_before)
            };
        if deep_before && !state.image.is_rgba16() {
            state.output.warnings.push(format!(
                "{} worked in 8-bit, so the 16-bit image was converted",
                spec.name
            ));
        }
        if !produced_now.is_empty() {
            state.produced.insert(line_id, produced_now);
        }
        if let Some(saved) = saved_now {
            state.saves.push(saved);
        }
        after_line(index, state.image, state.produced, &state.layers);
        if state.output.skip_rule.is_some() {
            break;
        }
    }
    Ok(())
}

/// Ids of enabled lines that cannot run.
pub(crate) fn alerted_ids(
    stack: &Stack,
    registry: &Registry,
    backends: &Backends,
) -> std::collections::HashSet<String> {
    stack
        .alerts(registry, backends)
        .into_iter()
        .map(|alert| alert.line_id)
        .collect()
}

/// Apply every enabled, alert-free line. Lines with alerts are skipped.
#[allow(clippy::too_many_arguments)]
pub fn execute(
    stack: &Stack,
    registry: &Registry,
    backends: &Backends,
    mut image: Image,
    source: &SourceInfo,
    settings: &Settings,
    plans: Vec<PlannedSave>,
    write: bool,
    through: Option<usize>,
) -> Result<RunResult> {
    let alerted = alerted_ids(stack, registry, backends);
    let mut output = OutputState::default();
    let mut produced = Produced::new();
    let mut saves = Vec::new();
    let end = through.map_or(stack.lines().len(), |stop| {
        (stop + 1).min(stack.lines().len())
    });
    run_lines(
        stack,
        registry,
        &alerted,
        &mut RunState {
            image: &mut image,
            produced: &mut produced,
            output: &mut output,
            saves: &mut saves,
            layers: LayerState::default(),
        },
        source,
        settings,
        &mut plans.into_iter(),
        write,
        0..end,
        1.0,
        &CancelToken::new(),
        &mut |_, _, _, _| {},
    )?;
    Ok(RunResult {
        image,
        saves,
        skipped: output.skip_rule,
        warnings: output.warnings,
    })
}
