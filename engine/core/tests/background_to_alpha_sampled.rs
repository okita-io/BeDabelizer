//! Point -> Color from coordinate (point) -> Background to alpha: the background colour is
//! sampled from the image and fed to the operation by the set-colour behaviour.

use std::path::PathBuf;

use bedabelizer_core::params::Params;
use bedabelizer_core::pipeline::{SourceInfo, execute};
use bedabelizer_core::registry::Backends;
use bedabelizer_core::{Image, Settings, Stack, builtin_registry};
use serde_json::json;

fn run(stack: &Stack, image: Image) -> Image {
    let source = SourceInfo {
        path: PathBuf::from("a.png"),
        file_name: "a.png".to_owned(),
        stem: "a".to_owned(),
        format_name: "png".to_owned(),
        relative_dir: PathBuf::new(),
        index: 0,
    };
    execute(
        stack,
        &builtin_registry(),
        &Backends::native_only(),
        image,
        &source,
        &Settings::default(),
        Vec::new(),
        false,
        None,
    )
    .unwrap()
    .image
}

fn params(pairs: &[(&'static str, serde_json::Value)]) -> Params {
    let mut params = Params::new();
    for (key, value) in pairs {
        params.insert(*key, value.clone());
    }
    params
}

/// 8x8 of #f4f0f8 with a 4x4 dark blue square in the middle.
fn tinted() -> Image {
    let mut pixels = Vec::new();
    for y in 0..8 {
        for x in 0..8 {
            let inside = (2..6).contains(&x) && (2..6).contains(&y);
            pixels.extend(if inside {
                [0, 40, 120, 255]
            } else {
                [0xf4, 0xf0, 0xf8, 255]
            });
        }
    }
    Image::from_rgba8(8, 8, pixels).unwrap()
}

fn chain(point: [f64; 2], override_color: bool) -> Stack {
    let mut stack = Stack::new();
    stack.insert_below("point", params(&[("point", json!(point))]));
    stack.insert_below("color_at_input", Params::new());
    stack.insert_below(
        "background_to_alpha",
        params(&[("override_color", json!(override_color))]),
    );
    stack
}

#[test]
fn a_color_sampled_at_a_corner_becomes_the_transparent_background() {
    let stack = chain([0.0, 0.0], false);
    assert!(
        stack
            .alerts(&builtin_registry(), &Backends::native_only())
            .is_empty()
    );
    let out = run(&stack, tinted());
    assert_eq!(out.pixel(0, 0)[3], 0, "corner");
    assert_eq!(out.pixel(7, 7)[3], 0, "far corner");
    assert_eq!(out.pixel(3, 3), [0, 40, 120, 255], "subject is untouched");
}

#[test]
fn without_the_sampled_color_the_off_white_would_stay_visible() {
    // Override on: the line's own white is used, so #f4f0f8 is only almost removed.
    let out = run(&chain([0.0, 0.0], true), tinted());
    assert!(out.pixel(0, 0)[3] > 0);
}
