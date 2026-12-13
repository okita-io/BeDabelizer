//! Restore / upscale (AI): components, licences, visibility, alerts, and (opt-in) the real
//! models. The opt-in tests run only with `BEDABELIZER_TEST_MODELS` set and the models
//! installed in `BEDABELIZER_COMPONENTS`; CI never downloads a model.

use std::path::PathBuf;

use bedabelizer_core::cancel::CancelToken;
use bedabelizer_core::components::{self, Id};
use bedabelizer_core::params::Params;
use bedabelizer_core::pipeline::{SourceInfo, execute};
use bedabelizer_core::registry::{Backends, Category};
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

fn params(pairs: &[(&'static str, serde_json::Value)]) -> Params {
    let mut params = Params::new();
    for (key, value) in pairs {
        params.insert(*key, value.clone());
    }
    params
}

fn restoring_backends() -> Backends {
    Backends {
        onnx_restore: true,
        ..Backends::native_only()
    }
}

fn run(stack: &Stack, image: Image) -> bedabelizer_core::Result<Image> {
    execute(
        stack,
        &builtin_registry(),
        &restoring_backends(),
        image,
        &source(),
        &Settings::default(),
        Vec::new(),
        false,
        None,
    )
    .map(|done| done.image)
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
fn the_restoration_models_are_components_with_pinned_sizes_and_licences() {
    for (id, bytes, license, text) in [
        (
            "realcugan_2x",
            5_167_060_u64,
            "MIT",
            "Copyright (c) 2022 bilibili",
        ),
        (
            "realcugan_4x",
            5_658_183,
            "MIT",
            "Permission is hereby granted",
        ),
        (
            "realesrgan_x4",
            67_051_616,
            "BSD-3-Clause",
            "Copyright (c) 2021, Xintao Wang",
        ),
    ] {
        assert!(Id::ALL.contains(&Id::parse(id).unwrap()));
        if id.starts_with("realcugan") && !components::SHOW_REALCUGAN {
            // Hidden from Settings (SHOW_REALCUGAN); the pinned details are checked again
            // when it is switched back on.
            assert!(!Id::parse(id).unwrap().listed(), "{id}");
            continue;
        }
        let entry = entry(id);
        assert_eq!(entry["group"], "Image restoration", "{id}");
        assert_eq!(entry["download_bytes"], bytes, "{id}");
        assert_eq!(entry["license"], license, "{id}");
        assert!(
            entry["license_text"].as_str().unwrap().contains(text),
            "{id}"
        );
        let source = entry["source"].as_str().unwrap();
        if id.starts_with("realcugan") {
            // Exported from bilibili's licensed sources; pinned by checksum, not hosted yet,
            // so the panel shows why it cannot be downloaded and never fetches the unlicensed
            // conversion.
            assert_eq!(source, "", "{id}");
            assert!(
                entry["unavailable"]
                    .as_str()
                    .unwrap()
                    .contains("not published")
            );
            assert!(
                !text.is_empty()
                    && entry["license_text"]
                        .as_str()
                        .unwrap()
                        .contains("updated_weights.zip")
            );
        } else {
            assert!(source.starts_with("https://huggingface.co/"), "{id}");
        }
    }
    // Folder names carry the pinned revision.
    assert_eq!(Id::RealCugan2x.version(), "b680c4a");
    assert_eq!(Id::RealEsrganX4.version(), "09f741b");
}

#[test]
fn the_operation_is_hidden_until_a_restoration_model_is_ready() {
    let registry = builtin_registry();
    let listed = |backends: Backends| {
        registry
            .list(backends)
            .iter()
            .any(|spec| spec.id == "restore_upscale")
    };
    assert!(!listed(Backends::native_only()));
    // A mask model and the runtime alone do not make it available.
    assert!(!listed(Backends {
        onnx: true,
        ..Backends::native_only()
    }));
    assert!(listed(restoring_backends()));
    let spec = registry.spec("restore_upscale").unwrap();
    assert_eq!(spec.category, Category::Filters);
    assert!(spec.changes_geometry);
}

#[test]
fn a_stack_without_a_model_shows_the_restoration_alert() {
    let registry = builtin_registry();
    let mut stack = Stack::new();
    stack.insert_below("restore_upscale", Params::new());
    // Registry listing hides it, but a saved stack still names it.
    let alerts = stack.alerts(&registry, &Backends::native_only());
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    let text = format!("{alerts:?}");
    assert!(text.contains("image restoration (download a model in Settings, Components)"));
    assert!(
        text.contains("E_BACKEND_MISSING") || text.contains("BackendMissing"),
        "{text}"
    );
}

#[test]
fn an_unsupported_model_and_scale_pair_is_an_alert_before_anything_runs() {
    let registry = builtin_registry();
    let mut stack = Stack::new();
    stack.insert_below(
        "restore_upscale",
        params(&[("model", json!("realesrgan")), ("scale", json!("2"))]),
    );
    let alerts = stack.alerts(&registry, &restoring_backends());
    let text = format!("{alerts:?}");
    assert!(text.contains("does not do 2x"), "{text}");
}

// ---- Opt-in: the real models -------------------------------------------------------

fn models_enabled(ids: &[Id]) -> bool {
    if std::env::var_os("BEDABELIZER_TEST_MODELS").is_none() {
        eprintln!("skipped: set BEDABELIZER_TEST_MODELS with the components installed");
        return false;
    }
    let ready = components::installed(Id::OnnxRuntime).is_some()
        && ids.iter().all(|id| components::installed(*id).is_some());
    if !ready {
        eprintln!("skipped: a needed component is not installed");
    }
    ready
}

/// A soft gradient with a dark square and a thin line, so there is something to restore.
fn picture(width: u32, height: u32) -> Image {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let inside =
                (width / 4..width / 2).contains(&x) && (height / 4..height / 2).contains(&y);
            let line = y == height * 3 / 4;
            let base = [(x * 255 / width) as u8, (y * 255 / height) as u8, 140];
            let px = if inside {
                [30, 40, 90]
            } else if line {
                [250, 250, 250]
            } else {
                base
            };
            pixels.extend([px[0], px[1], px[2], 255]);
        }
    }
    Image::from_rgba8(width, height, pixels).unwrap()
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

fn restore(model: &str, scale: &str, tile: &str, strength: f64, image: Image) -> Image {
    // An alert would skip the line and return the picture unchanged; fail loudly instead.
    let mut check = Stack::new();
    check.insert_below(
        "restore_upscale",
        params(&[
            ("model", json!(model)),
            ("scale", json!(scale)),
            ("tile", json!(tile)),
        ]),
    );
    assert!(
        check
            .alerts(&builtin_registry(), &restoring_backends())
            .is_empty()
    );
    let mut stack = Stack::new();
    stack.insert_below(
        "restore_upscale",
        params(&[
            ("model", json!(model)),
            ("scale", json!(scale)),
            ("tile", json!(tile)),
            ("strength", json!(strength)),
        ]),
    );
    run(&stack, image).unwrap()
}

#[test]
fn real_cugan_doubles_a_test_pattern_and_strength_changes_the_result() {
    if !models_enabled(&[Id::RealCugan2x]) {
        return;
    }
    let out = restore("realcugan", "2", "auto", 1.0, picture(64, 64));
    assert_eq!((out.width(), out.height()), (128, 128));
    let weak = restore("realcugan", "2", "auto", 0.0, picture(64, 64));
    let strong = restore("realcugan", "2", "auto", 1.5, picture(64, 64));
    let difference = mean_abs_diff(&weak, &strong);
    eprintln!("strength 0 against 1.5: mean difference {difference:.3}");
    assert!(difference > 0.05, "strength has no effect: {difference}");
}

#[test]
fn real_cugan_tiled_matches_single_pass() {
    if !models_enabled(&[Id::RealCugan2x]) {
        return;
    }
    let single = restore("realcugan", "2", "512", 1.0, picture(300, 200));
    let tiled = restore("realcugan", "2", "128", 1.0, picture(300, 200));
    let difference = mean_abs_diff(&single, &tiled);
    eprintln!("Real-CUGAN 2x, 128 px tiles against one pass: mean difference {difference:.4}");
    assert!(
        difference < 1.0,
        "tiling changes the picture by {difference}"
    );
    // The first tile boundary: cores are 128 - 2 * 18 = 92 input pixels, so output column
    // 184. Compare the columns around it separately from the rest of the picture.
    let (a, b) = (single.to_rgba8_vec(), tiled.to_rgba8_vec());
    let width = single.width() as usize;
    let (mut seam, mut count) = (0u64, 0u64);
    for y in 0..single.height() as usize {
        for x in 182..186 {
            for c in 0..3 {
                let at = (y * width + x) * 4 + c;
                seam += u64::from(a[at].abs_diff(b[at]));
                count += 1;
            }
        }
    }
    let seam = seam as f64 / count as f64;
    eprintln!("Real-CUGAN 2x seam columns 182..186: mean difference {seam:.4}");
    assert!(seam < 2.0, "seam differs by {seam}");
}

#[test]
fn real_cugan_4x_and_alpha_work() {
    if !models_enabled(&[Id::RealCugan4x]) {
        return;
    }
    let mut image = picture(48, 32);
    // Transparent right half with garbage colour underneath.
    let mut pixels = image.to_rgba8_vec();
    for y in 0..32usize {
        for x in 24..48usize {
            let at = (y * 48 + x) * 4;
            pixels[at..at + 4].copy_from_slice(&[0, 255, 0, 0]);
        }
    }
    image = Image::from_rgba8(48, 32, pixels).unwrap();
    let out = restore("realcugan", "4", "auto", 1.0, image);
    assert_eq!((out.width(), out.height()), (192, 128));
    assert_eq!(out.pixel(190, 64)[3], 0);
    assert_eq!(out.pixel(10, 64)[3], 255);
    // No green from under the transparent half reaches the opaque side of the edge.
    let edge = out.pixel(90, 64);
    assert!(
        edge[1] < 230 || edge[0] > 20,
        "edge pixel {edge:?} took the hidden colour"
    );
}

#[test]
fn real_esrgan_tiled_matches_single_pass() {
    if !models_enabled(&[Id::RealEsrganX4]) {
        return;
    }
    let single = restore("realesrgan", "4", "256", 1.0, picture(120, 80));
    assert_eq!((single.width(), single.height()), (480, 320));
    let tiled = restore("realesrgan", "4", "128", 1.0, picture(120, 80));
    let difference = mean_abs_diff(&single, &tiled);
    eprintln!("Real-ESRGAN 4x, 128 px tiles against one pass: mean difference {difference:.4}");
    assert!(
        difference < 1.0,
        "tiling changes the picture by {difference}"
    );
}

#[test]
fn a_cancel_during_a_tiled_run_returns_the_cancel_code_quickly() {
    if !models_enabled(&[Id::RealCugan2x]) {
        return;
    }
    let dir =
        std::env::temp_dir().join(format!("bedabelizer-restore-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("big.png");
    let big = picture(1200, 800);
    image::RgbaImage::from_raw(1200, 800, big.to_rgba8_vec())
        .unwrap()
        .save(&path)
        .unwrap();
    let token = CancelToken::new();
    let stopper = token.clone();
    // Many small tiles, so the run is long enough to stop part way.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        stopper.cancel();
        bedabelizer_core::interrupt_model();
    });
    let mut stack = Stack::new();
    stack.insert_below(
        "restore_upscale",
        params(&[("scale", json!("2")), ("tile", json!("128"))]),
    );
    let started = std::time::Instant::now();
    let result = bedabelizer_core::preview::render(
        &mut bedabelizer_core::preview::PreviewCache::new(64 << 20),
        &stack,
        &builtin_registry(),
        &restoring_backends(),
        &Settings::default(),
        &path,
        Some(0),
        bedabelizer_core::preview::Quality::Full,
        &token,
    );
    let took = started.elapsed();
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("cancelled run ended after {took:?}");
    let err = result.unwrap_err();
    assert_eq!(err.code.as_str(), "E_CANCELLED", "{err:?}");
    assert!(took.as_millis() < 3500, "cancel took {took:?}");
}

#[test]
fn the_progress_line_follows_tiles_and_core_ml_follows_the_settings_switch() {
    if !models_enabled(&[Id::RealCugan2x]) {
        return;
    }
    let coreml_on = components::choices().coreml && std::env::consts::OS == "macos";
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, bool, String)>::new()));
    let poller = {
        let (stop, seen) = (stop.clone(), seen.clone());
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                if let Some(status) = bedabelizer_core::model_status() {
                    let entry = (
                        status["stage"].as_str().unwrap_or("").to_owned(),
                        status["coreml"].as_bool().unwrap_or(false),
                        status["text"].as_str().unwrap_or("").to_owned(),
                    );
                    let mut seen = seen.lock().unwrap();
                    if seen.last().map(|last| &last.0) != Some(&entry.0) {
                        seen.push(entry);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        })
    };
    let started = std::time::Instant::now();
    let _ = restore("realcugan", "2", "128", 1.0, picture(300, 200));
    eprintln!(
        "run took {:?} (Core ML switch on: {coreml_on})",
        started.elapsed()
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    poller.join().unwrap();
    let seen = seen.lock().unwrap();
    eprintln!("stages seen: {seen:?}");
    assert!(
        seen.iter()
            .any(|(stage, _, text)| stage == "restoring" && text.starts_with("Restoring tile"))
    );
    assert!(seen.iter().all(|(_, coreml, _)| *coreml == coreml_on));
}
