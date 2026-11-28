//! Run a stack on one image, passing values and output state from line to line.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::error::Result;
use crate::image::Image;
use crate::output::OutputState;
use crate::params::{Params, read_bool, read_color, read_f64, read_i64, read_numbers, read_string};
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
    SkipExists,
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

    pub fn color(&self, key: &str) -> Result<Rgba> {
        read_color(self.param(key)?, self.params)
    }

    pub fn produce(&mut self, slot: &str, value: Value) {
        self.produced.insert(slot.to_owned(), value);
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
    let alerted: std::collections::HashSet<String> = stack
        .alerts(registry, backends)
        .into_iter()
        .map(|alert| alert.line_id)
        .collect();
    let mut output = OutputState::default();
    let mut plans = plans.into_iter();
    let mut produced: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    let mut saves = Vec::new();
    for (index, line) in stack.lines().iter().enumerate() {
        if through.is_some_and(|stop| index > stop) {
            break;
        }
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
                &produced,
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
        let mut ctx = Ctx {
            image: &mut image,
            params: &line.params,
            spec: &spec,
            inputs,
            output: &mut output,
            source,
            settings,
            plan,
            write,
            produced: BTreeMap::new(),
            saved: None,
        };
        op.run(&mut ctx)?;
        if !ctx.produced.is_empty() {
            produced.insert(line.id.clone(), ctx.produced);
        }
        if let Some(saved) = ctx.saved {
            saves.push(saved);
        }
    }
    Ok(RunResult { image, saves })
}
