//! Acceptance checks from TASKS.md that a unit test can prove.
//!
//! Resampling goldens use a flat field and a hard edge. Lanczos on a one-pixel
//! checkerboard is judged against mid-gray, which is the average of the source,
//! with a max error of 40 levels. Profile round trip allows the SPEC 8.2 color
//! tolerance of 2 levels.

use std::collections::HashSet;
use std::path::PathBuf;

use serde_json::json;

use crate::cancel::CancelToken;
use crate::error::{ErrorCode, Result};
use crate::image::Image;
use crate::ops::builtin_registry;
use crate::output::OutputState;
use crate::params::Params;
use crate::pipeline::{Produced, RunState, SourceInfo, execute, run_lines};
use crate::registry::{Backends, Category};
use crate::settings::{OobPolicy, Settings};
use crate::stack::Stack;
use crate::value::{Mask, Value};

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

fn run(image: Image, settings: &Settings, build: impl FnOnce(&mut Stack)) -> Result<Image> {
    let mut stack = Stack::new();
    build(&mut stack);
    execute(
        &stack,
        &builtin_registry(),
        &Backends::native_only(),
        image,
        &source(),
        settings,
        Vec::new(),
        false,
        None,
    )
    .map(|result| result.image)
}

fn capture(image: Image, build: impl FnOnce(&mut Stack)) -> (Image, Produced) {
    let mut stack = Stack::new();
    build(&mut stack);
    let registry = builtin_registry();
    let mut image = image;
    let mut produced = Produced::new();
    let mut output = OutputState::default();
    let mut saves = Vec::new();
    let alerted: HashSet<String> = stack
        .alerts(&registry, &Backends::native_only())
        .into_iter()
        .map(|alert| alert.line_id)
        .collect();
    run_lines(
        &stack,
        &registry,
        &alerted,
        &mut RunState {
            image: &mut image,
            produced: &mut produced,
            output: &mut output,
            saves: &mut saves,
            layers: crate::layers::LayerState::default(),
        },
        &source(),
        &Settings::default(),
        &mut Vec::new().into_iter(),
        false,
        0..stack.lines().len(),
        1.0,
        &CancelToken::new(),
        &mut |_, _, _, _| {},
    )
    .unwrap();
    (image, produced)
}

fn one(func: &str, params: Params) -> impl FnOnce(&mut Stack) {
    move |stack| {
        stack.insert_below(func, params);
    }
}

fn aspect_close(width: u32, height: u32, source_w: u32, source_h: u32) {
    let got = f64::from(width) / f64::from(height);
    let expect = f64::from(source_w) / f64::from(source_h);
    let pixels = (got - expect).abs() * f64::from(height);
    assert!(
        pixels <= 1.0,
        "{width}x{height} is {pixels:.2} px off {source_w}:{source_h}"
    );
}

#[test]
fn resampling_filters_keep_a_flat_field_and_lanczos_averages_a_checkerboard() {
    let flat = Image::from_rgba8(4, 4, [40, 80, 120, 255].repeat(16)).unwrap();
    for filter in ["nearest", "bilinear", "bicubic", "lanczos"] {
        let mut params = Params::new();
        params.insert("width", json!(2));
        params.insert("height", json!(2));
        params.insert("filter", json!(filter));
        let resized = run(flat.clone(), &Settings::default(), one("resize_px", params)).unwrap();
        for pixel in resized.to_rgba8_vec().chunks_exact(4) {
            for channel in 0..3 {
                assert!(
                    pixel[channel].abs_diff([40, 80, 120][channel]) <= 1,
                    "{filter} moved a flat field to {pixel:?}"
                );
            }
        }
    }

    // One-pixel checker. Each output pixel of a 2×2 covers an equal black and white area.
    let mut checker = Vec::new();
    for y in 0..8 {
        for x in 0..8 {
            let on = (x + y) % 2 == 0;
            checker.extend(if on {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            });
        }
    }
    let image = Image::from_rgba8(8, 8, checker).unwrap();
    let mut params = Params::new();
    params.insert("width", json!(2));
    params.insert("height", json!(2));
    params.insert("filter", json!("lanczos"));
    let resized = run(image, &Settings::default(), one("resize_px", params)).unwrap();
    for pixel in resized.to_rgba8_vec().chunks_exact(4) {
        for channel in 0..3 {
            let away = pixel[channel].abs_diff(128);
            assert!(away <= 40, "lanczos aliased a checkerboard to {pixel:?}");
        }
    }
}

#[test]
fn resize_modes_keep_aspect_within_one_pixel_and_fill_covers_the_box() {
    let image = Image::from_rgba8(20, 10, [1, 2, 3, 255].repeat(200)).unwrap();
    let cases = [
        ("resize_fit", "width", 40, "height", 40),
        ("resize_width", "width", 10, "", 0),
        ("resize_height", "height", 5, "", 0),
        ("resize_long", "length", 10, "", 0),
        ("resize_short", "length", 5, "", 0),
    ];
    for (func, key, value, key2, value2) in cases {
        let mut params = Params::new();
        params.insert(key, json!(value));
        if !key2.is_empty() {
            params.insert(key2, json!(value2));
        }
        params.insert("allow_upscale", json!(true));
        let resized = run(image.clone(), &Settings::default(), one(func, params)).unwrap();
        aspect_close(resized.width(), resized.height(), 20, 10);
        assert!(resized.width() >= 1 && resized.height() >= 1);
    }
    let mut fill = Params::new();
    fill.insert("width", json!(10));
    fill.insert("height", json!(10));
    let filled = run(image, &Settings::default(), one("resize_fill", fill)).unwrap();
    assert_eq!((filled.width(), filled.height()), (10, 10));
}

#[test]
fn out_of_bounds_crops_clamp_or_fail_with_the_batch_setting() {
    let image = Image::from_rgba8(4, 4, [9, 0, 0, 255].repeat(16)).unwrap();
    let fail = Settings {
        oob_policy: OobPolicy::Fail,
        ..Settings::default()
    };
    let clamp = Settings {
        oob_policy: OobPolicy::Clamp,
        ..Settings::default()
    };
    let crop = |rect: [i64; 4], settings: &Settings| {
        let mut params = Params::new();
        params.insert("rect", json!(rect));
        run(image.clone(), settings, one("crop_px", params))
    };
    assert_eq!(
        crop([0, 0, 2, 2], &fail).unwrap().width(),
        2,
        "an inside box succeeds"
    );
    assert_eq!(crop([-1, 0, 2, 2], &clamp).unwrap().width(), 1);
    assert_eq!(
        crop([-1, 0, 2, 2], &fail).unwrap_err().code,
        ErrorCode::OutOfBounds
    );
    assert_eq!(
        crop([-10, -10, 2, 2], &clamp).unwrap_err().code,
        ErrorCode::OutOfBounds
    );
}

#[test]
fn orientation_matches_load_time_for_every_tag_and_is_idempotent() {
    let pixels = vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 200];
    for tag in 1..=8 {
        let mut image = Image::from_rgba8(2, 2, pixels.clone()).unwrap();
        image.orientation = tag;
        let mut expected = image.clone();
        expected.apply_orientation();
        let once = run(
            image,
            &Settings::default(),
            one("auto_orient", Params::new()),
        )
        .unwrap();
        assert_eq!(once.to_rgba8_vec(), expected.to_rgba8_vec(), "tag {tag}");
        assert_eq!(
            (once.width(), once.height()),
            (expected.width(), expected.height())
        );
        let twice = run(
            once.clone(),
            &Settings::default(),
            one("auto_orient", Params::new()),
        )
        .unwrap();
        assert_eq!(twice.to_rgba8_vec(), once.to_rgba8_vec(), "tag {tag} twice");
    }
}

#[test]
fn rotate_expand_matches_the_bounding_box_and_zero_degrees_is_identity() {
    let image = Image::from_rgba8(4, 2, [5, 6, 7, 255].repeat(8)).unwrap();
    let same = run(
        image.clone(),
        &Settings::default(),
        one("rot_any_expand", Params::new()),
    )
    .unwrap();
    assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec());
    let mut params = Params::new();
    params.insert("angle", json!(45));
    let turned = run(image, &Settings::default(), one("rot_any_expand", params)).unwrap();
    // ceil(4*|cos 45| + 2*|sin 45|) = ceil(4.242) = 5, and the other edge is ceil(4.242) = 5.
    assert!((turned.width() as i32 - 5).abs() <= 1);
    assert!((turned.height() as i32 - 5).abs() <= 1);
}

#[test]
fn mirror_is_symmetric_and_a_huge_corner_radius_is_clamped() {
    let image = Image::from_rgba8(3, 1, vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255]).unwrap();
    let mirrored = run(image, &Settings::default(), one("mirror_lr", Params::new())).unwrap();
    assert_eq!(mirrored.pixel(0, 0), mirrored.pixel(2, 0));
    let square = Image::from_rgba8(8, 8, [0, 0, 0, 255].repeat(64)).unwrap();
    let mut params = Params::new();
    params.insert("radius", json!(1000));
    let rounded = run(square, &Settings::default(), one("round_px", params)).unwrap();
    assert_eq!(rounded.pixel(0, 0)[3], 0);
    assert_eq!(rounded.pixel(4, 4)[3], 255);
}

#[test]
fn content_crop_reports_its_rect_and_an_ellipse_matches_its_area() {
    let image = Image::from_rgba8(3, 1, vec![0, 0, 0, 0, 9, 0, 0, 255, 0, 0, 0, 0]).unwrap();
    let (_, produced) = capture(image, |stack| {
        stack.insert_below("crop_content", Params::new());
    });
    let rect = produced.values().find_map(|slots| match slots.get("rect") {
        Some(Value::Rect {
            x,
            y,
            width,
            height,
        }) => Some((*x, *y, *width, *height)),
        _ => None,
    });
    assert_eq!(rect, Some((1.0, 0.0, 1.0, 1.0)));

    let canvas = Image::from_rgba8(64, 64, [1, 1, 1, 255].repeat(64 * 64)).unwrap();
    let (_, produced) = capture(canvas, |stack| {
        let mut params = Params::new();
        params.insert("rect", json!([0.0, 0.0, 64.0, 64.0]));
        stack.insert_below("rect", params);
        stack.insert_below("select_ellipse", Params::new());
    });
    let mask = produced
        .values()
        .find_map(|slots| match slots.get("mask") {
            Some(Value::Mask(mask)) => Some(mask.clone()),
            _ => None,
        })
        .expect("ellipse mask");
    let selected = mask.data.iter().filter(|value| **value == 255).count() as f64;
    let area = std::f64::consts::PI * 32.0 * 32.0;
    assert!(
        (selected - area).abs() / area <= 0.01,
        "ellipse covers {selected}, area {area:.1}"
    );
}

#[test]
fn hsv_wraps_hue_lab_ranks_distance_and_invert_is_its_own_inverse() {
    let image =
        Image::from_rgba8(3, 1, vec![255, 0, 0, 255, 255, 0, 8, 255, 0, 255, 0, 255]).unwrap();
    let (_, produced) = capture(image, |stack| {
        let mut color = Params::new();
        color.insert("color", json!("#ff0000"));
        stack.insert_below("color_preset", color);
        let mut hsv = Params::new();
        hsv.insert("space", json!("hsv"));
        hsv.insert("tolerance", json!(8));
        stack.insert_below("select_color_range", hsv);
        let mut lab = Params::new();
        lab.insert("space", json!("lab"));
        lab.insert("tolerance", json!(12));
        stack.insert_below("select_color_range", lab);
    });
    let masks: Vec<Mask> = produced
        .values()
        .filter_map(|slots| match slots.get("mask") {
            Some(Value::Mask(mask)) => Some(mask.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(masks[0].data[0], 255, "pure red");
    assert_eq!(masks[0].data[1], 255, "hue just below 360 is still red");
    assert_eq!(masks[0].data[2], 0, "green is outside the hue tolerance");
    assert_eq!(masks[1].data[0], 255);
    assert!(masks[1].data[1] >= masks[1].data[2]);

    let canvas = Image::from_rgba8(2, 2, [0, 0, 0, 255].repeat(4)).unwrap();
    let (_, produced) = capture(canvas, |stack| {
        let mut rect = Params::new();
        rect.insert("rect", json!([0.0, 0.0, 1.0, 2.0]));
        stack.insert_below("rect", rect);
        stack.insert_below("select_rect", Params::new());
        stack.insert_below("sel_invert", Params::new());
        stack.insert_below("sel_invert", Params::new());
    });
    let masks: Vec<Mask> = produced
        .values()
        .filter_map(|slots| match slots.get("mask") {
            Some(Value::Mask(mask)) => Some(mask.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(masks.last().unwrap().data, masks[0].data);
}

#[test]
fn brightness_and_channel_ranges_are_inclusive() {
    // sRGB 188 is linear 0.5, so its luma percent is 50.
    let image = Image::from_rgba8(
        3,
        1,
        vec![0, 0, 0, 255, 188, 188, 188, 255, 255, 255, 255, 255],
    )
    .unwrap();
    let mid = {
        let channel = 188.0_f64 / 255.0;
        let linear = ((channel + 0.055) / 1.055).powf(2.4);
        linear * 100.0
    };
    let (_, produced) = capture(image, |stack| {
        for range in [[0.0, 0.0], [mid, mid], [100.0, 100.0]] {
            let mut params = Params::new();
            params.insert("range", json!(range));
            stack.insert_below("select_brightness", params);
        }
        let mut red = Params::new();
        red.insert("channel", json!("red"));
        red.insert("range", json!([100.0, 100.0]));
        stack.insert_below("select_channel", red);
    });
    let masks: Vec<Mask> = produced
        .values()
        .filter_map(|slots| match slots.get("mask") {
            Some(Value::Mask(mask)) => Some(mask.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(masks[0].data, vec![255, 0, 0]);
    assert_eq!(masks[1].data, vec![0, 255, 0]);
    assert_eq!(masks[2].data, vec![0, 0, 255]);
    assert_eq!(masks[3].data[2], 255);
    assert_eq!(masks[3].data[0], 0);
}

#[test]
fn curves_stay_monotone_and_profiles_round_trip_within_two_levels() {
    let image = Image::from_rgba8(
        3,
        1,
        vec![0, 0, 0, 255, 128, 64, 32, 255, 255, 255, 255, 255],
    )
    .unwrap();
    let mut params = Params::new();
    params.insert("curve", json!([[0.0, 0.0], [0.5, 0.25], [1.0, 1.0]]));
    let curved = run(image.clone(), &Settings::default(), one("curves", params)).unwrap();
    let samples: Vec<u8> = (0..3).map(|x| curved.pixel(x, 0)[0]).collect();
    assert!(
        samples[0] <= samples[1] && samples[1] <= samples[2],
        "{samples:?}"
    );

    let mut forward = Params::new();
    forward.insert("target", json!("display_p3"));
    let mut back = Params::new();
    back.insert("target", json!("srgb"));
    let round = run(image.clone(), &Settings::default(), |stack| {
        stack.insert_below("convert_profile", forward);
        stack.insert_below("convert_profile", back);
    })
    .unwrap();
    for (got, expect) in round
        .to_rgba8_vec()
        .chunks_exact(4)
        .zip(image.to_rgba8_vec().chunks_exact(4))
    {
        for channel in 0..3 {
            assert!(got[channel].abs_diff(expect[channel]) <= 2);
        }
    }

    let mut gray = Params::new();
    gray.insert("mode", json!("gray"));
    let grayed = run(image.clone(), &Settings::default(), one("color_mode", gray)).unwrap();
    assert_ne!(grayed.pixel(1, 0), image.pixel(1, 0));
    let restored = run(grayed.clone(), &Settings::default(), |stack| {
        let mut mode = Params::new();
        mode.insert("mode", json!("rgb"));
        stack.insert_below("color_mode", mode);
    })
    .unwrap();
    assert_eq!(restored.to_rgba8_vec(), grayed.to_rgba8_vec());
}

#[test]
fn unsharp_amount_zero_and_a_flat_image_stay_put_and_bilateral_keeps_an_edge() {
    let image = Image::from_rgba8(
        4,
        1,
        vec![
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 15, 25, 35, 255,
        ],
    )
    .unwrap();
    let mut off = Params::new();
    off.insert("amount", json!(0));
    let same = run(
        image.clone(),
        &Settings::default(),
        one("sharpen_unsharp", off),
    )
    .unwrap();
    assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec());

    let flat = Image::from_rgba8(4, 4, [90, 90, 90, 255].repeat(16)).unwrap();
    let mut on = Params::new();
    on.insert("amount", json!(2));
    let sharpened = run(
        flat.clone(),
        &Settings::default(),
        one("sharpen_simple", on),
    )
    .unwrap();
    assert_eq!(sharpened.to_rgba8_vec(), flat.to_rgba8_vec());

    let mut pixels = [0, 0, 0, 255].repeat(3);
    pixels.extend([255, 255, 255, 255].repeat(3));
    let edge = Image::from_rgba8(6, 1, pixels).unwrap();
    let mut radius = Params::new();
    radius.insert("radius", json!(1));
    let denoised = run(edge, &Settings::default(), one("denoise_bilateral", radius)).unwrap();
    assert!(
        denoised.pixel(0, 0)[0] < 30,
        "the dark side of the edge moved"
    );
    assert!(
        denoised.pixel(5, 0)[0] > 225,
        "the bright side of the edge moved"
    );

    // A 15-level speck is inside the color sigma, so bilateral pulls it toward the field.
    // A 255-level step is an edge and stays, which the row above already checks.
    let mut speck = [40, 40, 40, 255].repeat(5);
    speck[8..12].copy_from_slice(&[55, 55, 55, 255]);
    let noisy = Image::from_rgba8(5, 1, speck).unwrap();
    let mut radius = Params::new();
    radius.insert("radius", json!(1));
    let cleaned = run(
        noisy,
        &Settings::default(),
        one("denoise_bilateral", radius),
    )
    .unwrap();
    assert!(
        cleaned.pixel(2, 0)[0] < 52,
        "bilateral left the speck at {}",
        cleaned.pixel(2, 0)[0]
    );
}

#[test]
fn smooth_fills_a_majority_hole_and_specks_follow_the_size_limit() {
    let canvas = Image::from_rgba8(5, 5, [1, 1, 1, 255].repeat(25)).unwrap();
    let mut cut_id = String::new();
    let mut smooth_id = String::new();
    let mut fill_id = String::new();
    let (_, produced) = capture(canvas, |stack| {
        let mut full = Params::new();
        full.insert("rect", json!([0.0, 0.0, 5.0, 5.0]));
        stack.insert_below("rect", full);
        let solid = stack.insert_below("select_rect", Params::new());
        let mut hole = Params::new();
        hole.insert("rect", json!([2.0, 2.0, 1.0, 1.0]));
        stack.insert_below("rect", hole);
        let punched = stack.insert_below("select_rect", Params::new());
        cut_id = stack.insert_below("sel_subtract", Params::new());
        stack.set_binding(&cut_id, "mask", Some(solid));
        stack.set_binding(&cut_id, "other", Some(punched));
        let mut smooth = Params::new();
        smooth.insert("radius", json!(1));
        smooth_id = stack.insert_below("sel_smooth", smooth);
        let mut fill = Params::new();
        fill.insert("max", json!(1));
        fill_id = stack.insert_below("sel_fill_holes", fill);
    });
    let hole = mask_at(&produced, &cut_id);
    assert_eq!(hole.data[2 * 5 + 2], 0);
    assert_eq!(hole.data[0], 255);
    assert_eq!(
        mask_at(&produced, &smooth_id).data[2 * 5 + 2],
        255,
        "a one-pixel hole is the majority"
    );
    assert_eq!(
        mask_at(&produced, &fill_id).data[2 * 5 + 2],
        255,
        "fill holes closes that pixel"
    );

    let row = Image::from_rgba8(4, 2, [2, 2, 2, 255].repeat(8)).unwrap();
    let mut union_id = String::new();
    let mut speck_id = String::new();
    let mut largest_id = String::new();
    let (_, produced) = capture(row, |stack| {
        let mut speck = Params::new();
        speck.insert("rect", json!([0.0, 0.0, 1.0, 1.0]));
        stack.insert_below("rect", speck);
        let small = stack.insert_below("select_rect", Params::new());
        let mut block = Params::new();
        block.insert("rect", json!([2.0, 0.0, 2.0, 2.0]));
        stack.insert_below("rect", block);
        let large = stack.insert_below("select_rect", Params::new());
        union_id = stack.insert_below("sel_union", Params::new());
        stack.set_binding(&union_id, "mask", Some(small));
        stack.set_binding(&union_id, "other", Some(large));
        let mut specks = Params::new();
        specks.insert("max", json!(1));
        speck_id = stack.insert_below("sel_remove_specks", specks);
        largest_id = stack.insert_below("sel_keep_largest", Params::new());
    });
    assert_eq!(
        mask_at(&produced, &union_id).data[0],
        255,
        "the speck is in the union"
    );
    assert_eq!(
        mask_at(&produced, &speck_id).data[0],
        0,
        "a one-pixel region is removed"
    );
    assert_eq!(
        mask_at(&produced, &speck_id).data[2],
        255,
        "the larger region stays"
    );
    assert_eq!(mask_at(&produced, &largest_id).data[2], 255);

    let ties = Image::from_rgba8(4, 1, [3, 3, 3, 255].repeat(4)).unwrap();
    let mut kept_id = String::new();
    let (_, produced) = capture(ties, |stack| {
        let mut left = Params::new();
        left.insert("rect", json!([0.0, 0.0, 1.0, 1.0]));
        stack.insert_below("rect", left);
        let left_id = stack.insert_below("select_rect", Params::new());
        let mut right = Params::new();
        right.insert("rect", json!([3.0, 0.0, 1.0, 1.0]));
        stack.insert_below("rect", right);
        let right_id = stack.insert_below("select_rect", Params::new());
        let union = stack.insert_below("sel_union", Params::new());
        stack.set_binding(&union, "mask", Some(left_id));
        stack.set_binding(&union, "other", Some(right_id));
        kept_id = stack.insert_below("sel_keep_largest", Params::new());
    });
    let kept = mask_at(&produced, &kept_id);
    assert_eq!(
        kept.data,
        vec![255, 0, 0, 0],
        "a tie keeps the first region in scan order"
    );
}

#[test]
fn equalize_and_auto_contrast_stretch_the_used_range_and_posterize_256_is_identity() {
    let image = Image::from_rgba8(2, 1, vec![10, 20, 30, 255, 200, 210, 220, 255]).unwrap();
    for func in ["equalize", "auto_contrast"] {
        let stretched = run(
            image.clone(),
            &Settings::default(),
            one(func, Params::new()),
        )
        .unwrap();
        assert_eq!(stretched.pixel(0, 0)[0], 0, "{func} keeps the low end");
        assert_eq!(stretched.pixel(1, 0)[0], 255, "{func} keeps the high end");
    }
    let mut levels = Params::new();
    levels.insert("levels", json!(256));
    let same = run(
        image.clone(),
        &Settings::default(),
        one("posterize", levels),
    )
    .unwrap();
    assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec());
    let mut two = Params::new();
    two.insert("level", json!(128));
    let threshold = run(image, &Settings::default(), one("threshold", two)).unwrap();
    let values: Vec<u8> = threshold
        .to_rgba8_vec()
        .chunks_exact(4)
        .map(|px| px[0])
        .collect();
    assert!(values.iter().all(|value| *value == 0 || *value == 255));
    assert_eq!(values, vec![0, 255]);
}

#[test]
fn every_color_operation_blends_a_half_mask_halfway() {
    let registry = builtin_registry();
    let ids: Vec<&str> = registry
        .list(Backends::native_only())
        .into_iter()
        .filter(|spec| spec.category == Category::ColorTone && spec.id != "flatten_alpha")
        .map(|spec| spec.id)
        .collect();
    let image = Image::from_rgba8(1, 1, vec![40, 80, 160, 200]).unwrap();
    let mut covered = Vec::new();
    for (id, params, needs_color) in half_mask_cases() {
        covered.push(id);
        let full = if needs_color {
            run(image.clone(), &Settings::default(), |stack| {
                let mut color = Params::new();
                color.insert("color", json!("#ffffff"));
                stack.insert_below("color_preset", color);
                stack.insert_below(id, params.clone());
            })
            .unwrap()
        } else {
            run(image.clone(), &Settings::default(), one(id, params.clone())).unwrap()
        };
        let half = run(image.clone(), &Settings::default(), |stack| {
            if needs_color {
                let mut color = Params::new();
                color.insert("color", json!("#ffffff"));
                stack.insert_below("color_preset", color);
            }
            let mut rect = Params::new();
            rect.insert("rect", json!([0.0, 0.0, 1.0, 1.0]));
            stack.insert_below("rect", rect);
            stack.insert_below("select_rect", Params::new());
            let mut opacity = Params::new();
            opacity.insert("opacity", json!(128.0 / 255.0 * 100.0));
            stack.insert_below("sel_opacity", opacity);
            stack.insert_below(id, params);
        })
        .unwrap();
        let source = image.pixel(0, 0);
        let changed = full.pixel(0, 0);
        let got = half.pixel(0, 0);
        for channel in 0..4 {
            let expect = (f64::from(source[channel])
                + (f64::from(changed[channel]) - f64::from(source[channel])) * 128.0 / 255.0)
                .round() as u8;
            assert_eq!(got[channel], expect, "{id} channel {channel}");
        }
    }
    let mut cmyk = Params::new();
    cmyk.insert("mode", json!("cmyk"));
    let err = run(image, &Settings::default(), one("color_mode", cmyk)).unwrap_err();
    assert_eq!(err.code, ErrorCode::BackendMissing);
    covered.sort_unstable();
    let mut ids = ids;
    ids.sort_unstable();
    assert_eq!(covered, ids, "a color operation has no half-mask case");
}

fn half_mask_cases() -> Vec<(&'static str, Params, bool)> {
    let mut cases = Vec::new();
    let push = |cases: &mut Vec<(&str, Params, bool)>, id, pairs: &[(&str, serde_json::Value)]| {
        let mut params = Params::new();
        for (key, value) in pairs {
            params.insert(*key, value.clone());
        }
        cases.push((id, params, false));
    };
    push(
        &mut cases,
        "brightness_contrast",
        &[("brightness", json!(50))],
    );
    push(&mut cases, "exposure", &[("stops", json!(1))]);
    push(&mut cases, "gamma", &[("gamma", json!(2.2))]);
    push(&mut cases, "levels", &[("in_white", json!(128))]);
    push(
        &mut cases,
        "curves",
        &[("curve", json!([[0.0, 0.0], [1.0, 0.5]]))],
    );
    push(&mut cases, "hue", &[("degrees", json!(90))]);
    push(&mut cases, "saturation", &[("amount", json!(0))]);
    push(&mut cases, "vibrance", &[("amount", json!(80))]);
    push(&mut cases, "temperature", &[("temperature", json!(80))]);
    push(&mut cases, "gray_luma", &[]);
    push(&mut cases, "gray_avg", &[]);
    push(
        &mut cases,
        "gray_weights",
        &[("red", json!(1)), ("green", json!(0)), ("blue", json!(0))],
    );
    push(&mut cases, "sepia", &[]);
    push(&mut cases, "invert_all", &[]);
    push(&mut cases, "invert_color", &[]);
    push(&mut cases, "threshold", &[("level", json!(1))]);
    push(&mut cases, "posterize", &[("levels", json!(2))]);
    push(&mut cases, "solarize", &[("threshold", json!(10))]);
    push(&mut cases, "equalize", &[]);
    push(&mut cases, "auto_contrast", &[]);
    push(&mut cases, "awb_gray_world", &[]);
    cases.push(("awb_point", Params::new(), true));
    push(&mut cases, "colorize", &[("amount", json!(100))]);
    push(
        &mut cases,
        "duotone",
        &[("amount", json!(100)), ("highlight", json!("#ff0000"))],
    );
    push(&mut cases, "channel_mixer", &[("rr", json!(0))]);
    push(&mut cases, "swap_channels", &[("order", json!("bgr"))]);
    push(
        &mut cases,
        "extract_channel",
        &[("channel", json!("green"))],
    );
    push(
        &mut cases,
        "replace_color",
        &[("from", json!("#2850a0")), ("to", json!("#ffffff"))],
    );
    push(&mut cases, "reduce_colors", &[("count", json!(1))]);
    push(&mut cases, "dither_fs", &[("levels", json!(2))]);
    push(&mut cases, "dither_ordered", &[("levels", json!(2))]);
    push(&mut cases, "dither_bayer", &[("levels", json!(2))]);
    push(&mut cases, "color_mode", &[("mode", json!("gray"))]);
    push(
        &mut cases,
        "convert_profile",
        &[("target", json!("display_p3"))],
    );
    push(&mut cases, "opacity", &[("amount", json!(50))]);
    cases
}

#[test]
fn blur_time_grows_linearly_with_the_pixel_count() {
    // Gaussian and box blurs are separable, so a fixed radius is linear in the
    // number of pixels. Four times the pixels must stay well under the sixteen
    // times a quadratic blur would take. The bound is loose so a busy machine
    // still passes.
    for func in ["blur_gauss", "blur_box"] {
        let small = blur_micros(func, 80);
        let large = blur_micros(func, 160);
        let ratio = large as f64 / small.max(1) as f64;
        assert!(
            ratio < 12.0,
            "{func} took {ratio:.1}x longer for 4x the pixels"
        );
    }
}

fn blur_micros(func: &str, side: u32) -> u128 {
    let image =
        Image::from_rgba8(side, side, [12, 34, 56, 255].repeat((side * side) as usize)).unwrap();
    let mut params = Params::new();
    params.insert("radius", json!(2));
    let mut best = u128::MAX;
    for _ in 0..3 {
        let start = std::time::Instant::now();
        run(
            image.clone(),
            &Settings::default(),
            one(func, params.clone()),
        )
        .unwrap();
        best = best.min(start.elapsed().as_micros());
    }
    best
}

#[test]
fn extend_shear_border_and_mask_alpha_follow_their_formulas() {
    let image = Image::from_rgba8(4, 2, [9, 0, 0, 255].repeat(8)).unwrap();
    let mut percent = Params::new();
    percent.insert("left", json!(50));
    let extended = run(
        image.clone(),
        &Settings::default(),
        one("extend_pct", percent),
    )
    .unwrap();
    assert_eq!((extended.width(), extended.height()), (6, 2));
    assert_eq!(extended.pixel(2, 0), [9, 0, 0, 255]);

    let mut size = Params::new();
    size.insert("width", json!(2));
    size.insert("height", json!(1));
    let kept = run(
        image.clone(),
        &Settings::default(),
        one("extend_size", size),
    )
    .unwrap();
    assert_eq!(
        (kept.width(), kept.height()),
        (4, 2),
        "extend never shrinks"
    );

    let mut shear = Params::new();
    shear.insert("factor", json!(1));
    let sheared = run(image, &Settings::default(), one("shear_h", shear)).unwrap();
    // extra = ceil(|factor| * (height - 1)) = 1, so the width grows by 1.
    assert_eq!((sheared.width(), sheared.height()), (5, 2));

    let canvas = Image::from_rgba8(4, 4, [1, 1, 1, 255].repeat(16)).unwrap();
    let mut border_id = String::new();
    let mut alpha_id = String::new();
    let (painted, produced) = capture(canvas, |stack| {
        let mut rect = Params::new();
        rect.insert("rect", json!([0.0, 0.0, 4.0, 4.0]));
        stack.insert_below("rect", rect);
        stack.insert_below("select_rect", Params::new());
        let mut width = Params::new();
        width.insert("width", json!(1));
        border_id = stack.insert_below("sel_border", width);
        alpha_id = stack.insert_below("mask_to_alpha", Params::new());
        stack.set_binding(&alpha_id, "mask", Some(border_id.clone()));
    });
    let border = mask_at(&produced, &border_id);
    assert_eq!(border.data[0], 255, "the corner is on the ring");
    assert_eq!(
        border.data[5], 0,
        "the interior of a filled square is clear"
    );
    assert_eq!(painted.pixel(0, 0)[3], 255);
    assert_eq!(painted.pixel(1, 1)[3], 0, "mask to alpha copies the mask");
    let _ = alpha_id;
}

#[test]
fn identity_color_paths_stay_put() {
    let image = Image::from_rgba8(1, 1, vec![40, 80, 120, 255]).unwrap();
    let mixed = run(
        image.clone(),
        &Settings::default(),
        one("channel_mixer", Params::new()),
    )
    .unwrap();
    assert_eq!(mixed.pixel(0, 0), image.pixel(0, 0));
    let swapped = run(image.clone(), &Settings::default(), |stack| {
        let mut params = Params::new();
        params.insert("order", json!("bgr"));
        stack.insert_below("swap_channels", params.clone());
        stack.insert_below("swap_channels", params);
    })
    .unwrap();
    assert_eq!(swapped.pixel(0, 0), image.pixel(0, 0));
    let opaque = run(image.clone(), &Settings::default(), |stack| {
        let mut params = Params::new();
        params.insert("channel", json!("alpha"));
        stack.insert_below("extract_channel", params);
    })
    .unwrap();
    assert_eq!(opaque.pixel(0, 0), [255, 255, 255, 255]);
    let neutral = Image::from_rgba8(2, 2, [80, 80, 80, 255].repeat(4)).unwrap();
    let gray = run(
        neutral.clone(),
        &Settings::default(),
        one("awb_gray_world", Params::new()),
    )
    .unwrap();
    assert_eq!(gray.to_rgba8_vec(), neutral.to_rgba8_vec());
    let same = run(image, &Settings::default(), one("opacity", Params::new())).unwrap();
    assert_eq!(same.pixel(0, 0)[3], 255);
}

#[test]
fn the_remaining_geometry_and_filter_edges_hold() {
    let registry = builtin_registry();
    for id in [
        "crop_rect",
        "crop_content",
        "extend_px",
        "extend_pct",
        "extend_size",
        "extend_aspect",
        "move_point",
        "rot_any_expand",
        "rot_any_keep",
        "shear_h",
        "shear_v",
        "perspective",
        "trim_uniform",
        "trim_alpha",
        "mirror_lr",
        "mirror_tb",
        "tile",
        "round_px",
        "round_pct",
        "round_circle",
        "round_ellipse",
    ] {
        assert!(registry.spec(id).is_some(), "{id} is registered");
    }

    let square = Image::from_rgba8(16, 16, [0, 0, 0, 255].repeat(256)).unwrap();
    for func in ["round_pct", "round_circle", "round_ellipse"] {
        let mut params = Params::new();
        if func == "round_pct" {
            params.insert("radius", json!(100));
        }
        let rounded = run(square.clone(), &Settings::default(), one(func, params)).unwrap();
        assert_eq!(rounded.pixel(0, 0)[3], 0, "{func} clears the corner");
        assert_eq!(rounded.pixel(8, 8)[3], 255, "{func} keeps the center");
    }

    let column = Image::from_rgba8(1, 3, vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255]).unwrap();
    let mirrored = run(
        column,
        &Settings::default(),
        one("mirror_tb", Params::new()),
    )
    .unwrap();
    assert_eq!(mirrored.pixel(0, 0), mirrored.pixel(0, 2));

    let pixels = vec![0, 0, 0, 0, 9, 0, 0, 255, 0, 0, 0, 0];
    let trimmed = run(
        Image::from_rgba8(3, 1, pixels.clone()).unwrap(),
        &Settings::default(),
        one("trim_alpha", Params::new()),
    )
    .unwrap();
    assert_eq!((trimmed.width(), trimmed.height()), (1, 1));
    assert_eq!(trimmed.pixel(0, 0), [9, 0, 0, 255]);
    let _ = pixels;

    let opaque = Image::from_rgba8(8, 8, [10, 20, 30, 255].repeat(64)).unwrap();
    for id in [
        "scale_tl", "scale_t", "scale_tr", "scale_l", "scale_c", "scale_r", "scale_bl", "scale_b",
        "scale_br",
    ] {
        let same = run(opaque.clone(), &Settings::default(), one(id, Params::new())).unwrap();
        assert_eq!(same.to_rgba8_vec(), opaque.to_rgba8_vec(), "{id}");
        assert!(registry.spec(id).unwrap().changes_geometry);
    }

    let flat = Image::from_rgba8(4, 4, [7, 8, 9, 255].repeat(16)).unwrap();
    for func in ["blur_motion", "blur_radial", "glow"] {
        let same = run(flat.clone(), &Settings::default(), one(func, Params::new())).unwrap();
        assert_eq!(same.to_rgba8_vec(), flat.to_rgba8_vec(), "{func}");
    }

    let (shown, _) = capture(opaque, |stack| {
        let mut rect = Params::new();
        rect.insert("rect", json!([0.0, 0.0, 4.0, 4.0]));
        stack.insert_below("rect", rect);
        stack.insert_below("select_rect", Params::new());
        stack.insert_below("show_selection", Params::new());
    });
    assert!(
        shown.pixel(0, 0)[0] > 10,
        "the overlay tints the selection toward red"
    );

    let canvas = Image::from_rgba8(10, 10, [1, 1, 1, 255].repeat(100)).unwrap();
    let (_, produced) = capture(canvas, |stack| {
        let mut rect = Params::new();
        rect.insert("rect", json!([1.0, 1.0, 6.0, 4.0]));
        stack.insert_below("rect", rect);
        stack.insert_below("select_rect", Params::new());
    });
    let selected = produced
        .values()
        .find_map(|slots| match slots.get("mask") {
            Some(Value::Mask(mask)) => Some(mask.data.iter().filter(|v| **v == 255).count()),
            _ => None,
        })
        .unwrap();
    assert_eq!(selected, 24, "a 6 by 4 rectangle covers its area");

    let page = Image::from_rgba8(48, 32, vec![0; 48 * 32 * 4]).unwrap();
    let letter = run(page, &Settings::default(), |stack| {
        let mut params = Params::new();
        params.insert("text", json!("A"));
        params.insert(
            "font",
            json!({"family": "bundled", "size": 21.0, "weight": 400}),
        );
        params.insert("color", json!("#ffffffff"));
        params.insert("outline", json!(1));
        params.insert("outline_color", json!("#00ff00ff"));
        params.insert("shadow_dx", json!(8));
        params.insert("shadow_color", json!("#ff0000ff"));
        params.insert("anchor", json!("top_left"));
        stack.insert_below("add_text", params);
    })
    .unwrap();
    let has = |r: u8, g: u8, b: u8| {
        letter
            .to_rgba8_vec()
            .chunks_exact(4)
            .any(|pixel| pixel[0] == r && pixel[1] == g && pixel[2] == b && pixel[3] == 255)
    };
    assert!(has(255, 255, 255), "the glyph is white");
    assert!(has(0, 255, 0), "the outline is green");
    assert!(has(255, 0, 0), "the shadow is red");

    let row = Image::from_rgba8(2, 1, [0, 0, 0, 255].repeat(2)).unwrap();
    let mut left_id = String::new();
    let mut right_id = String::new();
    let mut unions = [String::new(), String::new()];
    let mut intersections = [String::new(), String::new()];
    let (_, produced) = capture(row, |stack| {
        let mut left = Params::new();
        left.insert("rect", json!([0.0, 0.0, 1.0, 1.0]));
        stack.insert_below("rect", left);
        left_id = stack.insert_below("select_rect", Params::new());
        let mut right = Params::new();
        right.insert("rect", json!([1.0, 0.0, 1.0, 1.0]));
        stack.insert_below("rect", right);
        right_id = stack.insert_below("select_rect", Params::new());
        for (index, (mask, other)) in [
            (left_id.clone(), right_id.clone()),
            (right_id.clone(), left_id.clone()),
        ]
        .into_iter()
        .enumerate()
        {
            unions[index] = stack.insert_below("sel_union", Params::new());
            stack.set_binding(&unions[index], "mask", Some(mask.clone()));
            stack.set_binding(&unions[index], "other", Some(other.clone()));
            intersections[index] = stack.insert_below("sel_intersect", Params::new());
            stack.set_binding(&intersections[index], "mask", Some(mask));
            stack.set_binding(&intersections[index], "other", Some(other));
        }
    });
    assert_eq!(
        mask_at(&produced, &unions[0]).data,
        mask_at(&produced, &unions[1]).data
    );
    assert_eq!(
        mask_at(&produced, &intersections[0]).data,
        mask_at(&produced, &intersections[1]).data
    );
}

fn mask_at(produced: &Produced, id: &str) -> Mask {
    match produced.get(id).and_then(|slots| slots.get("mask")) {
        Some(Value::Mask(mask)) => mask.clone(),
        _ => panic!("line {id} did not produce a mask"),
    }
}
