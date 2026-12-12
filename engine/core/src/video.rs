//! One frame of a video, read with ffmpeg.
//!
//! The open picture is that frame, so the stack and Save work the same way they do
//! for a still. ffmpeg seeks to the frame and writes a png. A frame that was read
//! before is kept, so stepping back does not decode it again.

use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::components::{self, Id};
use crate::error::{EngineError, ErrorCode, Result};
use crate::io;

/// Shown when the ffmpeg programs are not on this computer.
const FFMPEG_REQUIRED: &str =
    "ffmpeg is required to read a video file. You can install ffmpeg in Settings.";

/// What ffprobe reports for the first video stream.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub frames: u32,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
}

/// Read the frame count and timing. `ffmpeg` is an optional path to the binary.
/// ffprobe is the sibling of that path, or `ffprobe` on `PATH`.
pub fn probe(path: &Path, ffmpeg: Option<&str>) -> Result<VideoInfo> {
    if !path.is_file() {
        return Err(EngineError::new(
            ErrorCode::FileMissing,
            format!("file \"{}\" does not exist", path.display()),
        ));
    }
    // The installed copy is ffmpeg alone. ffprobe is used when this computer has it.
    if let Ok(ffprobe) = resolve_tool(ffmpeg, "ffprobe")
        && let Ok(info) = probe_with_ffprobe(&ffprobe, path)
    {
        return Ok(info);
    }
    let ffmpeg_bin = resolve_tool(ffmpeg, "ffmpeg")?;
    probe_with_ffmpeg(&ffmpeg_bin, path)
}

fn probe_with_ffprobe(ffprobe: &Path, path: &Path) -> Result<VideoInfo> {
    let output = run(
        ffprobe,
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=nb_frames,r_frame_rate,avg_frame_rate,width,height,duration",
            "-show_entries",
            "format=duration",
            "-of",
            "json",
            &path.to_string_lossy(),
        ],
        Duration::from_secs(30),
    )?;
    if !output.status.success() {
        return Err(EngineError::new(
            ErrorCode::Decode,
            format!(
                "could not read video \"{}\": {}",
                path.display(),
                tail(&output.stderr)
            ),
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let value: Value = serde_json::from_str(&text).map_err(|err| {
        EngineError::new(
            ErrorCode::Decode,
            format!("ffprobe returned no video information: {err}"),
        )
    })?;
    info_from_probe(&value).map_err(|err| {
        EngineError::new(
            ErrorCode::Decode,
            format!("\"{}\" is not a video ({err})", path.display()),
        )
    })
}

fn probe_with_ffmpeg(ffmpeg: &Path, path: &Path) -> Result<VideoInfo> {
    let output = run(
        ffmpeg,
        &["-hide_banner", "-i", &path.to_string_lossy()],
        Duration::from_secs(30),
    )?;
    let text = String::from_utf8_lossy(&output.stderr);
    info_from_ffmpeg_text(&text).map_err(|err| {
        EngineError::new(
            ErrorCode::Decode,
            format!("\"{}\" is not a video ({err})", path.display()),
        )
    })
}

fn info_from_ffmpeg_text(text: &str) -> std::result::Result<VideoInfo, String> {
    let duration = text
        .split("Duration:")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .and_then(parse_clock)
        .ok_or_else(|| "no duration".to_owned())?;
    let video = text
        .lines()
        .find(|line| line.contains("Video:"))
        .ok_or_else(|| "no video stream".to_owned())?;
    let (width, height) = parse_size(video).ok_or_else(|| "no picture size".to_owned())?;
    let fps = parse_fps(video).ok_or_else(|| "no frame rate".to_owned())?;
    let frames = (duration * fps).round().max(1.0) as u32;
    Ok(VideoInfo {
        frames,
        fps,
        width,
        height,
        duration,
    })
}

fn parse_clock(text: &str) -> Option<f64> {
    let text = text.trim();
    let mut parts = text.split(':');
    let hours: f64 = parts.next()?.parse().ok()?;
    let minutes: f64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

fn parse_size(line: &str) -> Option<(u32, u32)> {
    for part in line.split(|ch: char| ch.is_whitespace() || ch == ',') {
        let Some((width, height)) = part.split_once('x') else {
            continue;
        };
        let Ok(width) = width.parse::<u32>() else {
            continue;
        };
        let Ok(height) = height.parse::<u32>() else {
            continue;
        };
        if width > 0 && height > 0 && width < 100_000 && height < 100_000 {
            return Some((width, height));
        }
    }
    None
}

fn parse_fps(line: &str) -> Option<f64> {
    let index = line.find(" fps")?;
    let token = line[..index].split_whitespace().next_back()?;
    let rate: f64 = token.parse().ok()?;
    (rate > 0.0).then_some(rate)
}

/// The png of frame `index` (0 is the first). A later call for the same file and
/// frame returns the copy already written.
pub fn cached_frame(
    path: &Path,
    index: u32,
    info: &VideoInfo,
    ffmpeg: Option<&str>,
) -> Result<PathBuf> {
    let file = cache_dir(path).join(format!("frame-{index}.png"));
    if file.is_file()
        && std::fs::metadata(&file)
            .map(|meta| meta.len() > 32)
            .unwrap_or(false)
    {
        return Ok(file);
    }
    let png = frame_png(path, index, info, ffmpeg)?;
    io::atomic_write(&file, &png)?;
    prune_frames(&std::env::temp_dir(), FRAME_CACHE_BYTES, &file);
    Ok(file)
}

/// Extracted frames kept on disk, all videos together.
pub const FRAME_CACHE_BYTES: u64 = 512 * 1024 * 1024;
const FRAME_DIR_PREFIX: &str = "bedabelizer-frames-";

/// Delete the oldest extracted frames under `root` until what is left fits `limit`
/// bytes, then remove folders that ended up empty. `keep` (the frame just written) is
/// never deleted. Oldest means first written: a frame's modified time is part of the
/// preview cache key, so reading a frame must not touch it.
///
/// shortcut: errors are ignored (a frame in use elsewhere stays); a cap this loose is
/// not worth failing a scrub over.
pub fn prune_frames(root: &Path, limit: u64, keep: &Path) {
    let Ok(dirs) = std::fs::read_dir(root) else {
        return;
    };
    let mut frames = Vec::new();
    let mut total = 0u64;
    let mut folders = Vec::new();
    for dir in dirs.flatten() {
        if !dir
            .file_name()
            .to_string_lossy()
            .starts_with(FRAME_DIR_PREFIX)
            || !dir.path().is_dir()
        {
            continue;
        }
        folders.push(dir.path());
        let Ok(files) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if !name.starts_with("frame-") || !name.ends_with(".png") {
                continue;
            }
            if let Ok(meta) = file.metadata() {
                total += meta.len();
                frames.push((meta.modified().ok(), meta.len(), file.path()));
            }
        }
    }
    frames.sort();
    for (_, len, file) in frames {
        if total <= limit {
            break;
        }
        if file != keep && std::fs::remove_file(&file).is_ok() {
            total -= len;
        }
    }
    for folder in folders {
        // Fails while the folder still has files, which is what we want.
        let _ = std::fs::remove_dir(folder);
    }
}

fn frame_png(path: &Path, index: u32, info: &VideoInfo, ffmpeg: Option<&str>) -> Result<Vec<u8>> {
    let ffmpeg = resolve_tool(ffmpeg, "ffmpeg")?;
    let time = timestamp(index, info);
    let output = run(
        &ffmpeg,
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-accurate_seek",
            "-ss",
            &format!("{time:.6}"),
            "-i",
            &path.to_string_lossy(),
            "-frames:v",
            "1",
            "-an",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-",
        ],
        Duration::from_secs(60),
    )?;
    if !output.status.success() || !output.stdout.starts_with(b"\x89PNG") {
        return Err(EngineError::new(
            ErrorCode::Decode,
            format!(
                "could not read frame {index} of \"{}\": {}",
                path.display(),
                tail(&output.stderr)
            ),
        ));
    }
    Ok(output.stdout)
}

fn timestamp(index: u32, info: &VideoInfo) -> f64 {
    let fps = info.fps.max(0.01);
    // The start of the frame. The middle of the last frame sits on the end of the
    // file, and ffmpeg then writes nothing.
    let mut time = f64::from(index) / fps;
    if info.duration > 0.0 {
        time = time.min((info.duration - 1.0 / fps).max(0.0));
    }
    time.max(0.0)
}

fn info_from_probe(value: &Value) -> std::result::Result<VideoInfo, String> {
    let stream = value
        .get("streams")
        .and_then(Value::as_array)
        .and_then(|streams| streams.first())
        .ok_or_else(|| "no video stream".to_owned())?;
    let width = json_u32(stream.get("width"))
        .filter(|n| *n > 0)
        .ok_or("no width")?;
    let height = json_u32(stream.get("height"))
        .filter(|n| *n > 0)
        .ok_or("no height")?;
    let fps = stream
        .get("r_frame_rate")
        .and_then(Value::as_str)
        .and_then(parse_rate)
        .or_else(|| {
            stream
                .get("avg_frame_rate")
                .and_then(Value::as_str)
                .and_then(parse_rate)
        })
        .ok_or_else(|| "no frame rate".to_owned())?;
    let duration = stream
        .get("duration")
        .and_then(json_f64)
        .or_else(|| {
            value
                .get("format")
                .and_then(|format| format.get("duration"))
                .and_then(json_f64)
        })
        .unwrap_or(0.0);
    let frames = json_u32(stream.get("nb_frames"))
        .filter(|n| *n > 0)
        .unwrap_or_else(|| {
            if duration > 0.0 {
                (duration * fps).round().max(1.0) as u32
            } else {
                1
            }
        });
    Ok(VideoInfo {
        frames,
        fps,
        width,
        height,
        duration,
    })
}

fn parse_rate(text: &str) -> Option<f64> {
    if let Some((num, den)) = text.split_once('/') {
        let num: f64 = num.parse().ok()?;
        let den: f64 = den.parse().ok()?;
        if den == 0.0 || num <= 0.0 {
            return None;
        }
        return Some(num / den);
    }
    let rate: f64 = text.parse().ok()?;
    (rate > 0.0).then_some(rate)
}

fn json_u32(value: Option<&Value>) -> Option<u32> {
    let value = value?;
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

fn json_f64(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .filter(|n| n.is_finite() && *n >= 0.0)
}

fn resolve_tool(ffmpeg: Option<&str>, tool: &str) -> Result<PathBuf> {
    let Some(path) = ffmpeg.map(str::trim).filter(|path| !path.is_empty()) else {
        if let Some(path) = installed_tool(tool) {
            return Ok(path);
        }
        return Ok(PathBuf::from(tool));
    };
    let path = PathBuf::from(path);
    let candidate = if tool == "ffmpeg" {
        path
    } else {
        let name = if cfg!(windows) {
            "ffprobe.exe"
        } else {
            "ffprobe"
        };
        path.with_file_name(name)
    };
    if candidate.is_file() {
        return Ok(candidate);
    }
    Err(EngineError::new(ErrorCode::BackendMissing, FFMPEG_REQUIRED))
}

struct ToolOutput {
    status: std::process::ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn run(program: &Path, args: &[&str], timeout: Duration) -> Result<ToolOutput> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                EngineError::new(ErrorCode::BackendMissing, FFMPEG_REQUIRED)
            } else {
                EngineError::new(
                    ErrorCode::BackendFailed,
                    format!("could not run {}: {err}", program.display()),
                )
            }
        })?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_thread = std::thread::spawn(move || read_pipe(stdout));
    let err_thread = std::thread::spawn(move || read_pipe(stderr));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err(EngineError::new(
                    ErrorCode::BackendTimeout,
                    format!(
                        "{} took longer than {} seconds",
                        program.display(),
                        timeout.as_secs()
                    ),
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(err) => {
                let _ = child.kill();
                return Err(EngineError::new(
                    ErrorCode::BackendFailed,
                    format!("{} failed: {err}", program.display()),
                ));
            }
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    Ok(ToolOutput {
        status,
        stdout,
        stderr,
    })
}

fn read_pipe<R: Read>(pipe: Option<R>) -> Vec<u8> {
    let Some(mut pipe) = pipe else {
        return Vec::new();
    };
    let mut bytes = Vec::new();
    let _ = pipe.read_to_end(&mut bytes);
    bytes
}

fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim();
    if text.is_empty() {
        return "ffmpeg produced no frame".to_owned();
    }
    let mut chars = text.chars();
    let short: String = chars.by_ref().take(400).collect();
    if chars.next().is_some() {
        format!("{short}...")
    } else {
        short
    }
}

fn installed_tool(tool: &str) -> Option<PathBuf> {
    let ffmpeg = components::installed(Id::Ffmpeg)?;
    let dir = ffmpeg.parent()?;
    let name = if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_owned()
    };
    let path = dir.join(name);
    path.is_file().then_some(path)
}

fn cache_dir(path: &Path) -> PathBuf {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
        meta.modified().ok().hash(&mut hasher);
    }
    std::env::temp_dir().join(format!("bedabelizer-frames-{:x}", hasher.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pruning_drops_the_oldest_frames_first_and_never_the_one_just_written() {
        let root = std::env::temp_dir().join(format!("bedabelizer-prune-{}", std::process::id()));
        let one = root.join(format!("{FRAME_DIR_PREFIX}a"));
        let two = root.join(format!("{FRAME_DIR_PREFIX}b"));
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        let other = root.join("unrelated.png");
        std::fs::write(&other, [0u8; 100]).unwrap();
        let mut made = Vec::new();
        for (dir, name) in [
            (&one, "frame-0.png"),
            (&one, "frame-1.png"),
            (&two, "frame-0.png"),
        ] {
            let file = dir.join(name);
            std::fs::write(&file, [0u8; 100]).unwrap();
            std::thread::sleep(Duration::from_millis(20));
            made.push(file);
        }
        // Room for one frame: the two oldest go, the newest is kept.
        prune_frames(&root, 100, &made[2]);
        assert!(!made[0].exists() && !made[1].exists());
        assert!(made[2].exists());
        assert!(!one.exists(), "an emptied folder is removed");
        assert!(
            other.exists(),
            "files outside the frame folders are left alone"
        );
        // Even over the limit, the frame just written stays.
        prune_frames(&root, 0, &made[2]);
        assert!(made[2].exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ffmpeg_banner_text_counts_the_frames() {
        let text = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'tiny.mp4':
  Duration: 00:00:00.30, start: 0.000000, bitrate: 50 kb/s
  Stream #0:0[0x1](und): Video: h264 (High), yuv420p(progressive), 16x16 [SAR 1:1 DAR 1:1], 28 kb/s, 10 fps, 10 tbr
At least one output file must be specified
";
        let info = info_from_ffmpeg_text(text).unwrap();
        assert_eq!((info.width, info.height), (16, 16));
        assert!((info.fps - 10.0).abs() < 0.01);
        assert_eq!(info.frames, 3);
    }

    #[test]
    fn probe_json_counts_frames_from_the_rate_when_the_count_is_missing() {
        let value = serde_json::json!({
            "streams": [{
                "width": 16,
                "height": 8,
                "r_frame_rate": "30000/1001",
                "duration": "1.0"
            }]
        });
        let info = info_from_probe(&value).unwrap();
        assert_eq!(info.width, 16);
        assert_eq!(info.height, 8);
        assert!((info.fps - 29.97).abs() < 0.01);
        assert_eq!(info.frames, 30);
    }

    #[test]
    fn a_missing_ffmpeg_is_reported() {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-video-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("clip.mp4");
        std::fs::write(&file, b"not a video").unwrap();
        let err = probe(&file, Some("/no/such/bedabelizer-ffmpeg")).unwrap_err();
        assert_eq!(err.code, ErrorCode::BackendMissing);
        assert!(
            err.message
                .contains("ffmpeg is required to read a video file"),
            "{err}"
        );
        assert!(err.message.contains("Settings"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_short_clip_seeks_one_frame_at_a_time() {
        if !tool_runs("ffmpeg") || !tool_runs("ffprobe") {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-video-clip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        let made = Command::new("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=16x16:rate=10:duration=0.3",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "1",
            ])
            .arg(&clip)
            .status();
        let Ok(status) = made else {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        if !status.success() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let info = probe(&clip, None).unwrap();
        assert_eq!(info.frames, 3, "{info:?}");
        assert_eq!(info.width, 16);
        let first = cached_frame(&clip, 0, &info, None).unwrap();
        let third = cached_frame(&clip, 2, &info, None).unwrap();
        let again = cached_frame(&clip, 0, &info, None).unwrap();
        let a = std::fs::read(&first).unwrap();
        let b = std::fs::read(&third).unwrap();
        let c = std::fs::read(&again).unwrap();
        assert!(a.starts_with(b"\x89PNG") && b.starts_with(b"\x89PNG"));
        assert_ne!(a, b, "frame 0 and frame 2 are different pictures");
        assert_eq!(a, c, "the same frame is read again from the copy");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tool_runs(name: &str) -> bool {
        Command::new(name)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
}
