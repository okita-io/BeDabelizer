//! Layers behind the background, and the stack's alpha backdrop through undo, batch runs
//! and the Set format and Save lines.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::batch::{BatchRequest, run_batch};
use crate::image::Image;
use crate::io::{decode, encode};
use crate::ops::builtin_registry;
use crate::output::{FormatState, OutputFormat};
use crate::params::Params;
use crate::pipeline::{SourceInfo, execute};
use crate::registry::Backends;
use crate::settings::Settings;
use crate::stack::Stack;
use crate::value::Rgba;

fn params(pairs: &[(&'static str, serde_json::Value)]) -> Params {
    let mut params = Params::new();
    for (key, value) in pairs {
        params.insert(*key, value.clone());
    }
    params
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

fn run(stack: &Stack, image: Image) -> Image {
    execute(
        stack,
        &builtin_registry(),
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

/// 4x4: the left two columns transparent, the right two opaque green.
fn half_transparent() -> Image {
    let mut pixels = Vec::new();
    for _row in 0..4 {
        for col in 0..4 {
            pixels.extend_from_slice(if col < 2 {
                &[0, 0, 0, 0]
            } else {
                &[0, 255, 0, 255]
            });
        }
    }
    Image::from_rgba8(4, 4, pixels).unwrap()
}

/// Add a layer named `name`, fill all of `cols` of it with `color`, and leave it active.
fn painted_layer(stack: &mut Stack, name: &str, position: Option<&str>, color: &str, cols: u32) {
    let mut create = params(&[("name", json!(name))]);
    if let Some(position) = position {
        create.insert("position", json!(position));
    }
    stack.insert_below("create_layer", create);
    stack.insert_below(
        "rect",
        params(&[("rect", json!([0.0, 0.0, f64::from(cols), 4.0]))]),
    );
    stack.insert_below("select_rect", Params::new());
    stack.insert_below("color_preset", params(&[("color", json!(color))]));
    stack.insert_below("fill_selected_color", Params::new());
}

#[test]
fn a_layer_is_above_the_background_unless_it_is_made_behind_it() {
    let mut above = Stack::new();
    painted_layer(&mut above, "L", None, "#ff0000ff", 4);
    let out = run(&above, half_transparent());
    assert_eq!(out.pixel(0, 0), [255, 0, 0, 255], "red covers the hole");
    assert_eq!(out.pixel(3, 0), [255, 0, 0, 255], "and the green too");

    let mut behind = Stack::new();
    painted_layer(&mut behind, "L", Some("behind"), "#ff0000ff", 4);
    let out = run(&behind, half_transparent());
    assert_eq!(
        out.pixel(0, 0),
        [255, 0, 0, 255],
        "red shows through the transparent part"
    );
    assert_eq!(
        out.pixel(3, 0),
        [0, 255, 0, 255],
        "the opaque background stays on top"
    );
}

#[test]
fn layers_behind_stack_in_the_order_they_were_made_and_stay_under_the_background() {
    let mut stack = Stack::new();
    painted_layer(&mut stack, "first", Some("behind"), "#ff0000ff", 4);
    painted_layer(&mut stack, "second", Some("behind"), "#0000ffff", 1);
    painted_layer(&mut stack, "top", None, "#ffffffff", 0);
    let out = run(&stack, half_transparent());
    assert_eq!(
        out.pixel(0, 0),
        [0, 0, 255, 255],
        "the later one covers the earlier one"
    );
    assert_eq!(
        out.pixel(1, 0),
        [255, 0, 0, 255],
        "the earlier shows elsewhere"
    );
    assert_eq!(out.pixel(3, 0), [0, 255, 0, 255]);
}

#[test]
fn operations_edit_the_active_layer_behind_the_background_and_not_the_background() {
    let mut stack = Stack::new();
    painted_layer(&mut stack, "L", Some("behind"), "#ff0000ff", 4);
    stack.insert_below("invert_color", Params::new());
    let out = run(&stack, half_transparent());
    assert_eq!(
        out.pixel(0, 0),
        [0, 255, 255, 255],
        "the layer behind is inverted"
    );
    assert_eq!(
        out.pixel(3, 0),
        [0, 255, 0, 255],
        "the background is untouched"
    );
}

#[test]
fn a_stack_with_no_position_setting_still_makes_layers_above() {
    let json = r##"{"version": 1, "lines": [
        {"id": "a", "fn": "create_layer", "params": {"name": "Old"}, "enabled": true}
    ]}"##;
    let stack = Stack::from_json(json).unwrap();
    assert!(
        stack
            .alerts(&builtin_registry(), &Backends::native_only())
            .is_empty()
    );
}

#[test]
fn the_backdrop_is_always_opaque() {
    let mut stack = Stack::new();
    stack.set_alpha_backdrop(Some(Rgba::new(1, 2, 3, 128)));
    assert_eq!(stack.alpha_backdrop(), Some(Rgba::new(1, 2, 3, 255)));
    let loaded =
        Stack::from_json(r##"{"version": 1, "alpha_backdrop": "#01020380", "lines": []}"##)
            .unwrap();
    assert_eq!(loaded.alpha_backdrop(), Some(Rgba::new(1, 2, 3, 255)));
}

#[test]
fn setting_the_backdrop_can_be_undone_and_redone() {
    let mut stack = Stack::new();
    let red = Rgba::new(255, 0, 0, 255);
    let depth = stack.undo_depth();
    stack.set_alpha_backdrop(Some(red));
    assert_eq!(stack.undo_depth(), depth + 1);
    stack.set_alpha_backdrop(Some(red));
    assert_eq!(
        stack.undo_depth(),
        depth + 1,
        "the same value is not an edit"
    );
    assert!(stack.undo());
    assert_eq!(stack.alpha_backdrop(), None);
    assert!(stack.redo());
    assert_eq!(stack.alpha_backdrop(), Some(red));
    stack.set_alpha_backdrop(None);
    assert!(stack.undo());
    assert_eq!(stack.alpha_backdrop(), Some(red));
}

#[test]
fn undoing_a_new_or_loaded_stack_brings_the_backdrop_back() {
    let mut stack = Stack::new();
    stack.set_alpha_backdrop(Some(Rgba::new(9, 9, 9, 255)));
    stack.replace_with(Stack::new());
    assert_eq!(stack.alpha_backdrop(), None);
    assert!(stack.undo());
    assert_eq!(stack.alpha_backdrop(), Some(Rgba::new(9, 9, 9, 255)));
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-backdrop-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `lines` over one fully transparent PNG, with `backdrop` set on the stack, and give
/// the pixel the JPEG it wrote holds.
fn saved_jpeg_pixel(tag: &str, backdrop: Option<&str>, lines: serde_json::Value) -> [u8; 4] {
    let dir = Dir::new(tag);
    let clear = Image::from_rgba8(4, 4, vec![0; 64]).unwrap();
    let png = FormatState {
        format: OutputFormat::Png,
        quality: 80,
        lossless: false,
        background: Rgba::new(255, 255, 255, 255),
    };
    std::fs::write(dir.0.join("in/t.png"), encode(&clear, &png).unwrap()).unwrap();
    let mut file = json!({ "version": 1, "lines": lines });
    if let Some(backdrop) = backdrop {
        file["alpha_backdrop"] = json!(backdrop);
    }
    let stack = Stack::from_json(&file.to_string()).unwrap();
    let report = run_batch(&BatchRequest {
        stack,
        input: dir.0.join("in"),
        output: dir.0.join("out"),
        settings: Settings::default(),
        recursive: false,
        dry_run: false,
        allow_no_save: false,
        files: Vec::new(),
        beside_sources: false,
    })
    .unwrap();
    assert_eq!(report.written(), 1, "{report:?}");
    let written: &Path = &dir.0.join("out/t.jpg");
    let (image, _) = decode(written, &Settings::default()).unwrap();
    image.pixel(1, 1)
}

fn near(pixel: [u8; 4], want: [u8; 3]) {
    for channel in 0..3 {
        assert!(
            (i32::from(pixel[channel]) - i32::from(want[channel])).abs() <= 6,
            "pixel {pixel:?} is not near {want:?}"
        );
    }
}

fn jpeg_lines(extra: &[serde_json::Value]) -> serde_json::Value {
    let mut lines = extra.to_vec();
    lines.push(json!({"id": "f", "fn": "set_format", "params": {"format": "jpeg"}}));
    lines.push(json!({"id": "s", "fn": "save", "params": {"if_exists": "overwrite"}}));
    json!(lines)
}

#[test]
fn a_batch_flattens_a_jpeg_onto_the_stack_backdrop() {
    near(
        saved_jpeg_pixel("red", Some("#ff0000ff"), jpeg_lines(&[])),
        [255, 0, 0],
    );
    near(
        saved_jpeg_pixel("none", None, jpeg_lines(&[])),
        [255, 255, 255],
    );
    // A backdrop with alpha is flattened as the opaque color.
    near(
        saved_jpeg_pixel("half", Some("#ff000080"), jpeg_lines(&[])),
        [255, 0, 0],
    );
}

#[test]
fn a_set_format_background_a_color_above_and_override_each_beat_the_backdrop_in_order() {
    // A background typed on the Set format line wins over the stack backdrop.
    let typed = json!([
        {"id": "f", "fn": "set_format",
         "params": {"format": "jpeg", "background": "#0000ffff"}},
        {"id": "s", "fn": "save", "params": {"if_exists": "overwrite"}}
    ]);
    near(
        saved_jpeg_pixel("typed", Some("#ff0000ff"), typed),
        [0, 0, 255],
    );

    // A color set above wins over both.
    let above =
        jpeg_lines(&[json!({"id": "c", "fn": "color_preset", "params": {"color": "#00ff00ff"}})]);
    near(
        saved_jpeg_pixel("above", Some("#ff0000ff"), above),
        [0, 255, 0],
    );

    // With Override set color on, the line's own color is used and the set color is not.
    let overridden = json!([
        {"id": "c", "fn": "color_preset", "params": {"color": "#00ff00ff"}},
        {"id": "f", "fn": "set_format",
         "params": {"format": "jpeg", "background": "#0000ffff", "override_color": true}},
        {"id": "s", "fn": "save", "params": {"if_exists": "overwrite"}}
    ]);
    near(
        saved_jpeg_pixel("override", Some("#ff0000ff"), overridden),
        [0, 0, 255],
    );
}
