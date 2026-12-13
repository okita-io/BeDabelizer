//! Operation specs and the registry that lists them.

use crate::error::{EngineError, ErrorCode, Result};
use crate::params::Param;
use crate::pipeline::Operation;
use crate::value::ValueKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Geometry,
    Values,
    Selection,
    ColorTone,
    Filters,
    Features,
    Compositing,
    Metadata,
    Flow,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Native,
    Magick,
    Ffmpeg,
    OpenCv,
    /// ONNX Runtime and a model, downloaded from Settings.
    Onnx,
    /// ONNX Runtime and at least one image-restoration model. Separate from `Onnx`,
    /// because a mask model alone cannot run a restoration operation.
    OnnxRestore,
}

/// Which optional tools were found. Native is always available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backends {
    pub native: bool,
    pub magick: bool,
    pub ffmpeg: bool,
    pub opencv: bool,
    pub onnx: bool,
    pub onnx_restore: bool,
}

impl Backends {
    #[must_use]
    pub fn native_only() -> Self {
        Self {
            native: true,
            magick: false,
            ffmpeg: false,
            opencv: false,
            onnx: false,
            onnx_restore: false,
        }
    }

    /// Native plus the backends compiled into this build. OpenCV is present only when
    /// the engine was built with the `opencv` feature.
    #[must_use]
    pub fn available() -> Self {
        Self {
            opencv: cfg!(feature = "opencv"),
            onnx: crate::ml::ready(),
            onnx_restore: crate::restore::ready(),
            ..Self::native_only()
        }
    }

    #[must_use]
    pub fn allows(self, backend: Backend) -> bool {
        match backend {
            Backend::Native => self.native,
            Backend::Magick => self.magick,
            Backend::Ffmpeg => self.ffmpeg,
            Backend::OpenCv => self.opencv,
            Backend::Onnx => self.onnx,
            Backend::OnnxRestore => self.onnx_restore,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub name: &'static str,
    pub ty: ValueKind,
    pub required: bool,
}

impl Slot {
    #[must_use]
    pub fn required(name: &'static str, ty: ValueKind) -> Self {
        Self {
            name,
            ty,
            required: true,
        }
    }

    #[must_use]
    pub fn optional(name: &'static str, ty: ValueKind) -> Self {
        Self {
            name,
            ty,
            required: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct OpSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub family: Option<&'static str>,
    pub category: Category,
    pub backend: Backend,
    pub params: Vec<Param>,
    pub inputs: Vec<Slot>,
    pub outputs: Vec<Slot>,
    pub changes_geometry: bool,
    /// When set, the operation changes the canvas only while this Bool parameter is on.
    pub geometry_when: Option<&'static str>,
    /// The operation's heavy step can run on the GPU when the GPU is switched on.
    pub gpu: bool,
}

impl OpSpec {
    #[must_use]
    pub fn new(id: &'static str, name: &'static str, category: Category, backend: Backend) -> Self {
        Self {
            id,
            name,
            family: None,
            category,
            backend,
            params: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            changes_geometry: false,
            geometry_when: None,
            gpu: false,
        }
    }

    /// Mark the operation as one whose heavy step can run on the GPU.
    #[must_use]
    pub fn gpu(mut self) -> Self {
        self.gpu = true;
        self
    }

    #[must_use]
    pub fn family(mut self, family: &'static str) -> Self {
        self.family = Some(family);
        self
    }

    #[must_use]
    pub fn param(mut self, param: Param) -> Self {
        self.params.push(param);
        self
    }

    #[must_use]
    pub fn input(mut self, slot: Slot) -> Self {
        self.inputs.push(slot);
        self
    }

    #[must_use]
    pub fn output(mut self, slot: Slot) -> Self {
        self.outputs.push(slot);
        self
    }

    #[must_use]
    pub fn geometry(mut self) -> Self {
        self.changes_geometry = true;
        self
    }

    /// The operation changes the canvas only while the Bool parameter `key` is on.
    #[must_use]
    pub fn geometry_when(mut self, key: &'static str) -> Self {
        self.changes_geometry = true;
        self.geometry_when = Some(key);
        self
    }

    /// Whether this operation, with these parameters, changes the canvas.
    #[must_use]
    pub fn changes_geometry_with(&self, params: &crate::params::Params) -> bool {
        if !self.changes_geometry {
            return false;
        }
        let Some(key) = self.geometry_when else {
            return true;
        };
        params
            .get(key)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or_else(|| {
                self.param_named(key)
                    .and_then(|param| param.default_json().as_bool())
                    .unwrap_or(true)
            })
    }

    #[must_use]
    pub fn param_named(&self, key: &str) -> Option<&Param> {
        self.params.iter().find(|param| param.key == key)
    }

    #[must_use]
    pub fn outputs_kind(&self, kind: ValueKind) -> bool {
        self.outputs.iter().any(|slot| slot.ty == kind)
    }
}

/// Every operation the process can run, including ones whose backend is missing.
pub struct Registry {
    ops: Vec<Box<dyn Operation>>,
}

impl Registry {
    #[must_use]
    pub fn empty() -> Self {
        Self { ops: Vec::new() }
    }

    pub fn push(&mut self, op: Box<dyn Operation>) -> Result<()> {
        let id = op.spec().id;
        if self.ops.iter().any(|existing| existing.spec().id == id) {
            return Err(EngineError::new(
                ErrorCode::Setup,
                format!("duplicate operation id \"{id}\""),
            ));
        }
        self.ops.push(Box::new(crate::set_color::SetColor::new(op)));
        Ok(())
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&dyn Operation> {
        self.ops
            .iter()
            .find(|op| op.spec().id == id)
            .map(|op| op.as_ref())
    }

    #[must_use]
    pub fn spec(&self, id: &str) -> Option<OpSpec> {
        self.get(id).map(|op| op.spec())
    }

    /// Catalog entries whose backend is available, in registration order.
    #[must_use]
    pub fn list(&self, backends: Backends) -> Vec<OpSpec> {
        self.ops
            .iter()
            .map(|op| op.spec())
            .filter(|spec| backends.allows(spec.backend))
            .collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::Ctx;

    struct Twice;

    impl Operation for Twice {
        fn spec(&self) -> OpSpec {
            OpSpec::new("twice", "Twice", Category::Geometry, Backend::Native)
        }
        fn run(&self, _ctx: &mut Ctx<'_>) -> Result<()> {
            Ok(())
        }
    }

    struct Hidden;

    impl Operation for Hidden {
        fn spec(&self) -> OpSpec {
            OpSpec::new("deskew", "Deskew", Category::Geometry, Backend::Magick)
        }
        fn run(&self, _ctx: &mut Ctx<'_>) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn duplicate_ids_fail_and_missing_backends_are_hidden() {
        let mut registry = Registry::empty();
        registry.push(Box::new(Twice)).unwrap();
        let err = registry.push(Box::new(Twice)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Setup);
        registry.push(Box::new(Hidden)).unwrap();
        let listed = registry.list(Backends::native_only());
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "twice");
        assert_eq!(registry.len(), 2);
    }
}
