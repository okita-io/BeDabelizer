//! Discover images in a folder and run the stack on each one.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use serde::Serialize;

use crate::error::{EngineError, ErrorCode, Result};
use crate::io::{self, decode};
use crate::ops::builtin_registry;
use crate::output::{OutputState, output_file_name};
use crate::params::{read_bool, read_string};
use crate::pipeline::{PlannedSave, SaveAction, SourceInfo, execute};
use crate::registry::{Backends, Registry};
use crate::settings::Settings;
use crate::stack::Stack;
use crate::value::ValueKind;

#[derive(Debug, Clone)]
pub struct BatchRequest {
    pub stack: Stack,
    pub input: PathBuf,
    pub output: PathBuf,
    pub settings: Settings,
    pub recursive: bool,
    pub dry_run: bool,
    pub allow_no_save: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Written,
    SkippedExists,
    SkippedUnreadable,
    SkippedByRule,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileReport {
    pub source: PathBuf,
    pub status: FileStatus,
    pub outputs: Vec<PathBuf>,
    pub message: Option<String>,
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub files: Vec<FileReport>,
    pub dry_run: bool,
}

impl Report {
    #[must_use]
    pub fn written(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.status == FileStatus::Written)
            .count()
    }

    #[must_use]
    pub fn skipped(&self) -> usize {
        self.files
            .iter()
            .filter(|file| {
                matches!(
                    file.status,
                    FileStatus::SkippedExists
                        | FileStatus::SkippedUnreadable
                        | FileStatus::SkippedByRule
                )
            })
            .count()
    }

    #[must_use]
    pub fn failed(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.status == FileStatus::Failed)
            .count()
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|err| EngineError::new(ErrorCode::Io, err.to_string()))
    }

    #[must_use]
    pub fn to_text(&self) -> String {
        let mut lines = Vec::new();
        if self.dry_run {
            lines.push("dry run".to_owned());
        }
        lines.push(format!("written: {}", self.written()));
        lines.push(format!("skipped: {}", self.skipped()));
        lines.push(format!("failed: {}", self.failed()));
        let mut files = self.files.clone();
        files.sort_by_key(|file| file.status != FileStatus::Failed);
        for file in files {
            let outputs = file
                .outputs
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let detail = file.message.unwrap_or_default();
            lines.push(format!(
                "{:?} {} {outputs} {detail}",
                file.status,
                file.source.display()
            ));
        }
        lines.join("\n")
    }
}

struct Candidate {
    path: PathBuf,
    relative_dir: PathBuf,
    file_name: String,
    stem: String,
    format_name: String,
    index: usize,
}

/// Run `stack` on every readable image in `input`, writing into `output`.
pub fn run_batch(request: &BatchRequest) -> Result<Report> {
    let registry = builtin_registry();
    let backends = Backends::native_only();
    let alerts = request.stack.alerts(&registry, &backends);
    if !alerts.is_empty() {
        let text = alerts
            .iter()
            .map(|alert| format!("{}: {} {}", alert.line_id, alert.code, alert.message))
            .collect::<Vec<_>>()
            .join("\n");
        return Err(EngineError::new(ErrorCode::Alerts, text));
    }
    if !request.stack.has_enabled_save() && !request.allow_no_save {
        return Err(EngineError::new(
            ErrorCode::NoSave,
            "the stack has no Save line; pass --allow-no-save to run it anyway",
        ));
    }
    let (input, output) = check_directories(&request.input, &request.output, !request.dry_run)?;
    let (mut candidates, mut unreadable) = discover(&input, request.recursive)?;
    candidates.sort_by(|left, right| {
        natural_cmp(
            &sort_key(&input, &left.path),
            &sort_key(&input, &right.path),
        )
    });
    for (index, candidate) in candidates.iter_mut().enumerate() {
        candidate.index = index;
    }
    let mut planned = Vec::with_capacity(candidates.len());
    for candidate in &candidates {
        let saves = plan_saves(&request.stack, &registry, candidate, &output, &planned)?;
        planned.push(saves);
    }
    if request.dry_run {
        let mut files = unreadable;
        for (candidate, saves) in candidates.iter().zip(planned) {
            files.push(report_from_plan(&candidate.path, &saves));
        }
        return Ok(Report {
            files,
            dry_run: true,
        });
    }
    let jobs = request.settings.job_count().max(1);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(jobs)
        .build()
        .map_err(|err| {
            EngineError::new(ErrorCode::Setup, format!("could not start workers: {err}"))
        })?;
    let stack = &request.stack;
    let settings = &request.settings;
    let processed = pool.install(|| {
        candidates
            .par_iter()
            .zip(planned.par_iter())
            .map(|(candidate, saves)| {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    process_one(candidate, stack, &registry, settings, saves)
                }));
                match outcome {
                    Ok(report) => report,
                    Err(_) => FileReport {
                        source: candidate.path.clone(),
                        status: FileStatus::Failed,
                        outputs: Vec::new(),
                        message: Some("the operation panicked".to_owned()),
                        code: Some(ErrorCode::BackendFailed.as_str().to_owned()),
                    },
                }
            })
            .collect::<Vec<_>>()
    });
    unreadable.extend(processed);
    Ok(Report {
        files: unreadable,
        dry_run: false,
    })
}

fn report_from_plan(source: &Path, saves: &[PlannedSave]) -> FileReport {
    let wrote = saves.iter().any(|save| save.action == SaveAction::Write);
    let skipped = saves
        .iter()
        .any(|save| save.action == SaveAction::SkipExists);
    let status = if wrote || saves.is_empty() {
        FileStatus::Written
    } else if skipped {
        FileStatus::SkippedExists
    } else {
        FileStatus::Written
    };
    FileReport {
        source: source.to_path_buf(),
        status,
        outputs: saves.iter().map(|save| save.path.clone()).collect(),
        message: None,
        code: None,
    }
}

fn process_one(
    candidate: &Candidate,
    stack: &Stack,
    registry: &Registry,
    settings: &Settings,
    saves: &[PlannedSave],
) -> FileReport {
    let (image, format_name) = match decode(&candidate.path, settings) {
        Ok((image, format)) => (image, format),
        Err(err) if err.code == ErrorCode::TooLarge => {
            return failed(&candidate.path, err.code, err.message);
        }
        Err(err) => {
            return FileReport {
                source: candidate.path.clone(),
                status: FileStatus::SkippedUnreadable,
                outputs: Vec::new(),
                message: Some(err.message),
                code: Some(err.code.as_str().to_owned()),
            };
        }
    };
    let source = SourceInfo {
        path: candidate.path.clone(),
        file_name: candidate.file_name.clone(),
        stem: candidate.stem.clone(),
        format_name,
        relative_dir: candidate.relative_dir.clone(),
        index: candidate.index,
    };
    match execute(
        stack,
        registry,
        &Backends::native_only(),
        image,
        &source,
        settings,
        saves.to_vec(),
        true,
        None,
    ) {
        Ok(result) => {
            let wrote = result
                .saves
                .iter()
                .any(|save| save.action == SaveAction::Write);
            let skipped = result
                .saves
                .iter()
                .any(|save| save.action == SaveAction::SkipExists);
            let status = if wrote {
                FileStatus::Written
            } else if skipped {
                FileStatus::SkippedExists
            } else {
                FileStatus::Written
            };
            FileReport {
                source: candidate.path.clone(),
                status,
                outputs: result.saves.into_iter().map(|save| save.path).collect(),
                message: None,
                code: None,
            }
        }
        Err(err) => failed(&candidate.path, err.code, err.message),
    }
}

fn failed(source: &Path, code: ErrorCode, message: String) -> FileReport {
    FileReport {
        source: source.to_path_buf(),
        status: FileStatus::Failed,
        outputs: Vec::new(),
        message: Some(message),
        code: Some(code.as_str().to_owned()),
    }
}

fn plan_saves(
    stack: &Stack,
    registry: &Registry,
    candidate: &Candidate,
    output: &Path,
    earlier: &[Vec<PlannedSave>],
) -> Result<Vec<PlannedSave>> {
    let mut state = OutputState::default();
    let mut current = Vec::new();
    for (index, line) in stack.lines().iter().enumerate() {
        if !line.enabled {
            continue;
        }
        match line.func.as_str() {
            "set_name" => {
                let spec = registry.spec("set_name").expect("set_name is registered");
                let text = bound_text(stack, registry, index);
                state.apply_name(&spec, &line.params, text)?;
            }
            "set_format" => {
                let spec = registry
                    .spec("set_format")
                    .expect("set_format is registered");
                state.apply_format(&spec, &line.params)?;
            }
            "save" => {
                let spec = registry.spec("save").expect("save is registered");
                let policy = read_string(spec.param_named("if_exists").unwrap(), &line.params)?;
                let create_folders =
                    read_bool(spec.param_named("create_folders").unwrap(), &line.params)?;
                let file_name = output_file_name(
                    &state,
                    &candidate.file_name,
                    &candidate.stem,
                    &candidate.format_name,
                    candidate.index,
                );
                let relative = if create_folders && !candidate.relative_dir.as_os_str().is_empty() {
                    candidate.relative_dir.join(file_name)
                } else {
                    PathBuf::from(file_name)
                };
                let path = output.join(relative);
                ensure_inside(output, &path)?;
                let (path, action) = allocate(&policy, path, earlier, &current)?;
                current.push(PlannedSave { path, action });
            }
            _ => {}
        }
    }
    Ok(current)
}

fn bound_text(stack: &Stack, registry: &Registry, index: usize) -> Option<String> {
    let Ok(Some(position)) =
        crate::stack::find_producer(stack, registry, index, "text", ValueKind::String, false)
    else {
        return None;
    };
    let line = &stack.lines()[position];
    if line.func != "text" {
        return None;
    }
    match line.params.get("text").and_then(serde_json::Value::as_str) {
        Some(text) if !text.is_empty() => Some(text.to_owned()),
        _ => None,
    }
}

fn writes_path(groups: &[Vec<PlannedSave>], current: &[PlannedSave], path: &Path) -> bool {
    groups
        .iter()
        .flatten()
        .chain(current.iter())
        .any(|save| save.action == SaveAction::Write && save.path == path)
}

fn allocate(
    policy: &str,
    path: PathBuf,
    earlier: &[Vec<PlannedSave>],
    current: &[PlannedSave],
) -> Result<(PathBuf, SaveAction)> {
    let taken = |candidate: &Path| candidate.exists() || writes_path(earlier, current, candidate);
    match policy {
        "overwrite" => Ok((path, SaveAction::Write)),
        "number" => {
            if !taken(&path) {
                return Ok((path, SaveAction::Write));
            }
            let parent = path.parent().unwrap_or(Path::new("."));
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("image");
            let (stem, ext) = name
                .rsplit_once('.')
                .map(|(stem, ext)| (stem.to_owned(), format!(".{ext}")))
                .unwrap_or((name.to_owned(), String::new()));
            for number in 2..10_000 {
                let candidate = parent.join(format!("{stem}-{number}{ext}"));
                if !taken(&candidate) {
                    return Ok((candidate, SaveAction::Write));
                }
            }
            Err(EngineError::new(
                ErrorCode::Io,
                format!("no free name near {}", path.display()),
            ))
        }
        _ => {
            if taken(&path) {
                Ok((path, SaveAction::SkipExists))
            } else {
                Ok((path, SaveAction::Write))
            }
        }
    }
}

fn ensure_inside(output: &Path, path: &Path) -> Result<()> {
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
        || !path.starts_with(output)
    {
        return Err(EngineError::new(
            ErrorCode::Setup,
            format!(
                "refusing to write {} outside {}",
                path.display(),
                output.display()
            ),
        ));
    }
    Ok(())
}

fn check_directories(
    input: &Path,
    output: &Path,
    create_output: bool,
) -> Result<(PathBuf, PathBuf)> {
    if !input.is_dir() {
        return Err(EngineError::new(
            ErrorCode::Setup,
            format!("input directory {} does not exist", input.display()),
        ));
    }
    let input = input
        .canonicalize()
        .map_err(|err| EngineError::new(ErrorCode::Setup, err.to_string()))?;
    if create_output {
        std::fs::create_dir_all(output)
            .map_err(|err| EngineError::new(ErrorCode::Io, err.to_string()))?;
    }
    let output = if output.exists() {
        output
            .canonicalize()
            .map_err(|err| EngineError::new(ErrorCode::Setup, err.to_string()))?
    } else if let Some(parent) = output.parent().filter(|parent| parent.exists()) {
        let parent = parent
            .canonicalize()
            .map_err(|err| EngineError::new(ErrorCode::Setup, err.to_string()))?;
        parent.join(output.file_name().unwrap_or_default())
    } else {
        return Err(EngineError::new(
            ErrorCode::Setup,
            format!("output directory {} is not available", output.display()),
        ));
    };
    if output == input || output.starts_with(&input) {
        return Err(EngineError::new(
            ErrorCode::Setup,
            "the output directory must not be the input directory or a folder inside it",
        ));
    }
    Ok((input, output))
}

fn discover(root: &Path, recursive: bool) -> Result<(Vec<Candidate>, Vec<FileReport>)> {
    let mut dirs = vec![root.to_path_buf()];
    let mut seen = HashSet::new();
    seen.insert(root.to_path_buf());
    let mut candidates = Vec::new();
    let mut unreadable = Vec::new();
    while let Some(dir) = dirs.pop() {
        let entries = std::fs::read_dir(&dir)
            .map_err(|err| EngineError::new(ErrorCode::Io, format!("{}: {err}", dir.display())))?;
        for entry in entries {
            let entry = entry.map_err(|err| EngineError::new(ErrorCode::Io, err.to_string()))?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || name.eq_ignore_ascii_case("thumbs.db")
                || name.eq_ignore_ascii_case("desktop.ini")
            {
                continue;
            }
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|err| EngineError::new(ErrorCode::Io, err.to_string()))?;
            if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
                if recursive {
                    if let Ok(canonical) = path.canonicalize() {
                        if seen.insert(canonical) {
                            dirs.push(path);
                        }
                    }
                }
                continue;
            }
            if let Some(format_name) = io::sniff_format(&path) {
                let parent = path.parent().unwrap_or(root);
                let relative_dir = parent
                    .strip_prefix(root)
                    .unwrap_or(Path::new(""))
                    .to_path_buf();
                let file_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("image")
                    .to_owned();
                let stem = Path::new(&file_name)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("image")
                    .to_owned();
                candidates.push(Candidate {
                    path,
                    relative_dir,
                    file_name,
                    stem,
                    format_name,
                    index: 0,
                });
            } else if image_extension(&path) {
                unreadable.push(FileReport {
                    source: path,
                    status: FileStatus::SkippedUnreadable,
                    outputs: Vec::new(),
                    message: Some("the file is not a readable image".to_owned()),
                    code: Some(ErrorCode::Decode.as_str().to_owned()),
                });
            }
        }
    }
    Ok((candidates, unreadable))
}

fn image_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "bmp"
            | "tif"
            | "tiff"
            | "tga"
            | "ico"
            | "qoi"
            | "pnm"
            | "ppm"
            | "exr"
            | "hdr"
    )
}

fn sort_key(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn natural_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    let left = chunks(left);
    let right = chunks(right);
    for (left, right) in left.iter().zip(right.iter()) {
        let order = match (left, right) {
            (Chunk::Num(left_n, left_raw), Chunk::Num(right_n, right_raw)) => {
                left_n.cmp(right_n).then(left_raw.cmp(right_raw))
            }
            (Chunk::Text(left), Chunk::Text(right)) => left.cmp(right),
            (Chunk::Num(_, raw), Chunk::Text(text)) => raw.cmp(text),
            (Chunk::Text(text), Chunk::Num(_, raw)) => text.cmp(raw),
        };
        if order != std::cmp::Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

enum Chunk {
    Text(String),
    Num(u128, String),
}

fn chunks(text: &str) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.peek().copied() {
        if ch.is_ascii_digit() {
            let mut raw = String::new();
            while chars.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                raw.push(chars.next().unwrap_or('0'));
            }
            let number = raw.parse().unwrap_or(u128::MAX);
            chunks.push(Chunk::Num(number, raw));
        } else {
            let mut raw = String::new();
            while chars.peek().is_some_and(|ch| !ch.is_ascii_digit()) {
                raw.push(chars.next().unwrap_or(' '));
            }
            chunks.push(Chunk::Text(raw));
        }
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Image;
    use crate::output::{FormatState, OutputFormat};
    use crate::value::Rgba;

    #[test]
    fn natural_sort_puts_img2_before_img10() {
        assert_eq!(
            natural_cmp("img2.png", "img10.png"),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            natural_cmp("img10.png", "img2.png"),
            std::cmp::Ordering::Greater
        );
    }

    #[test]
    fn a_folder_of_images_is_resized_named_and_saved() {
        let root = std::env::temp_dir().join(format!(
            "bedabelizer-batch-{}-{}",
            std::process::id(),
            std::process::id()
        ));
        let input = root.join("in");
        let output = root.join("out");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&input).unwrap();
        let red = Image::from_rgba8(4, 2, [200, 10, 10, 255].repeat(8)).unwrap();
        let blue = Image::from_rgba8(4, 2, [10, 10, 200, 255].repeat(8)).unwrap();
        let format = FormatState {
            format: OutputFormat::Png,
            quality: 80,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        std::fs::write(
            input.join("img10.png"),
            crate::io::encode(&blue, &format).unwrap(),
        )
        .unwrap();
        std::fs::write(
            input.join("img2.png"),
            crate::io::encode(&red, &format).unwrap(),
        )
        .unwrap();
        std::fs::write(input.join("notes.txt"), b"not an image").unwrap();
        let stack = Stack::from_json(
            r#"{
              "version": 1,
              "lines": [
                {"id": "r", "fn": "resize_pct", "params": {"percent": 50, "filter": "nearest"}},
                {"id": "c", "fn": "crop_px", "params": {"rect": [0, 0, 1, 1]}},
                {"id": "f", "fn": "flip_h"},
                {"id": "n", "fn": "set_name", "params": {"prefix": "web-", "suffix": "-final", "number": true}},
                {"id": "m", "fn": "set_format", "params": {"format": "png"}},
                {"id": "s", "fn": "save", "params": {"if_exists": "overwrite"}}
              ]
            }"#,
        )
        .unwrap();
        let report = run_batch(&BatchRequest {
            stack,
            input: input.clone(),
            output: output.clone(),
            settings: Settings {
                jobs: Some(2),
                ..Settings::default()
            },
            recursive: false,
            dry_run: false,
            allow_no_save: false,
        })
        .unwrap();
        assert_eq!(report.written(), 2);
        assert_eq!(report.failed(), 0);
        let first = output.join("web-img2-final-1.png");
        let second = output.join("web-img10-final-2.png");
        assert!(first.is_file(), "missing {}", first.display());
        assert!(second.is_file(), "missing {}", second.display());
        let (image, _) = decode(&first, &Settings::default()).unwrap();
        assert_eq!((image.width(), image.height()), (1, 1));
        assert_eq!(image.pixel(0, 0)[0], 200);
        let _ = std::fs::remove_dir_all(&root);
    }
}
