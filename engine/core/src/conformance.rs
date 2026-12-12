//! SPEC 8.3 checks that apply to every registered operation.
//!
//! Item 1 checks the spec. Items 3 and 7 run the operation on a 1×1 image and an
//! image with partial alpha: it must not panic, and two runs must match. A returned
//! error is a defined result. A panic is not.

use std::collections::{BTreeMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use crate::error::EngineError;
use crate::image::Image;
use crate::output::OutputState;
use crate::params::{Params, validate};
use crate::pipeline::{Ctx, Operation, SourceInfo};
use crate::registry::{Category, OpSpec, Registry};
use crate::settings::Settings;

/// One SPEC 8.3 failure. `item` is `spec`, `edge`, or `determinism`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConformanceFailure {
    pub id: String,
    pub item: &'static str,
    pub detail: String,
}

/// Run template items 1, 3, and 7 on every operation in `registry`.
#[must_use]
pub fn check_registry(registry: &Registry) -> Vec<ConformanceFailure> {
    let backends = crate::registry::Backends {
        native: true,
        magick: true,
        ffmpeg: true,
        opencv: true,
        onnx: true,
        onnx_restore: true,
    };
    let specs = registry.list(backends);
    let mut failures = spec_failures(&specs);
    // Real inference takes seconds per call, so the template does not run the AI operations.
    for spec in specs.iter().filter(|spec| {
        !matches!(
            spec.backend,
            crate::registry::Backend::Onnx | crate::registry::Backend::OnnxRestore
        )
    }) {
        let Some(op) = registry.get(spec.id) else {
            failures.push(failure(spec.id, "spec", "is missing from the registry"));
            continue;
        };
        failures.extend(run_failures(op));
    }
    failures
}

fn spec_failures(specs: &[OpSpec]) -> Vec<ConformanceFailure> {
    let mut failures = Vec::new();
    let mut seen = HashSet::new();
    let mut families: BTreeMap<&str, Vec<&OpSpec>> = BTreeMap::new();
    for spec in specs {
        if spec.id.is_empty() || !is_ident(spec.id) {
            failures.push(failure(spec.id, "spec", "id must be snake_case"));
        }
        if !seen.insert(spec.id) {
            failures.push(failure(spec.id, "spec", "id is duplicated"));
        }
        if spec.name.is_empty() {
            failures.push(failure(spec.id, "spec", "name is empty"));
        }
        if !category_is_catalog(spec.category) {
            failures.push(failure(
                spec.id,
                "spec",
                "category is not a catalog category",
            ));
        }
        let mut keys = HashSet::new();
        for param in &spec.params {
            if param.key.is_empty() || !is_ident(param.key) || !keys.insert(param.key) {
                failures.push(failure(
                    spec.id,
                    "spec",
                    format!(
                        "parameter \"{}\" is missing, duplicated, or not snake_case",
                        param.key
                    ),
                ));
            }
            if let Err(err) = validate(param, &param.default_json()) {
                failures.push(failure(
                    spec.id,
                    "spec",
                    format!("parameter \"{}\" default is invalid: {err}", param.key),
                ));
            }
        }
        for slot in spec.inputs.iter().chain(spec.outputs.iter()) {
            if slot.name.is_empty() || !is_ident(slot.name) {
                failures.push(failure(
                    spec.id,
                    "spec",
                    format!("slot \"{}\" must be snake_case", slot.name),
                ));
            }
        }
        if let Some(family) = spec.family {
            if family.is_empty() || !is_ident(family) {
                failures.push(failure(spec.id, "spec", "family must be snake_case"));
            }
            families.entry(family).or_default().push(spec);
        }
    }
    for (family, members) in families {
        let category = members[0].category;
        let backend = members[0].backend;
        let mut names = HashSet::new();
        for member in members {
            if member.category != category || member.backend != backend {
                failures.push(failure(
                    member.id,
                    "spec",
                    format!("family \"{family}\" mixes categories or backends"),
                ));
            }
            if !names.insert(member.name) {
                failures.push(failure(
                    member.id,
                    "spec",
                    format!("family \"{family}\" repeats the name \"{}\"", member.name),
                ));
            }
        }
    }
    failures
}

fn run_failures(op: &dyn Operation) -> Vec<ConformanceFailure> {
    let spec = op.spec();
    let mut failures = Vec::new();
    for (label, image) in [("1x1", solid()), ("alpha", alpha())] {
        let first = invoke(op, image.clone());
        let second = invoke(op, image);
        match (&first, &second) {
            (Outcome::Panic(message), _) | (_, Outcome::Panic(message)) => {
                failures.push(failure(
                    spec.id,
                    "edge",
                    format!("{label} panicked: {message}"),
                ));
            }
            (Outcome::Ready(left), Outcome::Ready(right)) if !same_result(left, right) => {
                failures.push(failure(
                    spec.id,
                    "determinism",
                    format!("{label} produced two different results"),
                ));
            }
            (Outcome::Ready(result), Outcome::Ready(_)) => {
                if let Some(detail) = undefined(result) {
                    failures.push(failure(spec.id, "edge", format!("{label} {detail}")));
                }
            }
        }
    }
    failures
}

fn same_result(
    left: &std::result::Result<Image, EngineError>,
    right: &std::result::Result<Image, EngineError>,
) -> bool {
    match (left, right) {
        (Ok(left), Ok(right)) => {
            left.width() == right.width()
                && left.height() == right.height()
                && left.is_rgba16() == right.is_rgba16()
                && left.to_rgba8_vec() == right.to_rgba8_vec()
        }
        (Err(left), Err(right)) => left == right,
        _ => false,
    }
}

fn undefined(result: &std::result::Result<Image, EngineError>) -> Option<String> {
    match result {
        Ok(image) => {
            if image.width() == 0 || image.height() == 0 {
                return Some("has a zero dimension".to_owned());
            }
            let pixels = image.to_rgba8_vec();
            let expect = image.width() as usize * image.height() as usize * 4;
            if pixels.len() != expect {
                return Some("pixel buffer does not match its size".to_owned());
            }
            let _ = image.pixel(0, 0);
            None
        }
        Err(err) if err.message.is_empty() => Some("returned an empty error".to_owned()),
        Err(_) => None,
    }
}

enum Outcome {
    Ready(std::result::Result<Image, EngineError>),
    Panic(String),
}

fn invoke(op: &dyn Operation, mut image: Image) -> Outcome {
    let spec = op.spec();
    let params = defaults_for(&spec.params);
    let mut output = OutputState::default();
    let mut layers = crate::layers::LayerState::default();
    let source = source();
    let settings = Settings::default();
    let run = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = Ctx {
            image: &mut image,
            params: &params,
            spec: &spec,
            inputs: BTreeMap::new(),
            output: &mut output,
            source: &source,
            settings: &settings,
            plan: None,
            write: false,
            produced: BTreeMap::new(),
            saved: None,
            scale: 1.0,
            layers: &mut layers,
        };
        let result = op.run(&mut ctx);
        drop(ctx);
        result.map(|()| image)
    }));
    match run {
        Ok(result) => Outcome::Ready(result),
        Err(payload) => Outcome::Panic(panic_message(payload)),
    }
}

fn defaults_for(params: &[crate::params::Param]) -> Params {
    let mut values = Params::new();
    for param in params {
        values.insert(param.key, param.default_json());
    }
    values
}

fn solid() -> Image {
    Image::from_rgba8(1, 1, vec![10, 20, 30, 255]).expect("1x1")
}

fn alpha() -> Image {
    Image::from_rgba8(
        2,
        2,
        vec![0, 0, 0, 0, 255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 64],
    )
    .expect("alpha")
}

fn source() -> SourceInfo {
    SourceInfo {
        path: PathBuf::from("a.png"),
        file_name: "a.png".to_owned(),
        stem: "a".to_owned(),
        format_name: "png".to_owned(),
        relative_dir: PathBuf::new(),
        index: 0,
    }
}

fn failure(id: &str, item: &'static str, detail: impl Into<String>) -> ConformanceFailure {
    ConformanceFailure {
        id: id.to_owned(),
        item,
        detail: detail.into(),
    }
}

fn is_ident(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some(ch) if ch.is_ascii_lowercase())
        && chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

fn category_is_catalog(category: Category) -> bool {
    matches!(
        category,
        Category::Geometry
            | Category::Values
            | Category::Selection
            | Category::ColorTone
            | Category::Filters
            | Category::Features
            | Category::Compositing
            | Category::Metadata
            | Category::Flow
            | Category::Output
    )
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        return (*message).to_owned();
    }
    if let Some(message) = payload.downcast_ref::<String>() {
        return message.clone();
    }
    "the operation panicked".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::builtin_registry;
    use crate::pipeline::Operation;
    use crate::registry::{Backend, Category, OpSpec, Registry};

    struct Boom;

    impl Operation for Boom {
        fn spec(&self) -> OpSpec {
            OpSpec::new("boom", "Boom", Category::Geometry, Backend::Native)
        }

        fn run(&self, _ctx: &mut Ctx<'_>) -> crate::error::Result<()> {
            panic!("boom on a 1x1 image");
        }
    }

    #[test]
    fn builtin_operations_pass_the_template() {
        let failures = check_registry(&builtin_registry());
        assert!(
            failures.is_empty(),
            "{}",
            failures
                .iter()
                .map(|failure| format!("{} {}: {}", failure.id, failure.item, failure.detail))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn a_panic_on_a_one_pixel_image_is_reported() {
        let mut registry = Registry::empty();
        registry.push(Box::new(Boom)).unwrap();
        let failures = check_registry(&registry);
        assert!(
            failures.iter().any(|failure| {
                failure.id == "boom" && failure.item == "edge" && failure.detail.contains("boom")
            }),
            "{failures:?}"
        );
    }

    #[test]
    fn parameters_measured_in_pixels_are_declared_so_proxy_previews_scale_them() {
        let registry = crate::ops::builtin_registry();
        let scaled = [
            ("blur_gauss", "radius"),
            ("blur_motion", "radius"),
            ("sharpen_unsharp", "radius"),
            ("denoise_median", "radius"),
            ("dilate", "radius"),
            ("glow", "radius"),
            ("drop_shadow", "dx"),
            ("drop_shadow", "blur"),
            ("add_text", "font"),
            ("add_text", "dx"),
            ("add_text", "outline"),
            ("watermark_image", "margin"),
            ("sel_grow_px", "radius"),
            ("sel_soften", "radius"),
            ("sel_border", "width"),
            ("point", "point"),
            ("rect", "rect"),
            ("color_at_point", "point"),
            ("color_box_avg_rect", "rect"),
            ("perspective", "top_left"),
            ("crop_px", "rect"),
            ("move_px", "dx"),
        ];
        for (id, key) in scaled {
            let spec = registry
                .spec(id)
                .unwrap_or_else(|| panic!("{id} is missing"));
            let param = spec
                .param_named(key)
                .unwrap_or_else(|| panic!("{id}.{key} is missing"));
            assert!(
                param.pixels,
                "{id}.{key} counts pixels and must be marked .pixels()"
            );
        }
        for id in ["sel_fill_holes", "sel_remove_specks"] {
            let spec = registry.spec(id).unwrap();
            assert!(
                spec.param_named("max").unwrap().pixel_area,
                "{id}.max counts pixels of area"
            );
        }
        for (id, key) in [("set_dpi", "x"), ("set_dpi", "y"), ("blur_gauss", "seed")] {
            if let Some(param) = registry
                .spec(id)
                .and_then(|spec| spec.param_named(key).cloned())
            {
                assert!(!param.pixels, "{id}.{key} does not scale with the image");
            }
        }
    }
}
