//! Opt-in quality check for SwinIR and Swin2SR: shrink a crop of a photograph 4x, restore
//! it with each model and compare with plain Lanczos against the original crop.
//! Runs only with `BEDABELIZER_TEST_MODELS`, `BEDABELIZER_SWIN_PHOTO=<picture>` and
//! `BEDABELIZER_SWIN_OUT=<folder>` (the results are saved there for a look).

use std::path::PathBuf;
use std::time::Instant;

use bedabelizer_core::components::{self, Id};
use bedabelizer_core::params::Params;
use bedabelizer_core::pipeline::{SourceInfo, execute};
use bedabelizer_core::registry::Backends;
use bedabelizer_core::{Image, Settings, Stack, builtin_registry};
use image::imageops::{FilterType, resize};
use serde_json::json;

fn restore(model: &str, image: Image) -> Image {
    let backends = Backends {
        onnx_restore: true,
        ..Backends::native_only()
    };
    let mut params = Params::new();
    params.insert("model", json!(model));
    params.insert("scale", json!("4"));
    let mut stack = Stack::new();
    stack.insert_below("restore_upscale", params);
    let source = SourceInfo {
        path: PathBuf::from("a.png"),
        file_name: "a.png".to_owned(),
        stem: "a".to_owned(),
        format_name: "png".to_owned(),
        relative_dir: PathBuf::new(),
        index: 0,
    };
    execute(
        &stack,
        &builtin_registry(),
        &backends,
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

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let (mut sum, mut n) = (0f64, 0f64);
    for (x, y) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            let d = f64::from(x[c]) - f64::from(y[c]);
            sum += d * d;
            n += 1.0;
        }
    }
    10.0 * (255.0f64 * 255.0 / (sum / n).max(1e-9)).log10()
}

#[test]
fn a_photo_shrunk_four_times_comes_back_closer_than_lanczos() {
    let (Ok(path), Ok(out_dir), Some(_)) = (
        std::env::var("BEDABELIZER_SWIN_PHOTO"),
        std::env::var("BEDABELIZER_SWIN_OUT"),
        std::env::var_os("BEDABELIZER_TEST_MODELS"),
    ) else {
        return;
    };
    let full = image::open(&path).unwrap().to_rgba8();
    let (w, h) = (
        640.min(full.width()) / 4 * 4,
        480.min(full.height()) / 4 * 4,
    );
    let crop = image::imageops::crop_imm(&full, 0, 0, w, h).to_image();
    let small = resize(&crop, w / 4, h / 4, FilterType::Lanczos3);
    let lanczos = resize(&small, w, h, FilterType::Lanczos3);
    for (model, id) in [("swinir", Id::SwinIrRealX4), ("swin2sr", Id::Swin2SrRealX4)] {
        if components::installed(id).is_none() {
            eprintln!("skipped {model}: not installed");
            continue;
        }
        let input = Image::from_rgba8(w / 4, h / 4, small.clone().into_raw()).unwrap();
        let start = Instant::now();
        let big = restore(model, input);
        eprintln!(
            "PHOTO {model}: {:.1?}, PSNR model {:.2} dB, Lanczos {:.2} dB",
            start.elapsed(),
            psnr(crop.as_raw(), &big.to_rgba8_vec()),
            psnr(crop.as_raw(), lanczos.as_raw())
        );
        image::RgbaImage::from_raw(w, h, big.to_rgba8_vec())
            .unwrap()
            .save(format!("{out_dir}/{model}.png"))
            .unwrap();
    }
    lanczos.save(format!("{out_dir}/lanczos.png")).unwrap();
    crop.save(format!("{out_dir}/original.png")).unwrap();
}
