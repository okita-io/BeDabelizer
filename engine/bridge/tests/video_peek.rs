//! `video_peek` returns the raw frame for the window to show while the user scrubs. It
//! runs no stack and leaves the open document alone. Needs ffmpeg; skipped without it.

use serde_json::{Value, json};

fn call(request: &Value) -> Value {
    serde_json::from_str(&bedabelizer_bridge::call(&request.to_string())).unwrap()
}

#[test]
fn a_peek_returns_the_frame_without_opening_it_or_moving_the_revision() {
    let dir = std::env::temp_dir().join(format!("bedabelizer-peek-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mp4");
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("testsrc=size=16x16:rate=10:duration=0.3")
        .args(["-pix_fmt", "yuv420p", "-g", "1"])
        .arg(&clip)
        .status();
    if !made.is_ok_and(|status| status.success()) {
        eprintln!("skipped: ffmpeg is not available");
        return;
    }
    let before = call(&json!({"op": "state"}));
    let peek = call(&json!({"op": "video_peek", "path": clip, "frame": 1}));
    assert_eq!(peek["ok"], true, "{peek}");
    assert_eq!(peek["video"]["frame"], 1);
    assert_eq!(peek["video"]["frames"], 3);
    assert_eq!(peek["preview"]["width"], 16);
    assert!(
        peek["preview"]["png"]
            .as_str()
            .is_some_and(|p| p.len() > 20)
    );
    let after = call(&json!({"op": "state"}));
    assert_eq!(before["rev"], after["rev"], "a peek is a read");
    assert_eq!(before["state"]["image"], after["state"]["image"]);
    // Past the end clamps to the last frame.
    let last = call(&json!({"op": "video_peek", "path": clip, "frame": 99}));
    assert_eq!(last["video"]["frame"], 2, "{last}");
    let _ = std::fs::remove_dir_all(&dir);
}
