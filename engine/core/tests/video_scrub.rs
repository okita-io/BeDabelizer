//! What scrubbing a video relies on: a revisited frame with the same stack comes from the
//! cache, a changed stack recomputes only from the changed line, and a render that was
//! superseded stops instead of running to the end.
//!
//! The real model part runs only with `BEDABELIZER_TEST_MODELS` set and the lite model
//! installed. It never downloads anything.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bedabelizer_core::cancel;
use bedabelizer_core::error::{ErrorCode, Result};
use bedabelizer_core::params::Params;
use bedabelizer_core::pipeline::{Ctx, Operation};
use bedabelizer_core::preview::{PreviewCache, Quality, render};
use bedabelizer_core::registry::{Backend, Backends, Category, OpSpec};
use bedabelizer_core::{CancelToken, Settings, Stack, builtin_registry};
use serde_json::json;

struct Frames {
    dir: PathBuf,
}

impl Frames {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-scrub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    /// A small png whose content depends on `shade`, standing in for one extracted frame.
    fn frame(&self, shade: u8) -> PathBuf {
        let path = self.dir.join(format!("frame-{shade}.png"));
        let mut img = image::RgbaImage::new(64, 48);
        for (x, y, pixel) in img.enumerate_pixels_mut() {
            let inside = (16..48).contains(&x) && (12..36).contains(&y);
            *pixel = if inside {
                image::Rgba([shade, 60, 160, 255])
            } else {
                image::Rgba([245, 245, 245, 255])
            };
        }
        img.save(&path).unwrap();
        path
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stack(blur: f64) -> Stack {
    let mut stack = Stack::new();
    stack.insert_below("flip_h", Params::new());
    let mut params = Params::new();
    params.insert("radius", json!(blur));
    stack.insert_below("blur_gauss", params);
    stack
}

fn go(
    cache: &mut PreviewCache,
    stack: &Stack,
    path: &Path,
) -> bedabelizer_core::preview::PreviewResult {
    render(
        cache,
        stack,
        &builtin_registry(),
        &Backends::native_only(),
        &Settings::default(),
        path,
        Some(1),
        Quality::Proxy,
        &CancelToken::new(),
    )
    .unwrap()
}

#[test]
fn a_revisited_frame_with_the_same_stack_is_not_computed_again() {
    let frames = Frames::new("revisit");
    let (a, b) = (frames.frame(10), frames.frame(200));
    let stack = stack(1.0);
    let mut cache = PreviewCache::new(64 << 20);
    assert_eq!(go(&mut cache, &stack, &a).computed, 2);
    assert_eq!(
        go(&mut cache, &stack, &b).computed,
        2,
        "another frame is another source"
    );
    let back = go(&mut cache, &stack, &a);
    assert_eq!(back.computed, 0, "frame A again is a full cache hit");
    assert_eq!(back.resumed_after, Some(1));
}

#[test]
fn changing_the_stack_recomputes_only_from_the_changed_line() {
    let frames = Frames::new("invalidate");
    let a = frames.frame(10);
    let mut cache = PreviewCache::new(64 << 20);
    go(&mut cache, &stack(1.0), &a);
    let edited = go(&mut cache, &stack(3.0), &a);
    assert_eq!(
        edited.computed, 1,
        "the flip above the edit is reused, the blur reruns"
    );
    assert_eq!(edited.resumed_after, Some(0));
}

#[test]
fn a_rewritten_frame_file_is_a_new_source() {
    let frames = Frames::new("rewrite");
    let a = frames.frame(10);
    let mut cache = PreviewCache::new(64 << 20);
    go(&mut cache, &stack(1.0), &a);
    std::thread::sleep(Duration::from_millis(1100));
    frames.frame(10);
    assert_eq!(
        go(&mut cache, &stack(1.0), &a).computed,
        2,
        "new modified time, new key"
    );
}

/// An operation that, like the model run, polls the render's own token.
struct Slow(Arc<CancelToken>);

impl Operation for Slow {
    fn spec(&self) -> OpSpec {
        OpSpec::new("slow_test", "Slow test", Category::Flow, Backend::Native)
    }

    fn run(&self, _ctx: &mut Ctx<'_>) -> Result<()> {
        // The render is superseded while this operation is already running.
        self.0.cancel();
        cancel::check_current()
    }
}

#[test]
fn a_running_operation_sees_that_its_render_was_superseded() {
    let frames = Frames::new("scope");
    let a = frames.frame(10);
    let token = Arc::new(CancelToken::new());
    let mut registry = builtin_registry();
    registry.push(Box::new(Slow(Arc::clone(&token)))).unwrap();
    let mut stack = Stack::new();
    stack.insert_below("slow_test", Params::new());
    let mut cache = PreviewCache::new(64 << 20);
    let err = render(
        &mut cache,
        &stack,
        &registry,
        &Backends::native_only(),
        &Settings::default(),
        &a,
        Some(0),
        Quality::Proxy,
        &token,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert_eq!(cache.stats().entries, 0, "a cancelled line is not cached");
    // The scope ended with the render.
    assert!(cancel::check_current().is_ok());
}

fn models_ready() -> bool {
    if std::env::var_os("BEDABELIZER_TEST_MODELS").is_none() {
        eprintln!("skipped: set BEDABELIZER_TEST_MODELS with the components installed");
        return false;
    }
    if bedabelizer_core::components::installed(bedabelizer_core::components::Id::OnnxRuntime)
        .is_none()
        || bedabelizer_core::components::installed(bedabelizer_core::components::Id::BiRefNetLite)
            .is_none()
    {
        eprintln!("skipped: ONNX Runtime or the lite model is not installed");
        return false;
    }
    true
}

#[test]
fn the_real_model_stops_when_superseded_and_a_revisit_does_not_rerun_it() {
    if !models_ready() {
        return;
    }
    let frames = Frames::new("model");
    let (a, b) = (frames.frame(10), frames.frame(200));
    let mut stack = Stack::new();
    let mut params = Params::new();
    params.insert("model", json!("lite"));
    stack.insert_below("select_subject", params);
    let run = |cache: &mut PreviewCache, path: &Path, token: &CancelToken| {
        render(
            cache,
            &stack,
            &builtin_registry(),
            &Backends::available(),
            &Settings::default(),
            path,
            Some(0),
            Quality::Proxy,
            token,
        )
    };
    let mut cache = PreviewCache::new(256 << 20);

    // Warm the model so the timings below are inference, not loading.
    let started = Instant::now();
    run(&mut cache, &a, &CancelToken::new()).unwrap();
    let full = started.elapsed();
    eprintln!("one model run took {full:?}");

    // Frame B starts; a newer request cancels it at once, like the bridge does.
    let token = Arc::new(CancelToken::new());
    let canceller = {
        let token = Arc::clone(&token);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            token.cancel();
            bedabelizer_core::interrupt_model();
        })
    };
    let started = Instant::now();
    let err = run(&mut cache, &b, &token).unwrap_err();
    canceller.join().unwrap();
    eprintln!(
        "cancelled run ended after {:?} (full run {full:?})",
        started.elapsed()
    );
    assert_eq!(err.code, ErrorCode::Cancelled);

    // A run that is cancelled before it starts never reaches the model.
    let stale = CancelToken::new();
    stale.cancel();
    let started = Instant::now();
    assert_eq!(
        run(&mut cache, &b, &stale).unwrap_err().code,
        ErrorCode::Cancelled
    );
    assert!(started.elapsed() < Duration::from_millis(500));

    // Going back to frame A costs no model run.
    let started = Instant::now();
    let again = run(&mut cache, &a, &CancelToken::new()).unwrap();
    assert_eq!(again.computed, 0);
    assert!(started.elapsed() < full / 2 + Duration::from_millis(50));
}
