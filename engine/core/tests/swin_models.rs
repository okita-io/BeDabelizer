//! SwinIR and Swin2SR in Restore / upscale (AI): components, licences, Auto never picking
//! them, alerts, and (opt-in) the real models. The opt-in tests run only with
//! `BEDABELIZER_TEST_MODELS` set and the models installed in `BEDABELIZER_COMPONENTS`; CI
//! never downloads a model.

use std::path::PathBuf;
use std::time::Instant;

use bedabelizer_core::components::{self, Id};
use bedabelizer_core::params::Params;
use bedabelizer_core::pipeline::{SourceInfo, execute};
use bedabelizer_core::registry::Backends;
use bedabelizer_core::{Image, Settings, Stack, builtin_registry};
use serde_json::json;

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

fn line(model: &str, scale: &str, tile: &str) -> Params {
    let mut params = Params::new();
    params.insert("model", json!(model));
    params.insert("scale", json!(scale));
    params.insert("tile", json!(tile));
    params
}

fn backends() -> Backends {
    Backends {
        onnx_restore: true,
        ..Backends::native_only()
    }
}

fn entry(id: &str) -> serde_json::Value {
    components::status_json(&|_| None)["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not listed"))
        .clone()
}

#[test]
fn both_models_are_pinned_components_with_licence_texts() {
    for (id, bytes, version, text, host) in [
        (
            "swinir_real_x4",
            61_316_800_u64,
            "63b5441",
            "Copyright [2021] [SwinIR Authors]",
            "https://huggingface.co/rocca/swin-ir-onnx/resolve/63b544155ac155a196d4867324f851617d799103/",
        ),
        (
            "swin2sr_real_x4",
            52_772_645,
            "d0e9926",
            "caidas/swin2SR-realworld-sr-x4-64-bsrgan-psnr",
            "https://huggingface.co/Xenova/swin2SR-realworld-sr-x4-64-bsrgan-psnr/resolve/d0e9926970c93e472ce2392373d72597fc849027/",
        ),
    ] {
        let parsed = Id::parse(id).unwrap();
        assert!(Id::ALL.contains(&parsed) && parsed.is_restoration() && parsed.listed());
        assert_eq!(parsed.version(), version, "{id}");
        let entry = entry(id);
        assert_eq!(entry["group"], "Image restoration", "{id}");
        assert_eq!(entry["download_bytes"], bytes, "{id}");
        assert_eq!(entry["license"], "Apache-2.0", "{id}");
        let licence = entry["license_text"].as_str().unwrap();
        assert!(licence.contains("Apache License"), "{id}");
        assert!(licence.contains(text), "{id}");
        // Both the code licence and the weights licence are in the text.
        assert!(
            licence.contains("Weights:") && licence.contains("Code:"),
            "{id}"
        );
        assert!(entry["source"].as_str().unwrap().starts_with(host), "{id}");
        assert!(entry["unavailable"].is_null(), "{id} must be downloadable");
    }
}

#[test]
fn auto_never_picks_them_and_a_named_model_alerts_until_installed() {
    let registry = builtin_registry();
    for model in ["swinir", "swin2sr"] {
        let mut stack = Stack::new();
        stack.insert_below("restore_upscale", line(model, "4", "auto"));
        let text = format!("{:?}", stack.alerts(&registry, &backends()));
        assert!(text.contains("is not downloaded"), "{model}: {text}");
        let mut stack = Stack::new();
        stack.insert_below("restore_upscale", line(model, "2", "auto"));
        let text = format!("{:?}", stack.alerts(&registry, &backends()));
        assert!(text.contains("does not do 2x"), "{model}: {text}");
    }
    let spec = registry.spec("restore_upscale").unwrap();
    let model = spec.params.iter().find(|p| p.key == "model").unwrap();
    let text = format!("{model:?}");
    assert!(
        text.contains("swinir") && text.contains("swin2sr"),
        "{text}"
    );
}

// ---- Opt-in: the real models -------------------------------------------------------

fn enabled(id: Id) -> bool {
    if std::env::var_os("BEDABELIZER_TEST_MODELS").is_none() {
        eprintln!("skipped: set BEDABELIZER_TEST_MODELS with the components installed");
        return false;
    }
    let ready =
        components::installed(Id::OnnxRuntime).is_some() && components::installed(id).is_some();
    if !ready {
        eprintln!("skipped: a needed component is not installed");
    }
    ready
}

/// A soft gradient with a dark square and a thin line.
fn picture(width: u32, height: u32) -> Image {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let inside =
                (width / 4..width / 2).contains(&x) && (height / 4..height / 2).contains(&y);
            let px = if inside {
                [30, 40, 90]
            } else if y == height * 3 / 4 {
                [250, 250, 250]
            } else {
                [(x * 255 / width) as u8, (y * 255 / height) as u8, 140]
            };
            pixels.extend([px[0], px[1], px[2], 255]);
        }
    }
    Image::from_rgba8(width, height, pixels).unwrap()
}

fn restore(model: &str, tile: &str, image: Image) -> Image {
    let mut stack = Stack::new();
    stack.insert_below("restore_upscale", line(model, "4", tile));
    assert!(stack.alerts(&builtin_registry(), &backends()).is_empty());
    execute(
        &stack,
        &builtin_registry(),
        &backends(),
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

fn mean_abs_diff(a: &Image, b: &Image) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let (a, b) = (a.to_rgba8_vec(), b.to_rgba8_vec());
    let total: u64 = a
        .iter()
        .zip(&b)
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    total as f64 / a.len() as f64
}

fn check_model(model: &str, id: Id) {
    if !enabled(id) {
        return;
    }
    // 75 x 51 is not a multiple of 8: tiles are padded and cropped.
    let start = Instant::now();
    let out = restore(model, "auto", picture(75, 51));
    eprintln!("{model}: 75 x 51 in {:.1?}", start.elapsed());
    assert_eq!((out.width(), out.height()), (300, 204));
    // Tiled against one pass.
    let single = restore(model, "256", picture(120, 80));
    let start = Instant::now();
    let tiled = restore(model, "128", picture(120, 80));
    eprintln!("{model}: 120 x 80 in 128 px tiles {:.1?}", start.elapsed());
    let difference = mean_abs_diff(&single, &tiled);
    eprintln!("{model} 4x, 128 px tiles against one pass: mean difference {difference:.4}");
    assert!(
        difference < 2.0,
        "tiling changes the picture by {difference}"
    );
}

#[test]
fn swinir_runs_tiled_and_matches_a_single_pass() {
    check_model("swinir", Id::SwinIrRealX4);
}

#[test]
fn swin2sr_runs_tiled_and_matches_a_single_pass() {
    check_model("swin2sr", Id::Swin2SrRealX4);
}

/// Timing and memory: `BEDABELIZER_SWIN_BENCH=<model>:<tile>` runs one 4x pass over a
/// 384 x 384 picture and prints the time. Wrap the test binary in `/usr/bin/time -l` for the
/// peak memory. Used for the numbers in docs/restoration-plan.md.
#[test]
fn bench_one_pass() {
    let Ok(spec) = std::env::var("BEDABELIZER_SWIN_BENCH") else {
        return;
    };
    let (model, tile) = spec.split_once(':').unwrap();
    let id = if model == "swinir" {
        Id::SwinIrRealX4
    } else {
        Id::Swin2SrRealX4
    };
    if !enabled(id) {
        return;
    }
    let start = Instant::now();
    let out = restore(model, tile, picture(384, 384));
    eprintln!(
        "BENCH {model} tile {tile}: 384 x 384 -> {} x {} in {:.2?}",
        out.width(),
        out.height(),
        start.elapsed()
    );
}
