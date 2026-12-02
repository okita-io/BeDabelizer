//! The set color: a color a line above makes (Color preset, a sampled color) is used by the
//! operations below it that take a color.
//!
//! Every operation with a `color` or `background` setting gets two things automatically,
//! when it is added to the registry:
//!
//! - an optional `color` input, bound to the nearest color above, as Extend canvas already
//!   did, and
//! - an **Override set color** switch. With it on, the operation uses its own setting and
//!   ignores any color above.
//!
//! The setting stays the fallback, so an operation with no color above works as before.
//! Operations that already had a required color input (Select color range, Fill selected
//! and the white-point balance) use their setting too when there is none above.

use crate::error::Result;
use crate::params::{Param, ParamType};
use crate::pipeline::{Ctx, Operation};
use crate::registry::{OpSpec, Slot};
use crate::value::ValueKind;

/// The switch that makes an operation ignore the set color.
pub const OVERRIDE: &str = "override_color";

/// The settings a set color can fill in. Operations with several colors (a gradient's from
/// and to, a duotone's shadow and highlight) have no single one, so they are left alone.
pub(crate) const PRIMARY: [&str; 2] = ["color", "background"];

/// Whether `key` is the setting a set color stands in for.
pub(crate) fn is_primary(key: &str) -> bool {
    PRIMARY.contains(&key)
}

/// Add the color input and the override switch to a spec that has a primary color setting.
pub(crate) fn add_to(spec: &mut OpSpec) {
    let Some(at) = spec
        .params
        .iter()
        .position(|param| matches!(param.ty, ParamType::Color { .. }) && is_primary(param.key))
    else {
        return;
    };
    if !spec.inputs.iter().any(|slot| slot.name == "color") {
        spec.inputs.push(Slot::optional("color", ValueKind::Color));
    }
    if spec.param_named(OVERRIDE).is_none() {
        spec.params.insert(
            at + 1,
            Param::bool(OVERRIDE, false).label("Override set color").help(
                "Use this operation's own color, even when a Color preset or other color line above sets one.",
            ),
        );
    }
}

/// An operation with the set color added to its spec. Running it is the wrapped one's job.
pub(crate) struct SetColor {
    inner: Box<dyn Operation>,
}

impl SetColor {
    pub(crate) fn new(inner: Box<dyn Operation>) -> Self {
        Self { inner }
    }
}

impl Operation for SetColor {
    fn spec(&self) -> OpSpec {
        let mut spec = self.inner.spec();
        add_to(&mut spec);
        spec
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        self.inner.run(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancel::CancelToken;
    use crate::image::Image;
    use crate::ops::builtin_registry;
    use crate::params::Params;
    use crate::pipeline::{SourceInfo, execute};
    use crate::registry::Backends;
    use crate::settings::Settings;
    use crate::stack::Stack;
    use serde_json::json;
    use std::path::PathBuf;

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

    fn params(pairs: &[(&'static str, serde_json::Value)]) -> Params {
        let mut params = Params::new();
        for (key, value) in pairs {
            params.insert(*key, value.clone());
        }
        params
    }

    fn run(stack: &Stack, image: Image) -> Image {
        let registry = builtin_registry();
        let _ = CancelToken::new();
        execute(
            stack,
            &registry,
            &Backends::native_only(),
            image,
            &source(),
            &Settings::default(),
            Vec::new(),
            false,
            None,
        )
        .unwrap()
        .image
    }

    fn green() -> Image {
        Image::from_rgba8(2, 2, [0, 255, 0, 255].repeat(4)).unwrap()
    }

    #[test]
    fn every_operation_with_a_color_setting_has_the_input_and_the_switch() {
        let registry = builtin_registry();
        let mut checked = 0;
        for spec in registry.list(Backends::available()) {
            let has_primary = spec
                .params
                .iter()
                .any(|param| matches!(param.ty, ParamType::Color { .. }) && is_primary(param.key));
            let takes_color = spec
                .inputs
                .iter()
                .any(|slot| slot.name == "color" && slot.ty == ValueKind::Color);
            let switch = spec.param_named(OVERRIDE);
            if has_primary {
                checked += 1;
                assert!(takes_color, "{} takes no color from above", spec.id);
                let switch = switch.unwrap_or_else(|| panic!("{} has no switch", spec.id));
                assert!(matches!(switch.ty, ParamType::Bool { default: false }));
                assert_eq!(switch.label, "Override set color");
                let input = spec.inputs.iter().find(|slot| slot.name == "color");
                assert!(
                    !input.unwrap().required,
                    "{} fails without a color above",
                    spec.id
                );
            } else {
                assert!(switch.is_none(), "{} has a switch and no color", spec.id);
            }
        }
        assert!(checked >= 15, "only {checked} operations take a set color");
    }

    #[test]
    fn the_operations_that_needed_a_color_above_have_a_color_setting_now() {
        let registry = builtin_registry();
        for id in ["select_color_range", "fill_selected_color", "awb_point"] {
            let spec = registry.spec(id).unwrap();
            let color = spec.param_named("color").unwrap();
            assert!(matches!(color.ty, ParamType::Color { .. }), "{id}");
            let input = spec
                .inputs
                .iter()
                .find(|slot| slot.name == "color")
                .unwrap();
            assert!(!input.required, "{id} must work with no color above");
        }
    }

    #[test]
    fn a_color_above_fills_in_the_color_setting_and_the_switch_takes_it_back() {
        let build = |over: bool| {
            let mut stack = Stack::new();
            stack.insert_below("color_preset", params(&[("color", json!("#ff0000ff"))]));
            stack.insert_below(
                "colorize",
                params(&[
                    ("color", json!("#0000ffff")),
                    ("amount", json!(100.0)),
                    (OVERRIDE, json!(over)),
                ]),
            );
            stack
        };
        // The preset's red wins over the line's own blue.
        let set = run(&build(false), green());
        let [r, _, b, _] = set.pixel(0, 0);
        assert!(r > 200 && b < 60, "expected red, got {:?}", set.pixel(0, 0));
        // With Override set color on, the line's blue is used.
        let own = run(&build(true), green());
        let [r, _, b, _] = own.pixel(0, 0);
        assert!(
            b > 200 && r < 60,
            "expected blue, got {:?}",
            own.pixel(0, 0)
        );
    }

    #[test]
    fn with_no_color_above_the_operation_uses_its_own_setting() {
        let mut stack = Stack::new();
        stack.insert_below(
            "colorize",
            params(&[("color", json!("#0000ffff")), ("amount", json!(100.0))]),
        );
        let out = run(&stack, green());
        let [r, _, b, _] = out.pixel(0, 0);
        assert!(b > 200 && r < 60, "{:?}", out.pixel(0, 0));
        let registry = builtin_registry();
        assert!(stack.alerts(&registry, &Backends::native_only()).is_empty());
    }

    #[test]
    fn one_color_above_feeds_every_operation_that_shares_it() {
        // Neither Colorize nor Flatten alpha uses the color up, so both take the same red.
        let mut stack = Stack::new();
        stack.insert_below("color_preset", params(&[("color", json!("#ff0000ff"))]));
        stack.insert_below("colorize", params(&[("amount", json!(100.0))]));
        stack.insert_below("flatten_alpha", Params::new());
        let registry = builtin_registry();
        let from = |index: usize| {
            stack
                .resolved_inputs(&registry, index)
                .into_iter()
                .find(|(slot, _)| slot == "color")
                .and_then(|(_, producer)| producer)
        };
        assert_eq!(from(1), Some(0));
        assert_eq!(from(2), Some(0));
    }

    #[test]
    fn the_set_color_stays_set_after_a_selection_or_fill_uses_it() {
        let mut stack = Stack::new();
        stack.insert_below("color_preset", params(&[("color", json!("#ffffffff"))]));
        stack.insert_below("select_color_range", params(&[("tolerance", json!(5.0))]));
        stack.insert_below("extend_px", params(&[("left", json!(2))]));
        let registry = builtin_registry();
        let extend = stack.resolved_inputs(&registry, 2);
        assert!(
            extend
                .iter()
                .any(|(slot, from)| slot == "color" && *from == Some(0)),
            "{extend:?}"
        );
    }

    #[test]
    fn a_later_color_line_replaces_the_set_color_for_what_follows() {
        let mut stack = Stack::new();
        stack.insert_below("color_preset", params(&[("color", json!("#ff0000ff"))]));
        stack.insert_below("colorize", params(&[("amount", json!(100.0))]));
        stack.insert_below("color_preset", params(&[("color", json!("#0000ffff"))]));
        stack.insert_below("colorize", params(&[("amount", json!(100.0))]));
        let registry = builtin_registry();
        let from = |index: usize| {
            stack
                .resolved_inputs(&registry, index)
                .into_iter()
                .find(|(slot, _)| slot == "color")
                .and_then(|(_, producer)| producer)
        };
        assert_eq!(from(1), Some(0));
        assert_eq!(from(3), Some(2));
    }

    #[test]
    fn two_selections_in_a_row_share_the_color_above() {
        let mut stack = Stack::new();
        stack.insert_below("color_preset", params(&[("color", json!("#ff0000ff"))]));
        stack.insert_below("select_color_range", Params::new());
        stack.insert_below("select_color_range", Params::new());
        let registry = builtin_registry();
        for index in [1, 2] {
            let color = stack
                .resolved_inputs(&registry, index)
                .into_iter()
                .find(|(slot, _)| slot == "color")
                .and_then(|(_, producer)| producer);
            assert_eq!(color, Some(0), "line {index}");
        }
    }

    #[test]
    fn an_overriding_line_shows_no_source_and_the_lines_below_still_get_the_color() {
        let registry = builtin_registry();
        let mut stack = Stack::new();
        stack.insert_below("color_preset", params(&[("color", json!("#ffffffff"))]));
        stack.insert_below(
            "select_color_range",
            params(&[("color", json!("#00ff00ff")), (OVERRIDE, json!(true))]),
        );
        stack.insert_below("extend_px", params(&[("left", json!(2))]));
        // The line below still gets the set color.
        let extend = stack.resolved_inputs(&registry, 2);
        assert!(
            extend
                .iter()
                .any(|(slot, from)| slot == "color" && *from == Some(0)),
            "{extend:?}"
        );
        // And the overriding line itself shows no source.
        let select = stack.resolved_inputs(&registry, 1);
        assert!(
            select
                .iter()
                .filter(|(slot, _)| slot == "color")
                .all(|(_, from)| from.is_none())
        );
    }

    #[test]
    fn select_color_range_works_with_its_own_color_and_nothing_above() {
        let mut stack = Stack::new();
        stack.insert_below(
            "select_color_range",
            params(&[("color", json!("#00ff00ff")), ("tolerance", json!(0.0))]),
        );
        stack.insert_below("delete_selected", Params::new());
        let registry = builtin_registry();
        assert!(stack.alerts(&registry, &Backends::native_only()).is_empty());
        let out = run(&stack, green());
        assert_eq!(out.pixel(0, 0)[3], 0, "the green was deleted");
    }
}
