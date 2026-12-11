//! Closed stdout exits quietly, and a dry run says "would write" instead of "written".

#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Command, Stdio};

use bedabelizer_core::{Image, Stack, io, output};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bdcli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_closed_stdout_is_not_a_panic() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bedabelizer"))
        .arg("ops")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        !stderr.contains("panicked") && !stderr.contains("Broken pipe"),
        "{stderr}"
    );
}

fn run(dir: &std::path::Path, dry: bool) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bedabelizer"));
    cmd.arg("run")
        .args(["--stack", dir.join("s.json").to_str().unwrap()])
        .args(["--in", dir.join("in").to_str().unwrap()])
        .args(["--out", dir.join("out").to_str().unwrap()])
        .arg("--allow-no-save");
    if dry {
        cmd.arg("--dry-run");
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn dry_run_says_would_write_and_a_real_run_keeps_written() {
    let dir = scratch("dry");
    std::fs::create_dir_all(dir.join("in")).unwrap();
    std::fs::write(dir.join("s.json"), Stack::new().to_json().unwrap()).unwrap();
    let image = Image::from_rgba8(4, 4, [200, 40, 40, 255].repeat(16)).unwrap();
    let format = output::FormatState {
        format: output::OutputFormat::Png,
        quality: 90,
        lossless: false,
        background: bedabelizer_core::value::Rgba::new(255, 255, 255, 255),
    };
    std::fs::write(dir.join("in/a.png"), io::encode(&image, &format).unwrap()).unwrap();

    let dry = run(&dir, true);
    assert!(
        dry.contains("dry run") && dry.contains("would write: 1"),
        "{dry}"
    );
    assert!(dry.contains("Would write "), "{dry}");
    assert!(
        !dry.contains("written:") && !dry.contains("Written "),
        "{dry}"
    );
    assert!(!dir.join("out").join("a.png").exists());

    let real = run(&dir, false);
    assert!(
        real.contains("written: 1") && real.contains("Written "),
        "{real}"
    );
    assert!(!real.contains("would write"), "{real}");
}
