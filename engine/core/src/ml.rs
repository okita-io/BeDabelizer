//! Background removal with BiRefNet, run by ONNX Runtime on this computer.
//!
//! The runtime library and the models are downloaded components (see `components`). The
//! runtime is loaded the first time a model runs. A loaded model stays in memory while it
//! is in use and is dropped after a minute without use, because BiRefNet holds several
//! gigabytes while loaded.
//!
//! The model sees the picture at 1024 × 1024, as in the BiRefNet reference code. Its mask
//! is scaled back to the picture's size with a bilinear filter.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use image::{GrayImage, RgbImage, imageops::FilterType};
use ort::session::Session;
use ort::session::builder::AutoDevicePolicy;
use ort::session::{NoSelectedOutputs, RunOptions};
use ort::value::TensorRef;
use serde_json::{Value, json};

use crate::components::{self, Id};
use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::value::Mask;

const SIDE: u32 = 1024;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
/// Pick the full model by default from this much memory.
const FULL_MODEL_MEMORY: u64 = 15 * 1024 * 1024 * 1024;
/// Shown while Core ML compiles the model. The compile is not cached (see `load`), so it
/// is not "first run only": it repeats whenever the model is loaded again.
const COREML_NOTE: &str =
    "Core ML compiles the model each time it loads, which can take several minutes";
/// After this long in the Core ML compile the line also says how to switch Core ML off.
const COREML_LONG: u64 = 180;
const COREML_LONG_NOTE: &str = "Taking unusually long: turn off \"Use the Neural Engine (Core ML)\" in Settings to use the CPU instead";
const IDLE: Duration = Duration::from_secs(60);

/// The runtime and at least one model are installed.
#[must_use]
pub fn ready() -> bool {
    components::installed(Id::OnnxRuntime).is_some()
        && (components::installed(Id::BiRefNetLite).is_some()
            || components::installed(Id::BiRefNet).is_some()
            || components::installed(Id::Ben3).is_some())
}

/// The model file for a "model" setting: `auto`, `lite`, `full` or `ben3`. Auto never picks BEN3.
pub fn pick_model(choice: &str) -> Result<PathBuf> {
    let lite = components::installed(Id::BiRefNetLite);
    let full = components::installed(Id::BiRefNet);
    let ben3 = components::installed(Id::Ben3);
    let missing = |name: &str| {
        EngineError::new(
            ErrorCode::BackendMissing,
            format!("the {name} model is not downloaded (Settings, Components)"),
        )
    };
    match choice {
        "lite" => lite.ok_or_else(|| missing("BiRefNet Lite")),
        "full" => full.ok_or_else(|| missing("BiRefNet")),
        "ben3" => ben3.ok_or_else(|| missing("BEN3")),
        _ => {
            let roomy = components::memory_bytes().is_some_and(|bytes| bytes >= FULL_MODEL_MEMORY);
            match (full, lite) {
                (Some(full), _) if roomy => Ok(full),
                (_, Some(lite)) => Ok(lite),
                (Some(full), None) => Ok(full),
                (None, None) => Err(missing("background-removal")),
            }
        }
    }
}

fn failed(err: impl std::fmt::Display) -> EngineError {
    EngineError::new(ErrorCode::BackendFailed, format!("ONNX Runtime: {err}"))
}

fn environment() -> Result<&'static ort::environment::Environment> {
    // Only a successful start is remembered. A missing library or a bad file must be
    // tried again after the user downloads or replaces it. Two threads must not each
    // load the runtime.
    static ENV: OnceLock<ort::environment::Environment> = OnceLock::new();
    static STARTING: Mutex<()> = Mutex::new(());
    if let Some(env) = ENV.get() {
        return Ok(env);
    }
    let _starting = STARTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(env) = ENV.get() {
        return Ok(env);
    }
    let library = components::installed(Id::OnnxRuntime).ok_or_else(|| {
        EngineError::new(
            ErrorCode::BackendMissing,
            "ONNX Runtime is not downloaded (Settings, Components)",
        )
    })?;
    let env = ort::init_from(&library)
        .map_err(|err| EngineError::new(ErrorCode::BackendMissing, format!("ONNX Runtime: {err}")))?
        .with_name("BeDabelizer")
        .build()
        .map_err(failed)?;
    let _ = ENV.set(env);
    ENV.get().ok_or_else(|| failed("did not start"))
}

/// What the model is doing now, for the progress line. Read without any session lock, so
/// the window can ask while a load or a run holds the model.
struct Working {
    stage: Stage,
    coreml: bool,
    model_bytes: u64,
    began: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Runtime,
    Reading,
    Compiling,
    Running,
    /// A restoration model is working through tile `done` of `total` (counted from 1).
    Restoring {
        done: u32,
        total: u32,
    },
}

static WORKING: Mutex<Option<Working>> = Mutex::new(None);

fn working() -> std::sync::MutexGuard<'static, Option<Working>> {
    WORKING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Clears the progress line when the model work ends, even on an error.
struct Done;

impl Drop for Done {
    fn drop(&mut self) {
        *working() = None;
    }
}

fn set_stage(stage: Stage) {
    if let Some(now) = working().as_mut() {
        now.stage = stage;
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes + 500_000) / 1_000_000)
}

/// What the AI model is doing right now, or `None` when it is idle. `elapsed_secs` counts
/// from the start of the model work (runtime, load and run together).
#[must_use]
pub fn status() -> Option<Value> {
    let guard = working();
    let now = guard.as_ref()?;
    let size = megabytes(now.model_bytes);
    let (id, text) = match now.stage {
        Stage::Runtime => ("runtime", "Loading ONNX Runtime".to_owned()),
        Stage::Reading => ("reading", format!("Reading the model ({size})")),
        Stage::Compiling => {
            let long = if now.began.elapsed().as_secs() >= COREML_LONG {
                format!(". {COREML_LONG_NOTE}")
            } else {
                String::new()
            };
            (
                "compiling",
                format!("Compiling the model for Core ML ({size}). {COREML_NOTE}{long}"),
            )
        }
        Stage::Running => ("running", "Running the model".to_owned()),
        Stage::Restoring { done, total } => {
            ("restoring", format!("Restoring tile {done} of {total}"))
        }
    };
    Some(json!({
        "stage": id,
        "text": text,
        "coreml": now.coreml,
        "elapsed_secs": now.began.elapsed().as_secs(),
    }))
}

static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// Drop the loaded model after a minute without use.
fn start_reaper() {
    static REAPER: Once = Once::new();
    REAPER.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("bedabelizer-model-reaper".to_owned())
            .spawn(|| {
                loop {
                    std::thread::sleep(Duration::from_secs(10));
                    let mut loaded = LOADED
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if loaded.as_ref().is_some_and(|l| l.used.elapsed() > IDLE) {
                        *loaded = None;
                    }
                }
            });
    });
}

fn load(
    env: &'static ort::environment::Environment,
    model: &Path,
    coreml: bool,
) -> Result<Session> {
    // Core ML can be much faster on Apple silicon but compiles the model while it loads.
    // The auto device policy gives no way to set the Core ML cache folder, so the compile
    // is not cached and repeats on every load. The CPU path is the one that always works.
    let policy = if coreml {
        AutoDevicePolicy::MaxEfficiency
    } else {
        AutoDevicePolicy::PreferCPU
    };
    Session::builder(env)
        .map_err(failed)?
        .with_auto_device(policy)
        .map_err(|err| failed(err.to_string()))?
        .commit_from_file(model)
        .map_err(failed)
}

/// The model run in flight, so another thread can ask it to stop.
static RUNNING: Mutex<Option<Arc<RunOptions<NoSelectedOutputs>>>> = Mutex::new(None);

/// Ask the model run in flight to stop at its next safe point. It then fails with the
/// cancel code. Does nothing when no run is in flight. Never waits for the model, so
/// it is safe to call while a run holds the model lock.
///
/// shortcut: ONNX Runtime stops between graph nodes, not inside one, so the stop can
/// lag by the slowest node (tens of milliseconds to a second on BEN3, CPU).
pub fn interrupt() {
    if let Some(run) = RUNNING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
    {
        let _ = run.terminate();
    }
}

/// A model held by the runner. `run` is the one way to call it.
pub(crate) struct Loaded {
    model: PathBuf,
    coreml: bool,
    session: Session,
    used: Instant,
}

impl Loaded {
    /// One model call. Registers the run so `interrupt()` can stop it, and reports a stop
    /// as the cancel code.
    pub(crate) fn run<T>(
        &mut self,
        call: impl FnOnce(&mut Session, &RunOptions<NoSelectedOutputs>) -> Result<T>,
    ) -> Result<T> {
        self.used = Instant::now();
        // Register before the last check: a cancel lands either here (terminate) or in the
        // check, never between.
        let options = Arc::new(RunOptions::new().map_err(failed)?);
        *RUNNING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&options));
        let ran = crate::cancel::check_current().and_then(|()| {
            let result = call(&mut self.session, &options);
            // A terminated run is an error from the runtime; report it as a cancel.
            match (result, crate::cancel::check_current()) {
                (_, Err(cancelled)) => Err(cancelled),
                (result, Ok(())) => result,
            }
        });
        *RUNNING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.used = Instant::now();
        ran
    }
}

/// Load `model` (or reuse it when it is the one already loaded) and call `work` with it
/// while no other model call can run. One model stays resident: a different one evicts it.
/// The progress line follows the load; `work` may move it on with `set_tile_progress`.
pub(crate) fn with_model<T>(
    model: &Path,
    work: impl FnOnce(&mut Loaded) -> Result<T>,
) -> Result<T> {
    let coreml = components::choices().coreml && std::env::consts::OS == "macos";
    let mut guard = LOADED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let reuse = guard
        .as_ref()
        .is_some_and(|l| l.model == model && l.coreml == coreml);
    *working() = Some(Working {
        stage: if reuse {
            Stage::Running
        } else {
            Stage::Runtime
        },
        coreml,
        model_bytes: std::fs::metadata(model).map_or(0, |meta| meta.len()),
        began: Instant::now(),
    });
    let _done = Done;
    if !reuse {
        // Free the old model before loading the next one; two at once may not fit.
        *guard = None;
        let env = environment()?;
        // The load is one call into the runtime, so the stage is the one it spends its
        // time in: Core ML compiles the model while it loads.
        set_stage(if coreml {
            Stage::Compiling
        } else {
            Stage::Reading
        });
        *guard = Some(Loaded {
            model: model.to_path_buf(),
            coreml,
            session: load(env, model, coreml)?,
            used: Instant::now(),
        });
        start_reaper();
        set_stage(Stage::Running);
    }
    let loaded = guard.as_mut().ok_or_else(|| failed("no model loaded"))?;
    work(loaded)
}

/// Tell the progress line that tile `done` of `total` is running.
pub(crate) fn set_tile_progress(done: u32, total: u32) {
    set_stage(Stage::Restoring { done, total });
}

/// The subject of `image` as a soft mask the size of the image.
pub fn subject_mask(image: &Image, model: &Path) -> Result<Mask> {
    let (width, height) = (image.width(), image.height());
    let rgb = RgbImage::from_raw(
        width,
        height,
        image
            .to_rgba8_vec()
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect(),
    )
    .ok_or_else(|| failed("image buffer"))?;
    // BEN3's graph normalises inside and takes plain [0, 1] pixels, resized with Lanczos
    // as in its reference code. BiRefNet takes ImageNet-normalised pixels.
    let ben3 = components::installed(Id::Ben3).is_some_and(|path| path == model);
    let filter = if ben3 {
        FilterType::Lanczos3
    } else {
        FilterType::Triangle
    };
    let input = image::imageops::resize(&rgb, SIDE, SIDE, filter);
    let plane = (SIDE * SIDE) as usize;
    let mut data = vec![0f32; 3 * plane];
    for (index, pixel) in input.pixels().enumerate() {
        for channel in 0..3 {
            let value = f32::from(pixel.0[channel]) / 255.0;
            data[channel * plane + index] = if ben3 {
                value
            } else {
                (value - MEAN[channel]) / STD[channel]
            };
        }
    }

    crate::cancel::check_current()?;
    let bytes = with_model(model, |loaded| {
        let shape = [1usize, 3, SIDE as usize, SIDE as usize];
        let tensor = TensorRef::from_array_view((shape, &*data)).map_err(failed)?;
        loaded.run(|session, options| {
            let outputs = session
                .run_with_options(ort::inputs![tensor], options)
                .map_err(failed)?;
            if ben3 {
                return ben3_mask_bytes(&outputs, plane);
            }
            let last = outputs
                .len()
                .checked_sub(1)
                .ok_or_else(|| failed("no output"))?;
            let (_, logits) = outputs[last].try_extract_tensor::<f32>().map_err(failed)?;
            if logits.len() != plane {
                return Err(failed(format!(
                    "expected a {SIDE} × {SIDE} mask, got {} values",
                    logits.len()
                )));
            }
            Ok(logits.iter().map(|&logit| sigmoid_byte(logit)).collect())
        })
    })?;
    let small = GrayImage::from_raw(SIDE, SIDE, bytes).ok_or_else(|| failed("mask buffer"))?;
    let full = image::imageops::resize(&small, width, height, FilterType::Triangle);
    Mask::new(width, height, full.into_raw())
}

/// BEN3 returns three candidate masks (already probabilities, `masks` [1, 3, H, W]) and
/// a ranking score for each (`scores` [1, 3]); the best-ranked candidate is the mask.
fn ben3_mask_bytes(outputs: &ort::session::SessionOutputs<'_>, plane: usize) -> Result<Vec<u8>> {
    let (_, masks) = outputs["masks"]
        .try_extract_tensor::<f32>()
        .map_err(failed)?;
    let (_, scores) = outputs["scores"]
        .try_extract_tensor::<f32>()
        .map_err(failed)?;
    if masks.len() != 3 * plane || scores.len() != 3 {
        return Err(failed(format!(
            "expected 3 masks of {SIDE} × {SIDE}, got {} values and {} scores",
            masks.len(),
            scores.len()
        )));
    }
    Ok(ben3_pick(masks, scores, plane))
}

fn ben3_pick(masks: &[f32], scores: &[f32], plane: usize) -> Vec<u8> {
    let best = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(index, _)| index);
    masks[best * plane..(best + 1) * plane]
        .iter()
        .map(|&p| (p * 255.0).round().clamp(0.0, 255.0) as u8)
        .collect()
}

fn sigmoid_byte(logit: f32) -> u8 {
    (255.0 / (1.0 + (-logit).exp())).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
#[path = "ml_status_tests.rs"]
mod status_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logits_become_mask_bytes() {
        assert_eq!(sigmoid_byte(-30.0), 0);
        assert_eq!(sigmoid_byte(0.0), 128);
        assert_eq!(sigmoid_byte(30.0), 255);
        assert_eq!(sigmoid_byte(f32::NAN), 0);
    }

    #[test]
    fn ben3_takes_the_best_ranked_mask() {
        let plane = 4;
        let masks = [0.0, 0.0, 0.0, 0.0, 1.0, 0.5, 0.0, 1.0, 0.2, 0.2, 0.2, 0.2];
        assert_eq!(
            ben3_pick(&masks, &[0.1, 2.0, -1.0], plane),
            [255, 128, 0, 255]
        );
        assert_eq!(ben3_pick(&masks, &[-5.0, -6.0, -4.0], plane), [51; 4]);
    }

    /// Runs the real model when `BEDABELIZER_TEST_MODELS` is set and the components are
    /// installed (it takes several seconds and gigabytes of memory).
    #[test]
    fn a_dark_square_on_white_is_the_subject() {
        if std::env::var_os("BEDABELIZER_TEST_MODELS").is_none() || !ready() {
            eprintln!("skipped: set BEDABELIZER_TEST_MODELS with the components installed");
            return;
        }
        let (w, h) = (320u32, 240u32);
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = (100..220).contains(&x) && (60..180).contains(&y);
                pixels.extend(if inside {
                    [30, 60, 160, 255]
                } else {
                    [245, 245, 245, 255]
                });
            }
        }
        let image = Image::from_rgba8(w, h, pixels).unwrap();
        let model = pick_model("lite").unwrap();
        let started = Instant::now();
        let mask = subject_mask(&image, &model).unwrap();
        eprintln!("inference took {:?}", started.elapsed());
        let at = |x: u32, y: u32| mask.data[(y * w + x) as usize];
        assert!(at(160, 120) > 200, "center {}", at(160, 120));
        assert!(at(10, 10) < 50, "corner {}", at(10, 10));
    }

    /// Runs the real BEN3 model when `BEDABELIZER_TEST_MODELS` is set and the components are
    /// installed (it takes several seconds and gigabytes of memory).
    #[test]
    fn a_dark_square_on_white_is_the_subject_for_ben3() {
        if std::env::var_os("BEDABELIZER_TEST_MODELS").is_none() || !ready() {
            eprintln!("skipped: set BEDABELIZER_TEST_MODELS with the components installed");
            return;
        }
        let (w, h) = (320u32, 240u32);
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = (100..220).contains(&x) && (60..180).contains(&y);
                pixels.extend(if inside {
                    [30, 60, 160, 255]
                } else {
                    [245, 245, 245, 255]
                });
            }
        }
        let image = Image::from_rgba8(w, h, pixels).unwrap();
        let model = match pick_model("ben3") {
            Ok(model) => model,
            Err(_) => {
                eprintln!("skipped: BEN3 is not installed");
                return;
            }
        };
        let started = Instant::now();
        let mask = subject_mask(&image, &model).unwrap();
        eprintln!("inference took {:?}", started.elapsed());
        let at = |x: u32, y: u32| mask.data[(y * w + x) as usize];
        assert!(at(160, 120) > 200, "center {}", at(160, 120));
        assert!(at(10, 10) < 50, "corner {}", at(10, 10));
    }
}
