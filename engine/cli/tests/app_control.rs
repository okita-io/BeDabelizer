//! The command line drives an app through its control socket. The "app" here is the real
//! bridge session served on a real socket, which is what the Flutter window hosts.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use bedabelizer_core::control::ControlServer;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bdcli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cli(control_dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bedabelizer"))
        .env("BEDABELIZER_CONTROL_DIR", control_dir)
        .args(args)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn write_png(path: &Path, width: u32, height: u32) {
    let image = bedabelizer_core::Image::from_rgba8(
        width,
        height,
        [200, 40, 40, 255].repeat((width * height) as usize),
    )
    .unwrap();
    let format = bedabelizer_core::output::FormatState {
        format: bedabelizer_core::output::OutputFormat::Png,
        quality: 90,
        lossless: false,
        background: bedabelizer_core::value::Rgba::new(255, 255, 255, 255),
    };
    std::fs::write(path, bedabelizer_core::io::encode(&image, &format).unwrap()).unwrap();
}

#[test]
fn the_command_line_edits_previews_and_runs_the_stack_in_the_window() {
    let work = scratch("flow");
    let control = work.join("c");
    let server =
        ControlServer::start(&control, Arc::new(bedabelizer_bridge::call_guarded)).unwrap();

    let status = cli(&control, &["app", "status"]);
    assert!(status.status.success(), "{}", text(&status));
    assert!(text(&status).contains("BeDabelizer"), "{}", text(&status));

    let added = cli(
        &control,
        &[
            "app",
            "add",
            "resize_pct",
            "-p",
            "percent=50",
            "-p",
            "filter=nearest",
        ],
    );
    assert!(added.status.success(), "{}", text(&added));
    let id = text(&added)
        .trim()
        .strip_prefix("added ")
        .unwrap()
        .to_owned();

    let stack = cli(&control, &["app", "stack"]);
    assert!(text(&stack).contains("resize_pct"), "{}", text(&stack));
    assert!(text(&stack).contains(&id));

    let set = cli(&control, &["app", "set", &id, "percent=25"]);
    assert!(set.status.success(), "{}", text(&set));
    assert!(text(&cli(&control, &["app", "stack"])).contains("25"));

    let bad = cli(&control, &["app", "set", &id, "percent=0"]);
    assert!(!bad.status.success(), "an invalid value must be refused");
    assert!(text(&bad).contains("E_PARAM_INVALID"), "{}", text(&bad));

    let image = work.join("in.png");
    write_png(&image, 40, 20);
    let open = cli(&control, &["app", "open", image.to_str().unwrap()]);
    assert!(open.status.success(), "{}", text(&open));

    let preview_path = work.join("preview.png");
    let preview = cli(
        &control,
        &["app", "preview", "--out", preview_path.to_str().unwrap()],
    );
    assert!(preview.status.success(), "{}", text(&preview));
    let bytes = std::fs::read(&preview_path).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!((width, height), (10, 5), "25 percent of 40x20");

    // Saving needs a Save line. The run uses the same stack the window shows.
    assert!(
        cli(
            &control,
            &["app", "add", "save", "-p", "if_exists=overwrite"]
        )
        .status
        .success()
    );
    let input = work.join("batch-in");
    std::fs::create_dir_all(&input).unwrap();
    write_png(&input.join("a.png"), 8, 8);
    let out = work.join("batch-out");
    let run = cli(
        &control,
        &[
            "app",
            "run",
            "--in",
            input.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert!(run.status.success(), "{}", text(&run));
    assert!(out.join("a.png").is_file(), "{}", text(&run));

    assert!(cli(&control, &["app", "undo"]).status.success());
    assert!(!text(&cli(&control, &["app", "stack"])).contains("save"));

    server.stop();
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn with_no_app_running_the_command_line_says_how_to_turn_control_on() {
    let work = scratch("noapp");
    let output = cli(&work.join("empty"), &["app", "status"]);
    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(4), "setup errors exit with 4");
    assert!(
        text(&output).contains("Allow agents to control this app"),
        "{}",
        text(&output)
    );
    let _ = std::fs::remove_dir_all(&work);
}
