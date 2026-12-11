//! The progress line of the AI model: stage text, elapsed time and clean-up.

use super::*;

/// The progress state is process-wide, so these tests take turns.
static TURN: Mutex<()> = Mutex::new(());

fn begin(stage: Stage, coreml: bool) -> Done {
    *working() = Some(Working {
        stage,
        coreml,
        model_bytes: 224_000_000,
        began: Instant::now(),
    });
    Done
}

fn text() -> String {
    status().unwrap()["text"].as_str().unwrap().to_owned()
}

#[test]
fn idle_has_no_status() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert!(status().is_none());
}

#[test]
fn each_stage_says_what_is_happening() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _done = begin(Stage::Runtime, false);
    assert_eq!(text(), "Loading ONNX Runtime");
    set_stage(Stage::Reading);
    assert_eq!(text(), "Reading the model (224 MB)");
    set_stage(Stage::Running);
    assert_eq!(text(), "Running the model");
    let now = status().unwrap();
    assert_eq!(now["stage"], "running");
    assert_eq!(now["coreml"], false);
    assert_eq!(now["elapsed_secs"], 0);
}

#[test]
fn the_core_ml_compile_says_how_long_it_can_take() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _done = begin(Stage::Compiling, true);
    let shown = text();
    assert!(
        shown.starts_with("Compiling the model for Core ML (224 MB)"),
        "{shown}"
    );
    assert!(shown.contains("several minutes"), "{shown}");
    assert!(!shown.contains("first run only"), "{shown}");
    assert!(
        !shown.contains("Settings"),
        "no hint before the wait gets long: {shown}"
    );
    assert_eq!(status().unwrap()["coreml"], true);
}

#[test]
fn the_status_clears_when_the_work_ends_or_fails() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    {
        let _done = begin(Stage::Running, false);
        assert!(status().is_some());
    }
    assert!(status().is_none());
}

#[test]
fn a_failed_load_leaves_no_status_behind() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // A model file that is not there fails before any runtime is needed to run it; the
    // call must still end with the status cleared.
    let image = Image::from_rgba8(2, 2, vec![0; 16]).unwrap();
    let _ = subject_mask(&image, Path::new("/nonexistent/model.onnx"));
    assert!(status().is_none());
}

#[test]
fn a_long_core_ml_compile_says_how_to_switch_it_off() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _done = begin(Stage::Compiling, true);
    if let Some(now) = working().as_mut() {
        now.began = Instant::now() - Duration::from_secs(COREML_LONG + 1);
    }
    let shown = text();
    assert!(shown.contains("turn off"), "{shown}");
    assert!(shown.contains("Core ML"), "{shown}");
}
