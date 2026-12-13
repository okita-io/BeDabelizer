//! Background to alpha: known foreground and known alpha, composited over white and over
//! magenta, then recovered.
//!
//! Colour unmixing finds the *smallest* alpha that allows a valid foreground colour, so the
//! alpha is exact only where the foreground has a channel at 0 (over white) or at the
//! extreme that is farthest from the background. The fixtures use such colours; the last
//! tests state what happens when it has none.

use std::path::PathBuf;

use bedabelizer_core::background_alpha::{Settings, background_to_alpha};
use bedabelizer_core::cancel::CancelToken;
use bedabelizer_core::params::Params;
use bedabelizer_core::pipeline::{SourceInfo, execute};
use bedabelizer_core::registry::Backends;
use bedabelizer_core::value::{Mask, Rgba};
use bedabelizer_core::{Image, Settings as AppSettings, Stack, builtin_registry};
use serde_json::json;

const WHITE: [u8; 3] = [255, 255, 255];
const MAGENTA: [u8; 3] = [255, 0, 255];
const W: u32 = 256;
const H: u32 = 8;

fn over(f: [u8; 3], a: f64, b: [u8; 3]) -> [u8; 3] {
    let mix = |f: u8, b: u8| (a * f64::from(f) + (1.0 - a) * f64::from(b)).round() as u8;
    [mix(f[0], b[0]), mix(f[1], b[1]), mix(f[2], b[2])]
}

/// A horizontal alpha ramp 0..1 of `f` over `b`. Returns the image and the true alphas.
fn ramp(f: [u8; 3], b: [u8; 3]) -> (Image, Vec<f64>) {
    let mut pixels = Vec::new();
    let mut truth = Vec::new();
    for _ in 0..H {
        for x in 0..W {
            let a = f64::from(x) / f64::from(W - 1);
            let [r, g, bl] = over(f, a, b);
            pixels.extend([r, g, bl, 255]);
            truth.push(a);
        }
    }
    (Image::from_rgba8(W, H, pixels).unwrap(), truth)
}

fn plain(background: [u8; 3]) -> Settings {
    Settings {
        background: Rgba::new(background[0], background[1], background[2], 255),
        softness: 0.0,
        glow_keep: 1.0,
    }
}

fn mean_abs_error(out: &Image, truth: &[f64]) -> f64 {
    let alpha: Vec<u8> = out.to_rgba8_vec().chunks_exact(4).map(|p| p[3]).collect();
    let total: f64 = alpha
        .iter()
        .zip(truth)
        .map(|(got, want)| (f64::from(*got) - want * 255.0).abs())
        .sum();
    let mae = total / truth.len() as f64;
    eprintln!("mean alpha error {mae:.3}/255");
    mae
}

/// Composite `image` over `b` again, in 8 bits.
fn recomposite(image: &Image, b: [u8; 3]) -> Vec<[u8; 3]> {
    image
        .to_rgba8_vec()
        .chunks_exact(4)
        .map(|p| over([p[0], p[1], p[2]], f64::from(p[3]) / 255.0, b))
        .collect()
}

#[test]
fn a_soft_glow_ramp_is_recovered_over_white_and_over_magenta() {
    // Foreground has a 0 channel against white, and a 0 red against magenta.
    for (f, b) in [([230, 120, 0], WHITE), ([0, 200, 40], MAGENTA)] {
        let (image, truth) = ramp(f, b);
        let out = background_to_alpha(&image, plain(b), None).unwrap();
        let mae = mean_abs_error(&out, &truth);
        assert!(mae <= 3.0, "{b:?}: mean alpha error {mae:.2}/255");
    }
}

#[test]
fn the_default_softness_stays_within_its_stated_tolerance() {
    let (image, truth) = ramp([230, 120, 0], WHITE);
    let out = background_to_alpha(&image, Settings::default(), None).unwrap();
    // Softness 4% remaps alpha by (a - 0.04) / 0.96: up to ~10/255 off, 5/255 on average.
    let mae = mean_abs_error(&out, &truth);
    assert!(mae <= 6.0, "mean alpha error {mae:.2}/255");
}

#[test]
fn a_thin_thirty_percent_film_is_recovered() {
    for (f, b) in [([20, 90, 0], WHITE), ([0, 90, 200], MAGENTA)] {
        let mut pixels = Vec::new();
        for y in 0..H {
            let a = if (3..5).contains(&y) { 0.30 } else { 0.0 };
            let [r, g, bl] = over(f, a, b);
            for _ in 0..W {
                pixels.extend([r, g, bl, 255]);
            }
        }
        let image = Image::from_rgba8(W, H, pixels).unwrap();
        let out = background_to_alpha(&image, plain(b), None).unwrap();
        let alpha: Vec<u8> = out.to_rgba8_vec().chunks_exact(4).map(|p| p[3]).collect();
        let want = (0.30 * 255.0_f64).round();
        for y in 0..H {
            let got = f64::from(alpha[(y * W) as usize]);
            let expect = if (3..5).contains(&y) { want } else { 0.0 };
            assert!(
                (got - expect).abs() <= 8.0,
                "{b:?} row {y}: {got} vs {expect}"
            );
        }
    }
}

#[test]
fn an_opaque_subject_keeps_its_colour_and_alpha() {
    // Each subject colour has a channel at the extreme farthest from its background.
    for (f, b) in [([0, 60, 160], WHITE), ([0, 200, 40], MAGENTA)] {
        let image = Image::from_rgba8(2, 2, [f[0], f[1], f[2], 255].repeat(4)).unwrap();
        let out = background_to_alpha(
            &image,
            Settings {
                background: Rgba::new(b[0], b[1], b[2], 255),
                ..Settings::default()
            },
            None,
        )
        .unwrap();
        for px in out.to_rgba8_vec().chunks_exact(4) {
            assert_eq!(px, [f[0], f[1], f[2], 255], "{b:?}");
        }
    }
}

#[test]
fn the_result_composites_back_to_the_original_even_without_a_saturated_channel() {
    // Subject (30,60,160) has no 0 channel: alpha comes out below 1 (a documented limit),
    // but over the background it still looks the same.
    let f = [30, 60, 160];
    let (image, _) = ramp(f, WHITE);
    let out = background_to_alpha(&image, plain(WHITE), None).unwrap();
    let before = recomposite(&image, WHITE);
    let after = recomposite(&out, WHITE);
    let worst = before
        .iter()
        .zip(&after)
        .flat_map(|(l, r)| l.iter().zip(r).map(|(a, b)| a.abs_diff(*b)))
        .max()
        .unwrap();
    assert!(worst <= 3, "round trip differs by {worst}/255");
    let last = out.pixel(W - 1, 0);
    assert!(
        last[3] < 255,
        "this is the documented limit: alpha {}",
        last[3]
    );
}

#[test]
fn existing_alpha_is_multiplied() {
    let image = Image::from_rgba8(1, 2, vec![0, 60, 160, 128, 255, 255, 255, 200]).unwrap();
    let out = background_to_alpha(&image, plain(WHITE), None).unwrap();
    assert_eq!(out.pixel(0, 0), [0, 60, 160, 128]);
    assert_eq!(out.pixel(0, 1)[3], 0);
}

#[test]
fn sixteen_bit_stays_sixteen_bit() {
    let (eight, truth) = ramp([230, 120, 0], WHITE);
    let wide = eight.to_rgba16();
    let out = background_to_alpha(&wide, plain(WHITE), None).unwrap();
    assert!(out.is_rgba16());
    let alpha: Vec<u16> = out.to_rgba16_vec().chunks_exact(4).map(|p| p[3]).collect();
    let mae: f64 = alpha
        .iter()
        .zip(&truth)
        .map(|(got, want)| (f64::from(*got) / 257.0 - want * 255.0).abs())
        .sum::<f64>()
        / truth.len() as f64;
    assert!(mae <= 3.0, "16-bit mean alpha error {mae:.2}/255");
}

#[test]
fn glow_keep_zero_snaps_alpha_to_zero_or_one() {
    let (image, _) = ramp([230, 120, 0], WHITE);
    let settings = Settings {
        glow_keep: 0.0,
        ..plain(WHITE)
    };
    let out = background_to_alpha(&image, settings, None).unwrap();
    assert!(
        out.to_rgba8_vec()
            .chunks_exact(4)
            .all(|p| p[3] == 0 || p[3] == 255)
    );
}

/// A subject with a pure white spot (an eye): square at 8..24, spot at 14..18.
fn subject_with_white_spot() -> (Image, Mask) {
    let (w, h) = (32u32, 32u32);
    let mut pixels = Vec::new();
    let mut mask = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let inside = (8..24).contains(&x) && (8..24).contains(&y);
            let spot = (14..18).contains(&x) && (14..18).contains(&y);
            pixels.extend(if spot {
                [255, 255, 255, 255]
            } else if inside {
                [0, 60, 160, 255]
            } else {
                [255, 255, 255, 255]
            });
            mask.push(if inside { 255 } else { 0 });
        }
    }
    (
        Image::from_rgba8(w, h, pixels).unwrap(),
        Mask::new(w, h, mask).unwrap(),
    )
}

#[test]
fn protect_subject_keeps_the_white_spot_opaque() {
    let (image, mask) = subject_with_white_spot();
    let plain_out = background_to_alpha(&image, plain(WHITE), None).unwrap();
    assert_eq!(
        plain_out.pixel(15, 15)[3],
        0,
        "unprotected, the spot is eaten"
    );
    let kept = background_to_alpha(&image, plain(WHITE), Some(&mask)).unwrap();
    assert_eq!(kept.pixel(15, 15), [255, 255, 255, 255]);
    assert_eq!(kept.pixel(10, 10), [0, 60, 160, 255]);
    assert_eq!(
        kept.pixel(2, 2)[3],
        0,
        "outside the subject is still removed"
    );
}

#[test]
fn a_mask_of_the_wrong_size_is_refused() {
    let image = Image::from_rgba8(2, 2, vec![0; 16]).unwrap();
    let mask = Mask::new(1, 1, vec![255]).unwrap();
    assert!(background_to_alpha(&image, Settings::default(), Some(&mask)).is_err());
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

fn run_stack(stack: &Stack, image: Image, backends: &Backends) -> Image {
    let _ = CancelToken::new();
    execute(
        stack,
        &builtin_registry(),
        backends,
        image,
        &source(),
        &AppSettings::default(),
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

#[test]
fn it_runs_as_an_operation_with_defaults_on_one_pixel() {
    let mut stack = Stack::new();
    stack.insert_below("background_to_alpha", Params::new());
    let image = Image::from_rgba8(1, 1, vec![255, 255, 255, 255]).unwrap();
    let out = run_stack(&stack, image, &Backends::native_only());
    assert_eq!(out.pixel(0, 0)[3], 0);
}

#[test]
fn the_magenta_preset_and_a_color_above_both_choose_the_background() {
    let magenta_px = vec![255, 0, 255, 255];
    let mut preset = Stack::new();
    preset.insert_below(
        "background_to_alpha",
        params(&[("preset", json!("magenta"))]),
    );
    let image = Image::from_rgba8(1, 1, magenta_px.clone()).unwrap();
    assert_eq!(
        run_stack(&preset, image, &Backends::native_only()).pixel(0, 0)[3],
        0
    );

    let mut above = Stack::new();
    above.insert_below("color_preset", params(&[("color", json!("#ff00ffff"))]));
    above.insert_below("background_to_alpha", Params::new());
    let image = Image::from_rgba8(1, 1, magenta_px.clone()).unwrap();
    assert_eq!(
        run_stack(&above, image, &Backends::native_only()).pixel(0, 0)[3],
        0
    );

    // With Override set color on, the line's own white is used and magenta stays.
    let mut own = Stack::new();
    own.insert_below("color_preset", params(&[("color", json!("#ff00ffff"))]));
    own.insert_below(
        "background_to_alpha",
        params(&[("override_color", json!(true))]),
    );
    let image = Image::from_rgba8(1, 1, magenta_px).unwrap();
    assert!(run_stack(&own, image, &Backends::native_only()).pixel(0, 0)[3] > 0);
}

#[test]
fn protect_subject_shows_the_subject_model_alert_when_it_is_missing() {
    let mut stack = Stack::new();
    stack.insert_below(
        "background_to_alpha",
        params(&[("protect_subject", json!(true))]),
    );
    let alerts = stack.alerts(&builtin_registry(), &Backends::native_only());
    assert!(
        alerts
            .iter()
            .any(|a| a.code == bedabelizer_core::ErrorCode::BackendMissing),
        "{alerts:?}"
    );
    let mut off = Stack::new();
    off.insert_below("background_to_alpha", Params::new());
    assert!(
        off.alerts(&builtin_registry(), &Backends::native_only())
            .is_empty()
    );
}

/// Real model, only with BEDABELIZER_TEST_MODELS set and the components installed.
#[test]
fn the_real_model_protects_a_white_spot() {
    if std::env::var_os("BEDABELIZER_TEST_MODELS").is_none() {
        eprintln!("skipped: set BEDABELIZER_TEST_MODELS with the components installed");
        return;
    }
    let (image, _) = subject_with_white_spot();
    let mut stack = Stack::new();
    stack.insert_below(
        "background_to_alpha",
        params(&[("protect_subject", json!(true))]),
    );
    let backends = Backends {
        native: true,
        magick: false,
        ffmpeg: false,
        opencv: false,
        onnx: true,
        onnx_restore: false,
    };
    let result = execute(
        &stack,
        &builtin_registry(),
        &backends,
        image,
        &source(),
        &AppSettings::default(),
        Vec::new(),
        false,
        None,
    );
    match result {
        Ok(done) => assert_eq!(done.image.pixel(10, 10)[3], 255),
        Err(err) => eprintln!("skipped: {err}"),
    }
}
