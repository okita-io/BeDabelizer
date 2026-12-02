//! Behavior checks against the rules in SPEC section 6. Each test builds a tiny image,
//! runs real operations through the executor, and compares the pixels with a result worked
//! out by hand. They exist to catch an operation that passes its own tests but breaks the
//! documented rule.

use serde_json::{Value, json};

use crate::image::Image;
use crate::ops::builtin_registry;
use crate::pipeline::{SourceInfo, execute};
use crate::registry::Backends;
use crate::settings::Settings;
use crate::stack::Stack;

fn source() -> SourceInfo {
    SourceInfo {
        path: std::path::PathBuf::from("a.png"),
        file_name: "a.png".to_owned(),
        stem: "a".to_owned(),
        format_name: "png".to_owned(),
        relative_dir: std::path::PathBuf::new(),
        index: 0,
    }
}

/// Run `lines` (each `[fn, params]`) on `image`. Panics with the engine message on error.
fn run(image: &Image, lines: &[(&str, Value)]) -> Image {
    run_with(image, lines, &Settings::default()).0
}

fn run_with(
    image: &Image,
    lines: &[(&str, Value)],
    settings: &Settings,
) -> (Image, Option<String>) {
    let lines: Vec<Value> = lines
        .iter()
        .enumerate()
        .map(|(index, (func, params))| json!({ "id": format!("l{index}"), "fn": func, "params": params }))
        .collect();
    let stack = Stack::from_json(&json!({ "version": 1, "lines": lines }).to_string()).unwrap();
    let registry = builtin_registry();
    let alerts = stack.alerts(&registry, &Backends::native_only());
    assert!(alerts.is_empty(), "alerts: {alerts:?}");
    let result = execute(
        &stack,
        &registry,
        &Backends::native_only(),
        image.clone(),
        &source(),
        settings,
        Vec::new(),
        false,
        None,
    )
    .unwrap_or_else(|err| panic!("{} {}", err.code.as_str(), err.message));
    (result.image, result.skipped)
}

fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Image {
    Image::from_rgba8(width, height, rgba.repeat((width * height) as usize)).unwrap()
}

/// Red channel carries the column, green the row, so any move or crop is visible.
fn grid(width: u32, height: u32) -> Image {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.extend([x as u8 * 10, y as u8 * 10, 7, 255]);
        }
    }
    Image::from_rgba8(width, height, pixels).unwrap()
}

#[test]
fn scale_from_anchor_keeps_the_canvas_and_the_anchor_fixed() {
    let image = grid(6, 6);
    let bigger = run(&image, &[("scale_c", json!({ "percent": 200 }))]);
    assert_eq!(
        (bigger.width(), bigger.height()),
        (6, 6),
        "canvas unchanged"
    );
    let smaller = run(&image, &[("scale_c", json!({ "percent": 50 }))]);
    assert_eq!((smaller.width(), smaller.height()), (6, 6));
    assert_eq!(smaller.pixel(0, 0)[3], 0, "uncovered margin is transparent");
    assert_eq!(smaller.pixel(5, 5)[3], 0);
    assert_eq!(smaller.pixel(3, 3)[3], 255, "the middle is still covered");
    let same = run(&image, &[("scale_c", json!({ "percent": 100 }))]);
    assert_eq!(
        same.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "100 percent is identity"
    );

    let corner = run(&image, &[("scale_tl", json!({ "percent": 50 }))]);
    assert_eq!(
        corner.pixel(0, 0),
        image.pixel(0, 0),
        "the top-left anchor stays put"
    );
    assert_eq!(corner.pixel(5, 5)[3], 0);
}

#[test]
fn aspect_crop_takes_the_largest_box_of_the_ratio_at_the_anchor() {
    let image = grid(8, 4);
    let centered = run(
        &image,
        &[("crop_aspect", json!({ "ratio_w": 1, "ratio_h": 1 }))],
    );
    assert_eq!((centered.width(), centered.height()), (4, 4));
    assert_eq!(centered.pixel(0, 0)[0], 20, "starts at column 2");
    let left = run(
        &image,
        &[(
            "crop_aspect",
            json!({ "ratio_w": 1, "ratio_h": 1, "anchor": "left" }),
        )],
    );
    assert_eq!(left.pixel(0, 0)[0], 0);
    let right = run(
        &image,
        &[(
            "crop_aspect",
            json!({ "ratio_w": 1, "ratio_h": 1, "anchor": "right" }),
        )],
    );
    assert_eq!(right.pixel(0, 0)[0], 40);
    let wide = run(
        &image,
        &[("crop_aspect", json!({ "ratio_w": 4, "ratio_h": 1 }))],
    );
    assert_eq!(
        (wide.width(), wide.height()),
        (8, 2),
        "4:1 of 8x4 is the full width"
    );
}

#[test]
fn rotation_sizes_follow_the_bounding_box_and_quarter_turns_are_exact() {
    let image = grid(4, 2);
    let turned = run(&image, &[("rot_any_expand", json!({ "angle": 90 }))]);
    assert_eq!((turned.width(), turned.height()), (2, 4));
    let diagonal = run(
        &solid(10, 10, [9, 9, 9, 255]),
        &[("rot_any_expand", json!({ "angle": 45 }))],
    );
    assert!(
        (14..=15).contains(&diagonal.width()) && diagonal.width() == diagonal.height(),
        "10x10 turned 45 degrees needs about 14.1: {}x{}",
        diagonal.width(),
        diagonal.height()
    );
    let kept = run(&image, &[("rot_any_keep", json!({ "angle": 30 }))]);
    assert_eq!((kept.width(), kept.height()), (4, 2));
    let zero = run(&image, &[("rot_any_expand", json!({ "angle": 0 }))]);
    assert_eq!(
        zero.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "0 degrees is identity"
    );
    let four = run(
        &image,
        &[
            ("rot_90cw", json!({})),
            ("rot_90cw", json!({})),
            ("rot_90cw", json!({})),
            ("rot_90cw", json!({})),
        ],
    );
    assert_eq!(
        four.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "four quarter turns return the image"
    );
    let cw = run(&image, &[("rot_90cw", json!({}))]);
    assert_eq!(
        cw.pixel(1, 0),
        image.pixel(0, 0),
        "the top-left pixel moves to the top-right"
    );
    let ccw = run(&image, &[("rot_90ccw", json!({}))]);
    assert_eq!(
        ccw.pixel(0, 3),
        image.pixel(0, 0),
        "the top-left pixel moves to the bottom-left"
    );
}

#[test]
fn move_shifts_content_and_leaves_transparent_space() {
    let image = grid(4, 2);
    let moved = run(&image, &[("move_px", json!({ "dx": 1, "dy": 0 }))]);
    assert_eq!(moved.pixel(1, 0), image.pixel(0, 0));
    assert_eq!(moved.pixel(0, 0)[3], 0);
    let left = run(&image, &[("move_px", json!({ "dx": -1, "dy": 0 }))]);
    assert_eq!(left.pixel(0, 0), image.pixel(1, 0));
    assert_eq!(left.pixel(3, 0)[3], 0);
    let still = run(&image, &[("move_px", json!({ "dx": 0, "dy": 0 }))]);
    assert_eq!(still.to_rgba8_vec(), image.to_rgba8_vec());
}

#[test]
fn trim_removes_a_uniform_border_and_survives_a_uniform_image() {
    let mut pixels = solid(6, 6, [200, 200, 200, 255]).to_rgba8_vec();
    for (x, y) in [(2, 2), (3, 2), (2, 3), (3, 3)] {
        let at = (y * 6 + x) * 4;
        pixels[at..at + 4].copy_from_slice(&[1, 2, 3, 255]);
    }
    let image = Image::from_rgba8(6, 6, pixels).unwrap();
    let trimmed = run(&image, &[("trim_uniform", json!({ "tolerance": 0 }))]);
    assert_eq!((trimmed.width(), trimmed.height()), (2, 2));
    let flat = run(&solid(5, 5, [9, 9, 9, 255]), &[("trim_uniform", json!({}))]);
    assert_eq!(
        (flat.width(), flat.height()),
        (1, 1),
        "a flat image trims to one pixel, not an error"
    );
    let clear = run(&solid(5, 5, [9, 9, 9, 0]), &[("trim_alpha", json!({}))]);
    assert_eq!((clear.width(), clear.height()), (1, 1));
}

#[test]
fn extend_mirror_tile_and_round_have_the_documented_sizes() {
    let image = grid(3, 2);
    let wider = run(
        &image,
        &[(
            "extend_px",
            json!({ "left": 2, "right": 1, "top": 0, "bottom": 3 }),
        )],
    );
    assert_eq!((wider.width(), wider.height()), (6, 5));
    assert_eq!(
        wider.pixel(2, 0),
        image.pixel(0, 0),
        "the original sits at the offset"
    );
    let flat = run(&image, &[("extend_px", json!({}))]);
    assert_eq!(
        flat.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "extending by nothing changes nothing"
    );
    let mirrored = run(&image, &[("mirror_lr", json!({}))]);
    for y in 0..mirrored.height() {
        for x in 0..mirrored.width() {
            assert_eq!(
                mirrored.pixel(x, y),
                mirrored.pixel(mirrored.width() - 1 - x, y),
                "symmetric at {x},{y}"
            );
        }
    }
    let tiled = run(&image, &[("tile", json!({ "columns": 3, "rows": 2 }))]);
    assert_eq!((tiled.width(), tiled.height()), (9, 4));
    assert_eq!(tiled.pixel(3, 2), image.pixel(0, 0));
    let round = run(
        &solid(10, 10, [5, 5, 5, 255]),
        &[("round_px", json!({ "radius": 4 }))],
    );
    assert_eq!(round.pixel(0, 0)[3], 0, "the corner is cut");
    assert_eq!(round.pixel(5, 5)[3], 255, "the middle is untouched");
    let none = run(
        &solid(10, 10, [5, 5, 5, 255]),
        &[("round_px", json!({ "radius": 0 }))],
    );
    assert_eq!(none.pixel(0, 0)[3], 255, "radius 0 is unchanged");
    let huge = run(
        &solid(10, 10, [5, 5, 5, 255]),
        &[("round_px", json!({ "radius": 500 }))],
    );
    assert_eq!(
        huge.pixel(5, 5)[3],
        255,
        "a radius past half the side is clamped, not an error"
    );
}

#[test]
fn box_average_is_taken_in_linear_light() {
    // Half black, half white. The mean in linear light is 0.5, which is 188 in sRGB.
    let mut pixels = Vec::new();
    for _ in 0..2 {
        pixels.extend([0, 0, 0, 255, 255, 255, 255, 255]);
    }
    let image = Image::from_rgba8(2, 2, pixels).unwrap();
    let filled = run(
        &image,
        &[
            ("rect", json!({ "rect": [0, 0, 2, 2] })),
            ("select_rect", json!({})),
            ("color_box_avg_rect", json!({ "rect": [0, 0, 2, 2] })),
            ("fill_selected_color", json!({})),
        ],
    );
    let [r, g, b, a] = filled.pixel(0, 0);
    assert!(
        (187..=189).contains(&r) && r == g && g == b && a == 255,
        "got {r},{g},{b},{a}"
    );
}

#[test]
fn a_color_range_of_zero_selects_only_exact_matches_and_grow_makes_a_disc() {
    let mut pixels = solid(9, 9, [0, 0, 255, 255]).to_rgba8_vec();
    let centre = (4 * 9 + 4) * 4;
    pixels[centre..centre + 4].copy_from_slice(&[255, 0, 0, 255]);
    let image = Image::from_rgba8(9, 9, pixels).unwrap();
    let cleared = run(
        &image,
        &[
            ("color_preset", json!({ "color": "#ff0000" })),
            ("select_color_range", json!({ "tolerance": 0 })),
            ("delete_selected", json!({})),
        ],
    );
    let transparent = (0..9)
        .flat_map(|y| (0..9).map(move |x| (x, y)))
        .filter(|&(x, y)| cleared.pixel(x, y)[3] == 0)
        .count();
    assert_eq!(transparent, 1, "only the red pixel is selected");

    let grown = run(
        &image,
        &[
            ("color_preset", json!({ "color": "#ff0000" })),
            ("select_color_range", json!({ "tolerance": 0 })),
            ("sel_grow_px", json!({ "radius": 2 })),
            ("delete_selected", json!({})),
        ],
    );
    let mut count = 0;
    for y in 0..9i32 {
        for x in 0..9i32 {
            let inside = (x - 4).pow(2) + (y - 4).pow(2) <= 4;
            let gone = grown.pixel(x as u32, y as u32)[3] == 0;
            assert_eq!(gone, inside, "pixel {x},{y}");
            count += usize::from(gone);
        }
    }
    assert_eq!(count, 13, "a radius-2 disc is 13 pixels");
}

#[test]
fn softening_then_sharpening_returns_the_edge_to_within_a_pixel() {
    let image = solid(16, 4, [10, 10, 10, 255]);
    let result = run(
        &image,
        &[
            ("rect", json!({ "rect": [0, 0, 8, 4] })),
            ("select_rect", json!({})),
            ("sel_soften", json!({ "radius": 2 })),
            ("sel_sharpen", json!({ "threshold": 128 })),
            ("delete_selected", json!({})),
        ],
    );
    for y in 0..4 {
        for x in 0..16 {
            let alpha = result.pixel(x, y)[3];
            if x <= 6 {
                assert_eq!(alpha, 0, "column {x} should still be selected");
            }
            if x >= 9 {
                assert_eq!(alpha, 255, "column {x} should still be clear");
            }
        }
    }
}

#[test]
fn a_half_selected_fill_blends_halfway() {
    let image = solid(4, 1, [0, 0, 0, 255]);
    let result = run(
        &image,
        &[
            ("rect", json!({ "rect": [0, 0, 4, 1] })),
            ("select_rect", json!({})),
            ("sel_opacity", json!({ "opacity": 50 })),
            ("color_preset", json!({ "color": "#ffffff" })),
            ("fill_selected_color", json!({})),
        ],
    );
    let [r, ..] = result.pixel(1, 0);
    assert!(
        (126..=129).contains(&r),
        "half of 255 is about 127, got {r}"
    );
}

#[test]
fn skip_rules_decide_at_the_boundary_and_stop_the_lines_after_them() {
    let image = solid(100, 10, [1, 2, 3, 255]);
    let marker = [("invert_color", json!({}))];
    let at_limit = run_with(
        &image,
        &[("skip_wider", json!({ "pixels": 100 })), marker[0].clone()],
        &Settings::default(),
    );
    assert_eq!(at_limit.1, None, "100 is not wider than 100");
    assert_eq!(
        at_limit.0.pixel(0, 0),
        [254, 253, 252, 255],
        "the line after ran"
    );
    let over = run_with(
        &solid(101, 10, [1, 2, 3, 255]),
        &[("skip_wider", json!({ "pixels": 100 })), marker[0].clone()],
        &Settings::default(),
    );
    assert!(over.1.is_some(), "101 is wider than 100");
    assert_eq!(
        over.0.pixel(0, 0),
        [1, 2, 3, 255],
        "nothing after the rule ran"
    );
    let landscape = run_with(
        &image,
        &[("skip_landscape", json!({}))],
        &Settings::default(),
    );
    assert!(landscape.1.is_some());
    let square = run_with(
        &solid(5, 5, [0, 0, 0, 255]),
        &[("skip_square", json!({}))],
        &Settings::default(),
    );
    assert!(square.1.is_some());
}

#[test]
fn color_tools_keep_their_identities() {
    let image = grid(5, 5);
    for func in ["invert_all", "swap_channels"] {
        let params = if func == "swap_channels" {
            json!({ "order": "bgr" })
        } else {
            json!({})
        };
        let twice = run(&image, &[(func, params.clone()), (func, params)]);
        assert_eq!(
            twice.to_rgba8_vec(),
            image.to_rgba8_vec(),
            "{func} twice is identity"
        );
    }
    let invert = run(
        &solid(1, 1, [10, 20, 30, 77]),
        &[("invert_color", json!({}))],
    );
    assert_eq!(
        invert.pixel(0, 0),
        [245, 235, 225, 77],
        "invert color leaves alpha alone"
    );
    let post = run(&image, &[("posterize", json!({ "levels": 256 }))]);
    assert_eq!(
        post.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "256 levels is identity"
    );
    let flat_gray = solid(2, 2, [90, 90, 90, 255]);
    let gray = run(&flat_gray, &[("gray_luma", json!({}))]);
    let [r, g, b, _] = gray.pixel(0, 0);
    assert!(
        (89..=91).contains(&r) && r == g && g == b,
        "a gray image stays gray: {r},{g},{b}"
    );
    let desat = run(
        &solid(1, 1, [200, 50, 20, 255]),
        &[("saturation", json!({ "amount": 0 }))],
    );
    let [r, g, b, _] = desat.pixel(0, 0);
    assert!(
        r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1,
        "saturation 0 is gray: {r},{g},{b}"
    );
    let hard = run(&grid(6, 6), &[("threshold", json!({ "level": 100 }))]);
    let mut values: Vec<u8> = hard.to_rgba8_vec().chunks(4).map(|px| px[0]).collect();
    values.sort_unstable();
    values.dedup();
    assert!(
        values.len() <= 2,
        "a threshold gives two levels: {values:?}"
    );
    let same = run(
        &image,
        &[("exposure", json!({ "stops": 0 })), ("gamma", json!({}))],
    );
    assert_eq!(
        same.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "neutral settings change nothing"
    );
}

#[test]
fn filters_leave_flat_images_flat_and_radius_zero_alone() {
    let flat = solid(7, 7, [40, 80, 120, 255]);
    for (func, params) in [
        ("blur_gauss", json!({ "radius": 3 })),
        ("blur_box", json!({ "radius": 2 })),
        ("sharpen_unsharp", json!({ "radius": 2, "amount": 1.5 })),
        ("denoise_median", json!({ "radius": 2 })),
    ] {
        let out = run(&flat, &[(func, params)]);
        assert_eq!(
            out.to_rgba8_vec(),
            flat.to_rgba8_vec(),
            "{func} on a flat image"
        );
    }
    let image = grid(7, 7);
    let unchanged = run(&image, &[("blur_gauss", json!({ "radius": 0 }))]);
    assert_eq!(
        unchanged.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "radius 0 is unchanged"
    );
}

#[test]
fn blur_does_not_pull_the_color_of_transparent_pixels_into_the_edge() {
    // Opaque red on the left, fully transparent black on the right. After a blur the pixels
    // that still have some opacity must still be red, not darkened toward black.
    let mut pixels = Vec::new();
    for _ in 0..4 {
        for x in 0..8 {
            if x < 4 {
                pixels.extend([255, 0, 0, 255]);
            } else {
                pixels.extend([0, 0, 0, 0]);
            }
        }
    }
    let image = Image::from_rgba8(8, 4, pixels).unwrap();
    let blurred = run(&image, &[("blur_gauss", json!({ "radius": 2 }))]);
    let mut checked = 0;
    for x in 0..8 {
        let [r, g, b, a] = blurred.pixel(x, 1);
        if a > 20 {
            checked += 1;
            assert!(
                r >= 245 && g <= 10 && b <= 10,
                "pixel {x} is {r},{g},{b},{a}: black bled in"
            );
        }
    }
    assert!(checked >= 4);
}

#[test]
fn seeded_noise_repeats_and_zero_amount_is_unchanged() {
    let image = grid(6, 6);
    let a = run(
        &image,
        &[("noise_gauss", json!({ "amount": 20, "seed": 5 }))],
    );
    let b = run(
        &image,
        &[("noise_gauss", json!({ "amount": 20, "seed": 5 }))],
    );
    let c = run(
        &image,
        &[("noise_gauss", json!({ "amount": 20, "seed": 6 }))],
    );
    assert_eq!(a.to_rgba8_vec(), b.to_rgba8_vec(), "same seed, same noise");
    assert_ne!(
        a.to_rgba8_vec(),
        c.to_rgba8_vec(),
        "another seed gives other noise"
    );
    let none = run(
        &image,
        &[("noise_gauss", json!({ "amount": 0, "seed": 5 }))],
    );
    assert_eq!(none.to_rgba8_vec(), image.to_rgba8_vec());
}

#[test]
fn operations_that_only_move_pixels_keep_sixteen_bit_depth() {
    let deep =
        Image::from_rgba16(2, 1, vec![100, 200, 300, 65535, 40000, 50000, 60000, 65535]).unwrap();
    for (func, params) in [
        ("flip_h", json!({})),
        ("flip_v", json!({})),
        ("rot_180", json!({})),
    ] {
        let out = run(&deep, &[(func, params)]);
        assert!(out.is_rgba16(), "{func} dropped the 16-bit depth");
    }
}

#[test]
fn the_alert_rules_cover_every_operation_that_changes_the_canvas() {
    let registry = builtin_registry();
    for spec in registry.list(Backends::native_only()) {
        let id = spec.id;
        let prefixes = [
            "rot_",
            "flip_",
            "move_px",
            "move_pct",
            "extend_",
            "mirror_",
            "tile",
            "shear_",
            "perspective",
            "scale_",
            "trim_",
            "round_",
            "crop_",
            "resize_",
        ];
        let moves_pixels = prefixes.iter().any(|prefix| id.starts_with(prefix));
        if moves_pixels && id != "crop_rect" {
            assert!(
                spec.changes_geometry,
                "{id} changes the picture's layout but is not marked changes_geometry"
            );
        }
    }
}

/// A proxy preview must look like the full render shrunk. Each case uses a pixel parameter
/// that has to scale with the proxy, so a missing `.pixels()` shows up as a large difference.
#[test]
fn proxy_previews_match_the_full_render_for_operations_with_pixel_parameters() {
    use crate::cancel::CancelToken;
    use crate::preview::{PreviewCache, Quality, render};

    // A picture with detail at every scale: diagonal bands plus a bright square.
    let (width, height) = (400u32, 300u32);
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let band = (((x + y) / 20) % 2) as u8 * 120;
            let square = (150..230).contains(&x) && (100..190).contains(&y);
            let v = if square { 250 } else { 40 + band };
            pixels.extend([v, v / 2 + 30, 255 - v, 255]);
        }
    }
    let image = Image::from_rgba8(width, height, pixels).unwrap();
    let dir = std::env::temp_dir().join(format!("bd-verify-proxy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("src.png");
    let state = crate::output::FormatState {
        format: crate::output::OutputFormat::Png,
        quality: 90,
        lossless: false,
        background: crate::value::Rgba::new(255, 255, 255, 255),
    };
    std::fs::write(&path, crate::io::encode(&image, &state).unwrap()).unwrap();

    let cases: Vec<(&str, Value)> = vec![
        ("blur_gauss", json!({ "radius": 8 })),
        ("blur_box", json!({ "radius": 6 })),
        ("sharpen_unsharp", json!({ "radius": 4, "amount": 1.5 })),
        ("denoise_median", json!({ "radius": 4 })),
        ("dilate", json!({ "radius": 8 })),
        ("pixelate", json!({ "block": 16 })),
        ("move_px", json!({ "dx": 40, "dy": -24 })),
        (
            "extend_px",
            json!({ "left": 40, "right": 0, "top": 20, "bottom": 0 }),
        ),
        ("border_px", json!({ "width": 24 })),
        ("round_px", json!({ "radius": 60 })),
        ("crop_px", json!({ "rect": [40, 20, 280, 200] })),
        ("resize_px", json!({ "width": 200, "height": 100 })),
        (
            "canvas_size",
            json!({ "width": 320, "height": 340, "anchor": "top_right" }),
        ),
    ];
    let settings = Settings {
        proxy_long_edge: 100,
        ..Settings::default()
    };
    for (func, params) in cases {
        let stack = Stack::from_json(
            &json!({ "version": 1, "lines": [{ "id": "a", "fn": func, "params": params }] })
                .to_string(),
        )
        .unwrap();
        let go = |quality| {
            render(
                &mut PreviewCache::new(256 << 20),
                &stack,
                &builtin_registry(),
                &Backends::native_only(),
                &settings,
                &path,
                Some(0),
                quality,
                &CancelToken::new(),
            )
            .unwrap_or_else(|err| panic!("{func}: {} {}", err.code.as_str(), err.message))
        };
        let full = go(Quality::Full);
        let proxy = go(Quality::Proxy);
        assert!(proxy.scale < 1.0, "{func}: expected a reduced render");
        let reference =
            crate::ops::fit_long_edge(&full.image, proxy.image.width().max(proxy.image.height()))
                .unwrap();
        assert!(
            reference.width().abs_diff(proxy.image.width()) <= 2
                && reference.height().abs_diff(proxy.image.height()) <= 2,
            "{func}: proxy is {}x{} but the shrunk full render is {}x{}",
            proxy.image.width(),
            proxy.image.height(),
            reference.width(),
            reference.height()
        );
        if (reference.width(), reference.height()) != (proxy.image.width(), proxy.image.height()) {
            continue;
        }
        let (a, b) = (reference.to_rgba8_vec(), proxy.image.to_rgba8_vec());
        let total: u64 = a
            .iter()
            .zip(&b)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum();
        let mean = total as f64 / a.len() as f64;
        assert!(
            mean < 9.0,
            "{func}: the proxy differs from the shrunk full render by {mean:.1} levels"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_slanted_shear_adds_only_the_rows_it_needs() {
    let image = solid(4, 11, [9, 9, 9, 255]);
    let sheared = run(&image, &[("shear_h", json!({ "factor": 0.1 }))]);
    assert_eq!(
        sheared.width(),
        5,
        "ten row steps of 0.1 shift by one pixel, not two"
    );
}

/// EXIF blocks come from files we do not control. Truncated, looping or wild offsets must give
/// an answer or nothing, never a panic or a hang.
#[test]
fn malformed_exif_never_panics() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let valid = crate::exif::with_text(None, "ImageDescription", "hello world").unwrap();
    let mut blobs: Vec<Vec<u8>> = (0..valid.len()).map(|cut| valid[..cut].to_vec()).collect();
    for _ in 0..3000 {
        let length = (next() % 120) as usize;
        let mut blob: Vec<u8> = (0..length).map(|_| next() as u8).collect();
        if blob.len() >= 4 && next() % 2 == 0 {
            blob[..4].copy_from_slice(if next() % 2 == 0 { b"MM\0*" } else { b"II*\0" });
        }
        blobs.push(blob);
    }
    for _ in 0..3000 {
        // Flip a few bytes of a valid block, which reaches deeper than random noise does.
        let mut blob = valid.clone();
        for _ in 0..3 {
            let at = (next() as usize) % blob.len();
            blob[at] = next() as u8;
        }
        blobs.push(blob);
    }
    for blob in &blobs {
        let _ = crate::exif::text(blob, "ImageDescription");
        let _ = crate::exif::text(blob, "DateTimeOriginal");
        let _ = crate::exif::dpi(blob);
        let _ = crate::exif::strip_gps(blob);
        let _ = crate::exif::with_text(Some(blob), "ImageDescription", "x");
        let _ = crate::exif::with_dpi(blob, 300, 300);
        let _ = ::image::metadata::Orientation::from_exif_chunk(blob);
    }
}

/// An operation that grows the canvas must check the pixel cap before it allocates. With a tiny
/// cap each of these would otherwise ask for gigabytes.
#[test]
fn operations_that_grow_the_canvas_respect_the_pixel_cap() {
    let image = solid(50, 50, [9, 9, 9, 255]);
    let settings = Settings {
        max_pixels: 10_000,
        ..Settings::default()
    };
    let cases: Vec<(&str, Value)> = vec![
        ("tile", json!({ "columns": 1000, "rows": 1000 })),
        (
            "extend_px",
            json!({ "left": 100_000, "right": 100_000, "top": 100_000, "bottom": 100_000 }),
        ),
        (
            "extend_pct",
            json!({ "left": 10000, "right": 10000, "top": 10000, "bottom": 10000 }),
        ),
        (
            "extend_size",
            json!({ "width": 100_000, "height": 100_000 }),
        ),
        ("border_px", json!({ "width": 100_000 })),
        ("border_pct", json!({ "width": 10000 })),
        ("frame", json!({ "width": 100_000, "height": 100_000 })),
        ("shear_h", json!({ "factor": 10 })),
        ("resize_px", json!({ "width": 100_000, "height": 100_000 })),
        ("resize_pct", json!({ "percent": 1000 })),
    ];
    for (func, params) in cases {
        let stack = Stack::from_json(
            &json!({ "version": 1, "lines": [{ "id": "a", "fn": func, "params": params }] })
                .to_string(),
        )
        .unwrap();
        let registry = builtin_registry();
        if !stack.alerts(&registry, &Backends::native_only()).is_empty() {
            continue; // the parameter range already refuses it
        }
        let result = execute(
            &stack,
            &registry,
            &Backends::native_only(),
            image.clone(),
            &source(),
            &settings,
            Vec::new(),
            false,
            None,
        );
        match result {
            Err(err) => assert_eq!(
                err.code,
                crate::error::ErrorCode::TooLarge,
                "{func}: {}",
                err.message
            ),
            Ok(done) => assert!(
                u64::from(done.image.width()) * u64::from(done.image.height()) <= 10_000,
                "{func} produced {}x{}",
                done.image.width(),
                done.image.height()
            ),
        }
    }
}

#[test]
fn a_shadow_that_does_not_expand_does_not_make_masks_stale_but_one_that_does_does() {
    let build = |expand: bool| {
        Stack::from_json(
            &json!({ "version": 1, "lines": [
                { "id": "r", "fn": "rect", "params": { "rect": [0, 0, 2, 2] } },
                { "id": "s", "fn": "select_rect" },
                { "id": "d", "fn": "drop_shadow", "params": { "expand": expand, "opacity": 50 } },
                { "id": "x", "fn": "delete_selected" },
            ] })
            .to_string(),
        )
        .unwrap()
    };
    let registry = builtin_registry();
    let calm = build(false).alerts(&registry, &Backends::native_only());
    assert!(calm.is_empty(), "no canvas change, no stale mask: {calm:?}");
    let grown = build(true).alerts(&registry, &Backends::native_only());
    assert_eq!(grown.len(), 1, "{grown:?}");
    assert_eq!(grown[0].code.as_str(), "E_MASK_STALE");
}

#[test]
fn a_mask_used_up_by_a_delete_does_not_limit_the_color_tool_after_it() {
    let image = solid(4, 1, [10, 10, 10, 255]);
    let out = run(
        &image,
        &[
            ("rect", json!({ "rect": [0, 0, 2, 1] })),
            ("select_rect", json!({})),
            ("delete_selected", json!({})),
            ("invert_all", json!({})),
        ],
    );
    assert_eq!(
        out.pixel(3, 0),
        [245, 245, 245, 0],
        "the unselected pixels were inverted too"
    );
    assert_eq!(
        out.pixel(0, 0),
        [245, 245, 245, 255],
        "the deleted pixels were inverted as well"
    );

    // Before anything uses the mask up, a color tool still honours it.
    let limited = run(
        &image,
        &[
            ("rect", json!({ "rect": [0, 0, 2, 1] })),
            ("select_rect", json!({})),
            ("invert_color", json!({})),
        ],
    );
    assert_eq!(limited.pixel(0, 0), [245, 245, 245, 255]);
    assert_eq!(
        limited.pixel(3, 0),
        [10, 10, 10, 255],
        "outside the selection is untouched"
    );
}

#[test]
fn a_set_color_is_not_used_up_by_a_selection_and_override_takes_it_back() {
    let image = solid(4, 4, [200, 200, 200, 255]);
    let clear = json!({ "left": 2, "background": "#00000000" });
    // The set color stays set after the selection used it, so it fills the new area too.
    let out = run(
        &image,
        &[
            ("color_preset", json!({ "color": "white" })),
            ("select_color_range", json!({})),
            ("extend_px", clear.clone()),
        ],
    );
    assert_eq!(out.pixel(0, 0), [255, 255, 255, 255]);
    // With Override set color on, the Extend fill keeps its own transparent color.
    let out = run(
        &image,
        &[
            ("color_preset", json!({ "color": "white" })),
            ("select_color_range", json!({})),
            (
                "extend_px",
                json!({ "left": 2, "background": "#00000000", "override_color": true }),
            ),
        ],
    );
    assert_eq!(out.pixel(0, 0), [0, 0, 0, 0]);
    // A color made right above the extend, for it, still fills the new area.
    let out = run(
        &image,
        &[
            ("color_preset", json!({ "color": "#ff0000" })),
            ("extend_px", clear),
        ],
    );
    assert_eq!(out.pixel(0, 0), [255, 0, 0, 255]);
}

#[test]
fn resize_canvas_grows_and_shrinks_around_the_anchor_without_scaling() {
    let image = grid(4, 2);
    let center = run(
        &image,
        &[("canvas_size", json!({ "width": 8, "height": 4 }))],
    );
    assert_eq!((center.width(), center.height()), (8, 4));
    assert_eq!(
        center.pixel(2, 1),
        image.pixel(0, 0),
        "centred: 2 columns and 1 row of space before"
    );
    assert_eq!(
        center.pixel(0, 0)[3],
        0,
        "the new area takes the fill, transparent by default"
    );

    let corner = run(
        &image,
        &[(
            "canvas_size",
            json!({ "width": 6, "height": 3, "anchor": "bottom_right" }),
        )],
    );
    assert_eq!(
        corner.pixel(2, 1),
        image.pixel(0, 0),
        "the picture sits in the bottom right"
    );

    // Smaller than the picture: it is cut away on the sides away from the anchor.
    let cut = run(
        &image,
        &[(
            "canvas_size",
            json!({ "width": 2, "height": 1, "anchor": "top_left" }),
        )],
    );
    assert_eq!((cut.width(), cut.height()), (2, 1));
    assert_eq!(cut.pixel(0, 0), image.pixel(0, 0));
    assert_eq!(cut.pixel(1, 0), image.pixel(1, 0));
    let cut = run(
        &image,
        &[(
            "canvas_size",
            json!({ "width": 2, "height": 2, "anchor": "right" }),
        )],
    );
    assert_eq!(
        cut.pixel(0, 0),
        image.pixel(2, 0),
        "anchored right keeps the right columns"
    );
    let cut = run(
        &image,
        &[("canvas_size", json!({ "width": 2, "height": 2 }))],
    );
    assert_eq!(
        cut.pixel(0, 0),
        image.pixel(1, 0),
        "centred keeps the middle columns"
    );

    // 0 keeps a side, a fill color is used, and 16-bit pictures keep their depth.
    let wide = run(
        &image,
        &[(
            "canvas_size",
            json!({ "width": 6, "height": 0, "background": "#ff0000ff", "anchor": "left" }),
        )],
    );
    assert_eq!((wide.width(), wide.height()), (6, 2));
    assert_eq!(wide.pixel(5, 0), [255, 0, 0, 255]);
    assert_eq!(wide.pixel(0, 0), image.pixel(0, 0));
    let same = run(&image, &[("canvas_size", json!({}))]);
    assert_eq!(
        same.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "no sizes given changes nothing"
    );
    let deep = Image::from_rgba16(2, 2, [1000u16, 2000, 3000, 65535].repeat(4)).unwrap();
    assert!(
        run(
            &deep,
            &[("canvas_size", json!({ "width": 5, "height": 5 }))]
        )
        .is_rgba16()
    );

    let capped = Settings {
        max_pixels: 100,
        ..Settings::default()
    };
    let stack = Stack::from_json(
        &json!({ "version": 1, "lines": [{ "id": "a", "fn": "canvas_size", "params": { "width": 1000, "height": 1000 } }] }).to_string(),
    )
    .unwrap();
    let Err(err) = execute(
        &stack,
        &builtin_registry(),
        &Backends::native_only(),
        image,
        &source(),
        &capped,
        Vec::new(),
        false,
        None,
    ) else {
        panic!("a canvas over the pixel cap must be refused");
    };
    assert_eq!(err.code, crate::error::ErrorCode::TooLarge);
}

#[test]
fn resize_canvas_by_percent_scales_the_canvas_not_the_picture() {
    let image = grid(4, 2);
    let same = run(&image, &[("canvas_pct", json!({}))]);
    assert_eq!(
        same.to_rgba8_vec(),
        image.to_rgba8_vec(),
        "100 percent changes nothing"
    );
    let double = run(
        &image,
        &[("canvas_pct", json!({ "width": 200, "height": 200 }))],
    );
    assert_eq!((double.width(), double.height()), (8, 4));
    assert_eq!(double.pixel(2, 1), image.pixel(0, 0), "centred, not scaled");
    let half = run(
        &image,
        &[(
            "canvas_pct",
            json!({ "width": 50, "height": 100, "anchor": "left" }),
        )],
    );
    assert_eq!((half.width(), half.height()), (2, 2));
    assert_eq!(
        half.pixel(1, 0),
        image.pixel(1, 0),
        "anchored left keeps the left half"
    );
    let tiny = run(
        &image,
        &[("canvas_pct", json!({ "width": 1, "height": 1 }))],
    );
    assert_eq!(
        (tiny.width(), tiny.height()),
        (1, 1),
        "never below one pixel"
    );
    let fill = run(
        &image,
        &[(
            "canvas_pct",
            json!({ "width": 150, "background": "#00ff00ff", "anchor": "left" }),
        )],
    );
    assert_eq!((fill.width(), fill.height()), (6, 2));
    assert_eq!(fill.pixel(5, 1), [0, 255, 0, 255]);
}
