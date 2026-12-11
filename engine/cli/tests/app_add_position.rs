//! Where `bedabelizer app add` puts a new line. The default is directly below the selected
//! line (docs/SPEC.md FR-STK-1, the same as the window's `[+]`), and at the end when nothing
//! is selected. `--after` overrides it.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use bedabelizer_core::control::ControlServer;

fn cli(control_dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_bedabelizer"))
        .env("BEDABELIZER_CONTROL_DIR", control_dir)
        .args(args)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{args:?}: {text}");
    text
}

/// The function names of the stack, top to bottom, read from `app stack`.
fn order(control: &Path) -> Vec<String> {
    cli(control, &["app", "stack"])
        .lines()
        .filter_map(|line| {
            line.split_whitespace()
                .nth(if line.starts_with(">") { 3 } else { 2 })
                .map(str::to_owned)
        })
        .collect()
}

fn add(control: &Path, func: &str, extra: &[&str]) -> String {
    let mut args = vec!["app", "add", func];
    args.extend_from_slice(extra);
    cli(control, &args)
        .trim()
        .strip_prefix("added ")
        .unwrap()
        .to_owned()
}

fn select(control: &Path, index: Option<u32>) {
    let request = match index {
        Some(index) => format!(r#"{{"op":"select","index":{index}}}"#),
        None => r#"{"op":"select"}"#.to_owned(),
    };
    cli(control, &["app", "call", &request]);
}

fn start(name: &str) -> (PathBuf, ControlServer) {
    let dir = std::env::temp_dir().join(format!("bdcli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let control = dir.join("c");
    let server =
        ControlServer::start(&control, Arc::new(bedabelizer_bridge::call_guarded)).unwrap();
    (control, server)
}

// The bridge keeps one session per process, so the cases run in order in one test.
#[test]
fn where_a_new_line_goes() {
    let (control, _server) = start("position");
    below_the_selected_line_and_selects_the_new_one(&control);
    clear(&control);
    at_the_end_when_nothing_is_selected(&control);
    clear(&control);
    explicit_after_wins_over_the_selection(&control);
}

fn clear(control: &Path) {
    for _ in 0..order(control).len() {
        cli(control, &["app", "call", r#"{"op":"remove"}"#]);
    }
    assert!(order(control).is_empty());
}

fn below_the_selected_line_and_selects_the_new_one(control: &Path) {
    let control = control.to_path_buf();
    add(&control, "flip_h", &["--after", "end"]);
    add(&control, "flip_v", &["--after", "end"]);
    add(&control, "gray_luma", &["--after", "end"]);

    select(&control, Some(0));
    add(&control, "posterize", &[]);
    assert_eq!(
        order(&control),
        ["flip_h", "posterize", "flip_v", "gray_luma"]
    );

    // The new line is now selected, so a second plain add stacks under it.
    add(&control, "saturation", &[]);
    assert_eq!(
        order(&control),
        ["flip_h", "posterize", "saturation", "flip_v", "gray_luma"]
    );
}

fn at_the_end_when_nothing_is_selected(control: &Path) {
    let control = control.to_path_buf();
    add(&control, "flip_h", &["--after", "end"]);
    add(&control, "flip_v", &["--after", "end"]);
    select(&control, None);
    add(&control, "posterize", &[]);
    assert_eq!(order(&control), ["flip_h", "flip_v", "posterize"]);
}

fn explicit_after_wins_over_the_selection(control: &Path) {
    let control = control.to_path_buf();
    let first = add(&control, "flip_h", &["--after", "end"]);
    add(&control, "flip_v", &["--after", "end"]);
    select(&control, Some(1));
    add(&control, "posterize", &["--after", "start"]);
    add(&control, "saturation", &["--after", &first]);
    add(&control, "gray_luma", &["--after", "end"]);
    assert_eq!(
        order(&control),
        ["posterize", "flip_h", "saturation", "flip_v", "gray_luma"]
    );
}
