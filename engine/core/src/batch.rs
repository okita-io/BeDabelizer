//! Discover images in a folder and run the stack on each one.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
    /// Run on exactly these images, in this order, instead of the images in `input`.
    pub files: Vec<PathBuf>,
    /// Write each result into its source image's own folder. `output` is then ignored.
    /// A result that would replace its own source is still refused.
    pub beside_sources: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Written,
    SkippedExists,
    SkippedUnreadable,
    SkippedByRule,
    Failed,
    /// The run was cancelled before this file started.
    Cancelled,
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
    pub cancelled: bool,
}

/// Shared handle for watching and stopping a running batch. Share it between the
/// thread that runs the batch and the thread that reports progress or cancels.
#[derive(Debug, Default)]
pub struct BatchControl {
    cancel: AtomicBool,
    total: AtomicUsize,
    done: AtomicUsize,
}

impl BatchControl {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stop starting new files. Files already being written finish.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Files finished (including cancelled ones) and the total for this run.
    #[must_use]
    pub fn progress(&self) -> (usize, usize) {
        (
            self.done.load(Ordering::SeqCst),
            self.total.load(Ordering::SeqCst),
        )
    }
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

    #[must_use]
    pub fn cancelled_files(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.status == FileStatus::Cancelled)
            .count()
    }

    /// The report as JSON with counts, for tools that read it as data.
    #[must_use]
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "dry_run": self.dry_run,
            "cancelled": self.cancelled,
            "written": self.written(),
            "skipped": self.skipped(),
            "failed": self.failed(),
            "cancelled_files": self.cancelled_files(),
            "files": serde_json::to_value(&self.files).unwrap_or_default(),
        })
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
        let verb = if self.dry_run {
            "would write"
        } else {
            "written"
        };
        lines.push(format!("{verb}: {}", self.written()));
        lines.push(format!("skipped: {}", self.skipped()));
        lines.push(format!("failed: {}", self.failed()));
        if self.cancelled {
            lines.push(format!("cancelled: {} not started", self.cancelled_files()));
        }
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
            let status = if self.dry_run && file.status == FileStatus::Written {
                "Would write".to_owned()
            } else {
                format!("{:?}", file.status)
            };
            lines.push(format!(
                "{status} {} {outputs} {detail}",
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

/// Every readable image in `root` in the order a batch would process them: natural order of
/// the path inside the folder, so `img2` comes before `img10`. With `recursive` it includes
/// subfolders. The window uses this to step through a folder.
pub fn list_images(root: &Path, recursive: bool) -> Result<Vec<PathBuf>> {
    if !root.is_dir() {
        return Err(EngineError::new(
            ErrorCode::Setup,
            format!("{} is not a folder", root.display()),
        ));
    }
    // The paths go back to the window, which compares them with the paths it was given, so
    // they must not carry the prefix Windows adds when it canonicalizes.
    let root =
        plain_path(root.canonicalize().map_err(|err| {
            EngineError::new(ErrorCode::Io, format!("{}: {err}", root.display()))
        })?);
    let (mut candidates, _unreadable) = discover(&root, recursive)?;
    candidates.sort_by(|left, right| {
        natural_cmp(&sort_key(&root, &left.path), &sort_key(&root, &right.path))
    });
    Ok(candidates
        .into_iter()
        .map(|candidate| candidate.path)
        .collect())
}

/// `text` without the `\\?\` prefix that Windows puts on a canonical path: `\\?\C:\a` is
/// `C:\a` and `\\?\UNC\host\share` is `\\host\share`. `None` when there is no such prefix.
pub(crate) fn strip_verbatim(text: &str) -> Option<String> {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{rest}"));
    }
    let rest = text.strip_prefix(r"\\?\")?;
    let mut chars = rest.chars();
    let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    (drive && chars.next() == Some(':')).then(|| rest.to_owned())
}

/// A canonical path as other programs write it. Only Windows paths change.
fn plain_path(path: PathBuf) -> PathBuf {
    if !cfg!(windows) {
        return path;
    }
    match strip_verbatim(&path.to_string_lossy()) {
        Some(text) => PathBuf::from(text),
        None => path,
    }
}

/// Run `stack` on every readable image in `input`, writing into `output`.
pub fn run_batch(request: &BatchRequest) -> Result<Report> {
    run_batch_with(request, &BatchControl::new())
}

/// Like `run_batch`, with a handle to read progress and to cancel.
pub fn run_batch_with(request: &BatchRequest, control: &BatchControl) -> Result<Report> {
    let registry = builtin_registry();
    let backends = Backends::available();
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
    // The images come from an explicit list, from one image file (a batch of one), or from
    // the images in a folder.
    let listed: Vec<PathBuf> = if !request.files.is_empty() {
        request.files.clone()
    } else if request.input.is_file() {
        vec![request.input.clone()]
    } else {
        Vec::new()
    };
    let (mut candidates, mut unreadable, output) = if listed.is_empty() {
        if request.beside_sources {
            return Err(EngineError::new(
                ErrorCode::Setup,
                "saving beside the originals needs a list of images; a folder run needs an output folder",
            ));
        }
        let (input, output) = check_directories(&request.input, &request.output, !request.dry_run)?;
        let (mut candidates, unreadable) = discover(&input, request.recursive)?;
        candidates.sort_by(|left, right| {
            natural_cmp(
                &sort_key(&input, &left.path),
                &sort_key(&input, &right.path),
            )
        });
        (candidates, unreadable, Some(output))
    } else {
        let output = if request.beside_sources {
            None
        } else {
            Some(prepare_output(&request.output, !request.dry_run)?)
        };
        let (candidates, unreadable) = discover_files(&listed)?;
        (candidates, unreadable, output)
    };
    for (index, candidate) in candidates.iter_mut().enumerate() {
        candidate.index = index;
    }
    let mut planned = Vec::with_capacity(candidates.len());
    for candidate in &candidates {
        let folder = match &output {
            Some(output) => output.clone(),
            None => candidate
                .path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default(),
        };
        let saves = plan_saves(&request.stack, &registry, candidate, &folder, &planned)?;
        // Never write over the image being read.
        if let Some(clash) = saves.iter().find(|save| save.path == candidate.path) {
            return Err(EngineError::new(
                ErrorCode::Setup,
                format!(
                    "{} would be written over its own source image",
                    clash.path.display()
                ),
            ));
        }
        planned.push(saves);
    }
    resolve_overwrites(&mut planned);
    control.total.store(candidates.len(), Ordering::SeqCst);
    control.done.store(0, Ordering::SeqCst);
    if request.dry_run {
        let mut files = unreadable;
        for (candidate, saves) in candidates.iter().zip(planned) {
            files.push(report_from_plan(&candidate.path, &saves));
        }
        return Ok(Report {
            files,
            dry_run: true,
            cancelled: false,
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
                if control.is_cancelled() {
                    control.done.fetch_add(1, Ordering::SeqCst);
                    return FileReport {
                        source: candidate.path.clone(),
                        status: FileStatus::Cancelled,
                        outputs: Vec::new(),
                        message: Some("the run was cancelled before this file started".to_owned()),
                        code: Some(ErrorCode::Cancelled.as_str().to_owned()),
                    };
                }
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    process_one(candidate, stack, &registry, settings, saves)
                }));
                control.done.fetch_add(1, Ordering::SeqCst);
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
        cancelled: control.is_cancelled(),
    })
}

/// When several files in one run map to the same output path under the overwrite
/// policy, the file that comes last in discovery order keeps the path. Earlier files are
/// marked superseded instead of racing each other on separate threads.
fn resolve_overwrites(planned: &mut [Vec<PlannedSave>]) {
    let mut last_writer: HashMap<PathBuf, usize> = HashMap::new();
    for (file, saves) in planned.iter().enumerate() {
        for save in saves.iter().filter(|save| save.action == SaveAction::Write) {
            last_writer.insert(save.path.clone(), file);
        }
    }
    for (file, saves) in planned.iter_mut().enumerate() {
        for save in saves.iter_mut() {
            if save.action == SaveAction::Write && last_writer.get(&save.path) != Some(&file) {
                save.action = SaveAction::SkipSuperseded;
            }
        }
    }
}

fn status_of(actions: impl Iterator<Item = SaveAction> + Clone) -> FileStatus {
    if actions.clone().any(|action| action == SaveAction::Write) {
        FileStatus::Written
    } else if actions
        .into_iter()
        .any(|action| matches!(action, SaveAction::SkipExists | SaveAction::SkipSuperseded))
    {
        FileStatus::SkippedExists
    } else {
        FileStatus::Written
    }
}

fn skip_message(actions: impl Iterator<Item = SaveAction> + Clone) -> Option<String> {
    if actions.clone().any(|action| action == SaveAction::Write) {
        return None;
    }
    if actions
        .clone()
        .any(|action| action == SaveAction::SkipSuperseded)
    {
        return Some("a later file with the same output name replaces this one".to_owned());
    }
    None
}

fn report_from_plan(source: &Path, saves: &[PlannedSave]) -> FileReport {
    let actions = saves.iter().map(|save| save.action);
    FileReport {
        source: source.to_path_buf(),
        status: status_of(actions.clone()),
        outputs: saves.iter().map(|save| save.path.clone()).collect(),
        message: skip_message(actions),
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
        &Backends::available(),
        image,
        &source,
        settings,
        saves.to_vec(),
        true,
        None,
    ) {
        Ok(result) => {
            if let Some(rule) = result.skipped {
                return FileReport {
                    source: candidate.path.clone(),
                    status: FileStatus::SkippedByRule,
                    outputs: Vec::new(),
                    message: Some(rule),
                    code: None,
                };
            }
            let actions = result.saves.iter().map(|save| save.action);
            let warnings = (!result.warnings.is_empty())
                .then(|| format!("warning: {}", result.warnings.join("; ")));
            FileReport {
                source: candidate.path.clone(),
                status: status_of(actions.clone()),
                message: skip_message(actions).or(warnings),
                outputs: result.saves.into_iter().map(|save| save.path).collect(),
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
    let mut exif: Option<Option<Vec<u8>>> = None;
    for (index, line) in stack.lines().iter().enumerate() {
        if !line.enabled {
            continue;
        }
        match line.func.as_str() {
            "set_name" => {
                let spec = registry.spec("set_name").expect("set_name is registered");
                let text = bound_text(stack, registry, index, candidate, &mut exif);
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

/// The String a Set name line reads, worked out before the image runs so the output names
/// can be planned up front. It covers every operation that produces a String: fixed text,
/// the original file name, and EXIF fields. EXIF is read from the file once per source and
/// is taken as gone after a line that strips it.
fn bound_text(
    stack: &Stack,
    registry: &Registry,
    index: usize,
    candidate: &Candidate,
    exif: &mut Option<Option<Vec<u8>>>,
) -> Option<String> {
    let Ok(Some(position)) =
        crate::stack::find_producer(stack, registry, index, "text", ValueKind::String, false)
    else {
        return None;
    };
    let line = &stack.lines()[position];
    let param = |key: &str| line.params.get(key).and_then(serde_json::Value::as_str);
    let text = match line.func.as_str() {
        "text" => param("text").map(ToOwned::to_owned),
        "name_with_ext" => Some(candidate.file_name.clone()),
        "name_no_ext" => Some(candidate.stem.clone()),
        "meta_field" | "date_taken" => {
            let fields: Vec<&str> = if line.func == "meta_field" {
                vec![param("field").unwrap_or("ImageDescription")]
            } else {
                vec!["DateTimeOriginal", "DateTime"]
            };
            // The newest earlier line that strips EXIF or writes one of these fields decides.
            // A write that reads its value from another line cannot be known here.
            let decided = stack.lines()[..position].iter().rev().find_map(|earlier| {
                if !earlier.enabled {
                    return None;
                }
                match earlier.func.as_str() {
                    "strip_all" | "strip_exif" => Some(None),
                    "set_meta" => {
                        let written = earlier
                            .params
                            .get("field")
                            .and_then(serde_json::Value::as_str)?;
                        if !fields.contains(&written) {
                            return None;
                        }
                        let value = earlier
                            .params
                            .get("value")
                            .and_then(serde_json::Value::as_str);
                        Some(value.map(ToOwned::to_owned))
                    }
                    _ => None,
                }
            });
            let raw = match decided {
                Some(value) => value,
                None => exif
                    .get_or_insert_with(|| io::read_exif(&candidate.path))
                    .as_deref()
                    .and_then(|exif| {
                        fields
                            .iter()
                            .find_map(|field| crate::exif::text(exif, field))
                    }),
            };
            if line.func == "meta_field" {
                raw
            } else {
                raw.map(|raw| {
                    crate::values::format_date(&raw, param("pattern").unwrap_or("%Y-%m-%d"))
                })
            }
        }
        _ => None,
    };
    text.filter(|text| !text.is_empty())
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
    let output = prepare_output(output, create_output)?;
    if output == input || output.starts_with(&input) {
        return Err(EngineError::new(
            ErrorCode::Setup,
            "the output directory must not be the input directory or a folder inside it",
        ));
    }
    Ok((input, output))
}

fn prepare_output(output: &Path, create_output: bool) -> Result<PathBuf> {
    if create_output {
        std::fs::create_dir_all(output)
            .map_err(|err| EngineError::new(ErrorCode::Io, err.to_string()))?;
    }
    if output.exists() {
        output
            .canonicalize()
            .map_err(|err| EngineError::new(ErrorCode::Setup, err.to_string()))
    } else if let Some(parent) = output.parent().filter(|parent| parent.exists()) {
        let parent = parent
            .canonicalize()
            .map_err(|err| EngineError::new(ErrorCode::Setup, err.to_string()))?;
        Ok(parent.join(output.file_name().unwrap_or_default()))
    } else {
        Err(EngineError::new(
            ErrorCode::Setup,
            format!("output directory {} is not available", output.display()),
        ))
    }
}

/// The given image files as a batch, in the order given. A file listed twice runs once.
/// A file that is not a readable image is reported, not fatal.
fn discover_files(files: &[PathBuf]) -> Result<(Vec<Candidate>, Vec<FileReport>)> {
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    let mut unreadable = Vec::new();
    for file in files {
        let path = file.canonicalize().map_err(|err| {
            EngineError::new(ErrorCode::Setup, format!("{}: {err}", file.display()))
        })?;
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(format_name) = io::sniff_format(&path) else {
            unreadable.push(FileReport {
                source: path,
                status: FileStatus::SkippedUnreadable,
                outputs: Vec::new(),
                message: Some("the file is not a readable image".to_owned()),
                code: Some(ErrorCode::Decode.as_str().to_owned()),
            });
            continue;
        };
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
            relative_dir: PathBuf::new(),
            file_name,
            stem,
            format_name,
            index: 0,
        });
    }
    Ok((candidates, unreadable))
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
                if recursive
                    && let Ok(canonical) = path.canonicalize()
                    && seen.insert(canonical)
                {
                    dirs.push(path);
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
    use crate::io::decode;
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
            files: Vec::new(),
            beside_sources: false,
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

    #[test]
    fn repo_images_become_opaque_1024_webp_squares() {
        let input = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test");
        let sources: Vec<_> = std::fs::read_dir(&input)
            .map(|dir| {
                dir.filter_map(|entry| entry.ok())
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if sources.is_empty() {
            eprintln!("skipping: no PNG files in {}", input.display());
            return;
        }
        let output =
            std::env::temp_dir().join(format!("bedabelizer-square-webp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&output);
        std::fs::create_dir_all(&output).unwrap();
        // The samples are 1200×608 or 832×1216. A long edge of 1024 would leave
        // the other side shorter than 1024, so the square crop would not fit.
        // The short edge is brought to 1024 and the leftover long edge is cropped.
        let stack = Stack::from_json(
            r##"{
              "version": 1,
              "lines": [
                {"id": "r", "fn": "resize_short", "params": {"length": 1024, "allow_upscale": true, "filter": "lanczos"}},
                {"id": "c", "fn": "crop_aspect", "params": {"ratio_w": 1, "ratio_h": 1, "anchor": "center"}},
                {"id": "f", "fn": "flatten_alpha", "params": {"background": "#ffffffff"}},
                {"id": "m", "fn": "set_format", "params": {"format": "webp"}},
                {"id": "s", "fn": "save", "params": {"if_exists": "overwrite", "metadata": "strip"}}
              ]
            }"##,
        )
        .unwrap();
        let report = run_batch(&BatchRequest {
            stack,
            input: input.clone(),
            output: output.clone(),
            settings: Settings::default(),
            recursive: false,
            dry_run: false,
            allow_no_save: false,
            files: Vec::new(),
            beside_sources: false,
        })
        .unwrap();
        assert_eq!(report.failed(), 0, "{report:?}");
        assert_eq!(report.written(), sources.len(), "{report:?}");
        for source in &sources {
            let stem = source.file_stem().unwrap().to_str().unwrap();
            let written = output.join(format!("{stem}.webp"));
            assert!(written.is_file(), "missing {}", written.display());
            let (image, _) = decode(&written, &Settings::default()).unwrap();
            assert_eq!((image.width(), image.height()), (1024, 1024), "{stem}");
            assert!(
                image.to_rgba8_vec().chunks_exact(4).all(|px| px[3] == 255),
                "{stem} still has transparency"
            );
        }
        let _ = std::fs::remove_dir_all(&output);
    }

    fn scratch(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("bedabelizer-batch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("in")).unwrap();
        root
    }

    fn write_image(path: &Path, rgb: [u8; 3], format: OutputFormat) {
        let image = Image::from_rgba8(2, 2, [rgb[0], rgb[1], rgb[2], 255].repeat(4)).unwrap();
        let state = FormatState {
            format,
            quality: 90,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        std::fs::write(path, crate::io::encode(&image, &state).unwrap()).unwrap();
    }

    fn png_stack(policy: &str) -> Stack {
        Stack::from_json(&format!(
            r#"{{"version":1,"lines":[
              {{"id":"m","fn":"set_format","params":{{"format":"png"}}}},
              {{"id":"s","fn":"save","params":{{"if_exists":"{policy}"}}}}]}}"#
        ))
        .unwrap()
    }

    fn request(root: &Path, stack: Stack, jobs: usize) -> BatchRequest {
        BatchRequest {
            stack,
            input: root.join("in"),
            output: root.join("out"),
            settings: Settings {
                jobs: Some(jobs),
                ..Settings::default()
            },
            recursive: false,
            dry_run: false,
            allow_no_save: false,
            files: Vec::new(),
            beside_sources: false,
        }
    }

    #[test]
    fn overwrite_with_colliding_names_is_deterministic_and_the_last_file_wins() {
        // a.bmp sorts before a.png, and both become a.png.
        for jobs in [1, 8] {
            let root = scratch(&format!("overwrite-{jobs}"));
            write_image(&root.join("in/a.bmp"), [200, 0, 0], OutputFormat::Bmp);
            write_image(&root.join("in/a.png"), [0, 0, 200], OutputFormat::Png);
            let report = run_batch(&request(&root, png_stack("overwrite"), jobs)).unwrap();
            assert_eq!(report.failed(), 0);
            assert_eq!(report.written(), 1, "{}", report.to_text());
            assert_eq!(report.skipped(), 1, "{}", report.to_text());
            let (image, _) = decode(&root.join("out/a.png"), &Settings::default()).unwrap();
            assert_eq!(image.pixel(0, 0)[2], 200, "the later file must win");
            let first = report
                .files
                .iter()
                .find(|file| file.source.ends_with("a.bmp"))
                .unwrap();
            assert_eq!(first.status, FileStatus::SkippedExists);
            assert!(first.message.as_deref().unwrap().contains("later file"));
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn dry_run_reports_the_same_superseded_file() {
        let root = scratch("dry-overwrite");
        write_image(&root.join("in/a.bmp"), [200, 0, 0], OutputFormat::Bmp);
        write_image(&root.join("in/a.png"), [0, 0, 200], OutputFormat::Png);
        let mut req = request(&root, png_stack("overwrite"), 2);
        req.dry_run = true;
        let report = run_batch(&req).unwrap();
        assert_eq!(report.written(), 1);
        assert_eq!(report.skipped(), 1);
        assert!(!root.join("out/a.png").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_before_start_writes_nothing_and_reports_every_file() {
        let root = scratch("cancel");
        for name in ["a", "b", "c"] {
            write_image(
                &root.join(format!("in/{name}.png")),
                [1, 2, 3],
                OutputFormat::Png,
            );
        }
        let control = BatchControl::new();
        control.cancel();
        let report = run_batch_with(&request(&root, png_stack("skip"), 2), &control).unwrap();
        assert!(report.cancelled);
        assert_eq!(report.cancelled_files(), 3);
        assert_eq!(report.written(), 0);
        assert!(
            std::fs::read_dir(root.join("out"))
                .unwrap()
                .next()
                .is_none()
        );
        assert_eq!(control.progress(), (3, 3));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn progress_reaches_the_total_on_a_normal_run() {
        let root = scratch("progress");
        for name in ["a", "b"] {
            write_image(
                &root.join(format!("in/{name}.png")),
                [1, 2, 3],
                OutputFormat::Png,
            );
        }
        let control = BatchControl::new();
        let report = run_batch_with(&request(&root, png_stack("skip"), 2), &control).unwrap();
        assert!(!report.cancelled);
        assert_eq!(report.written(), 2);
        assert_eq!(control.progress(), (2, 2));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_sixteen_bit_png_survives_a_save_only_stack() {
        let root = scratch("deep");
        let image =
            Image::from_rgba16(2, 1, vec![0, 0, 0, 65535, 40000, 40000, 40000, 65535]).unwrap();
        let state = FormatState {
            format: OutputFormat::Png,
            quality: 90,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        std::fs::write(
            root.join("in/deep.png"),
            crate::io::encode(&image, &state).unwrap(),
        )
        .unwrap();
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
              {"id":"f","fn":"flip_h"},
              {"id":"c","fn":"crop_px","params":{"rect":[0,0,2,1]}},
              {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        let report = run_batch(&request(&root, stack, 1)).unwrap();
        assert_eq!(report.failed(), 0, "{}", report.to_text());
        let (out, _) = decode(&root.join("out/deep.png"), &Settings::default()).unwrap();
        assert!(out.is_rgba16());
        assert_eq!(out.to_rgba16_vec()[..4], [40000, 40000, 40000, 65535]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn metadata_is_kept_through_edits_by_default_and_stripped_on_request() {
        let mut tagged = Image::from_rgba8(4, 4, [10, 20, 30, 255].repeat(16)).unwrap();
        tagged.metadata.icc = Some(b"profile-bytes".to_vec());
        tagged.metadata.exif = Some(b"MM\0*\0\0\0\x08\0\0\0\0\0\0".to_vec());
        let state = FormatState {
            format: OutputFormat::Png,
            quality: 90,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        for (policy, expect_kept) in [("keep", true), ("strip", false)] {
            let root = scratch(&format!("metadata-{policy}"));
            std::fs::write(
                root.join("in/m.png"),
                crate::io::encode(&tagged, &state).unwrap(),
            )
            .unwrap();
            let stack = Stack::from_json(&format!(
                r#"{{"version":1,"lines":[
                  {{"id":"r","fn":"resize_pct","params":{{"percent":50,"filter":"nearest"}}}},
                  {{"id":"s","fn":"save","params":{{"if_exists":"overwrite","metadata":"{policy}"}}}}]}}"#
            ))
            .unwrap();
            let report = run_batch(&request(&root, stack, 1)).unwrap();
            assert_eq!(report.failed(), 0, "{}", report.to_text());
            let (out, _) = decode(&root.join("out/m.png"), &Settings::default()).unwrap();
            assert_eq!((out.width(), out.height()), (2, 2));
            assert_eq!(out.metadata.icc.is_some(), expect_kept, "{policy}: ICC");
            assert_eq!(out.metadata.exif.is_some(), expect_kept, "{policy}: EXIF");
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn a_single_file_runs_as_a_batch_of_one_and_never_overwrites_its_source() {
        let root = scratch("single");
        write_image(&root.join("in/photo.png"), [9, 9, 9], OutputFormat::Png);
        let mut req = request(&root, png_stack("overwrite"), 1);
        req.input = root.join("in/photo.png");
        let report = run_batch(&req).unwrap();
        assert_eq!(report.written(), 1, "{}", report.to_text());
        assert!(root.join("out/photo.png").is_file());

        // The output folder is the source's own folder, so the result would be the source.
        req.output = root.join("in");
        let err = run_batch(&req).unwrap_err();
        assert_eq!(err.code, ErrorCode::Setup);
        assert!(err.message.contains("own source"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_report_value_carries_counts_and_files() {
        let root = scratch("value");
        write_image(&root.join("in/a.png"), [1, 2, 3], OutputFormat::Png);
        let report = run_batch(&request(&root, png_stack("skip"), 1)).unwrap();
        let value = report.to_value();
        assert_eq!(value["written"], 1);
        assert_eq!(value["files"][0]["status"], "written");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_set_name_line_can_take_its_name_from_an_exif_field_and_from_the_file_name() {
        let root = scratch("string-names");
        let mut tagged = Image::from_rgba8(2, 2, [1, 2, 3, 255].repeat(4)).unwrap();
        tagged.metadata.exif = crate::exif::with_text(None, "ImageDescription", "beach");
        let state = FormatState {
            format: OutputFormat::Png,
            quality: 90,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        std::fs::write(
            root.join("in/IMG_1.png"),
            crate::io::encode(&tagged, &state).unwrap(),
        )
        .unwrap();
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
              {"id":"m","fn":"meta_field","params":{"field":"ImageDescription"}},
              {"id":"n","fn":"set_name","params":{"prefix":"x-"}},
              {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        let report = run_batch(&request(&root, stack, 1)).unwrap();
        assert_eq!(report.failed(), 0, "{}", report.to_text());
        assert!(
            root.join("out/x-beach.png").is_file(),
            "{}",
            report.to_text()
        );

        // The original name, taken from the source, works the same way.
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
              {"id":"m","fn":"name_no_ext"},
              {"id":"n","fn":"set_name","params":{"suffix":"-copy"}},
              {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        let report = run_batch(&request(&root, stack, 1)).unwrap();
        assert_eq!(report.failed(), 0);
        assert!(
            root.join("out/IMG_1-copy.png").is_file(),
            "{}",
            report.to_text()
        );

        // A line that strips EXIF first leaves nothing to read, so the original name stays.
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
              {"id":"x","fn":"strip_exif"},
              {"id":"m","fn":"meta_field","params":{"field":"ImageDescription"}},
              {"id":"n","fn":"set_name","params":{"prefix":"z-"}},
              {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        run_batch(&request(&root, stack, 1)).unwrap();
        assert!(root.join("out/z-IMG_1.png").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_planned_name_follows_a_set_meta_line_and_a_depth_drop_is_reported() {
        let root = scratch("set-meta-name");
        write_image(&root.join("in/p.png"), [1, 2, 3], OutputFormat::Png);
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
              {"id":"w","fn":"set_meta","params":{"field":"ImageDescription","value":"sunset"}},
              {"id":"m","fn":"meta_field","params":{"field":"ImageDescription"}},
              {"id":"n","fn":"set_name","params":{"prefix":"v-"}},
              {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        let report = run_batch(&request(&root, stack, 1)).unwrap();
        assert_eq!(report.failed(), 0, "{}", report.to_text());
        assert!(
            root.join("out/v-sunset.png").is_file(),
            "{}",
            report.to_text()
        );
        let _ = std::fs::remove_dir_all(&root);

        let root = scratch("depth-warning");
        let deep =
            Image::from_rgba16(2, 1, vec![100, 200, 300, 65535, 4000, 5000, 6000, 65535]).unwrap();
        let state = FormatState {
            format: OutputFormat::Png,
            quality: 90,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        std::fs::write(
            root.join("in/deep.png"),
            crate::io::encode(&deep, &state).unwrap(),
        )
        .unwrap();
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
              {"id":"i","fn":"invert_color"},
              {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        let report = run_batch(&request(&root, stack, 1)).unwrap();
        assert_eq!(report.written(), 1);
        let message = report.files[0].message.clone().unwrap_or_default();
        assert!(
            message.contains("16-bit"),
            "the file report says depth was lost: {message:?}"
        );
        let _ = std::fs::remove_dir_all(&root);

        // A stack that only rearranges pixels keeps the depth and says nothing.
        let root = scratch("depth-kept");
        std::fs::write(
            root.join("in/deep.png"),
            crate::io::encode(&deep, &state).unwrap(),
        )
        .unwrap();
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
              {"id":"f","fn":"flip_h"},
              {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        let report = run_batch(&request(&root, stack, 1)).unwrap();
        assert!(
            report.files[0].message.is_none(),
            "{:?}",
            report.files[0].message
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn listing_a_folder_gives_images_in_batch_order() {
        let root = scratch("list");
        for name in ["img10.png", "img2.png", "img1.png"] {
            write_image(&root.join("in").join(name), [1, 2, 3], OutputFormat::Png);
        }
        std::fs::write(root.join("in/notes.txt"), b"not an image").unwrap();
        std::fs::create_dir_all(root.join("in/sub")).unwrap();
        write_image(&root.join("in/sub/deep.png"), [1, 2, 3], OutputFormat::Png);
        let names = |list: Vec<PathBuf>| -> Vec<String> {
            list.iter()
                .map(|path| {
                    path.strip_prefix(plain_path(root.join("in").canonicalize().unwrap()))
                        .unwrap()
                        .display()
                        .to_string()
                        .replace('\\', "/")
                })
                .collect()
        };
        assert_eq!(
            names(list_images(&root.join("in"), false).unwrap()),
            ["img1.png", "img2.png", "img10.png"]
        );
        assert_eq!(
            names(list_images(&root.join("in"), true).unwrap()),
            ["img1.png", "img2.png", "img10.png", "sub/deep.png"]
        );
        assert!(
            list_images(&root.join("in/img1.png"), false).is_err(),
            "a file is not a folder"
        );
        assert!(list_images(&root.join("empty"), false).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_list_of_images_runs_in_order_and_can_save_beside_each_original() {
        let root = scratch("list-run");
        std::fs::create_dir_all(root.join("in/a")).unwrap();
        std::fs::create_dir_all(root.join("in/b")).unwrap();
        write_image(&root.join("in/a/z.png"), [1, 2, 3], OutputFormat::Png);
        write_image(
            &root.join("in/a/left-out.png"),
            [1, 2, 3],
            OutputFormat::Png,
        );
        write_image(&root.join("in/b/y.png"), [1, 2, 3], OutputFormat::Png);
        std::fs::write(root.join("in/b/notes.txt"), b"text").unwrap();
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
              {"id":"n","fn":"set_name","params":{"suffix":"-web","number":true}},
              {"id":"m","fn":"set_format","params":{"format":"png"}},
              {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        let mut req = request(&root, stack.clone(), 2);
        req.files = vec![
            root.join("in/b/y.png"),
            root.join("in/a/z.png"),
            root.join("in/b/y.png"),
            root.join("in/b/notes.txt"),
        ];
        req.beside_sources = true;
        let report = run_batch(&req).unwrap();
        assert_eq!(report.written(), 2, "{}", report.to_text());
        assert_eq!(report.skipped(), 1, "the text file is reported, not fatal");
        // The listed order sets the numbers, and each result lands next to its original.
        assert!(
            root.join("in/b/y-web-1.png").is_file(),
            "{}",
            report.to_text()
        );
        assert!(
            root.join("in/a/z-web-2.png").is_file(),
            "{}",
            report.to_text()
        );
        assert!(
            !root.join("in/a/left-out-web-1.png").exists(),
            "unlisted images are left alone"
        );
        assert!(!root.join("out").exists(), "the output folder is not used");

        // With an output folder the same list lands there.
        req.beside_sources = false;
        let report = run_batch(&req).unwrap();
        assert_eq!(report.written(), 2);
        assert!(root.join("out/y-web-1.png").is_file());

        // A result that would replace its original is refused before anything is written.
        let plain = Stack::from_json(
            r#"{"version":1,"lines":[{"id":"s","fn":"save","params":{"if_exists":"overwrite"}}]}"#,
        )
        .unwrap();
        let mut req = request(&root, plain, 1);
        req.files = vec![root.join("in/a/left-out.png")];
        req.beside_sources = true;
        let err = run_batch(&req).unwrap_err();
        assert!(err.message.contains("own source"), "{}", err.message);

        // Beside-sources without a list is refused: a folder run needs an output folder.
        let mut req = request(&root, stack, 1);
        req.beside_sources = true;
        assert_eq!(run_batch(&req).unwrap_err().code, ErrorCode::Setup);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn save_writes_the_flattened_picture_when_a_layer_is_active() {
        let root =
            std::env::temp_dir().join(format!("bedabelizer-layer-save-{}", std::process::id()));
        let input = root.join("in");
        let output = root.join("out");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&input).unwrap();
        let green = Image::from_rgba8(8, 8, [0, 255, 0, 255].repeat(64)).unwrap();
        let format = FormatState {
            format: OutputFormat::Png,
            quality: 80,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        std::fs::write(
            input.join("a.png"),
            crate::io::encode(&green, &format).unwrap(),
        )
        .unwrap();
        // A black layer with a round hole, saved while that layer is the active one.
        let stack = Stack::from_json(
            r##"{"version": 1, "lines": [
                {"id": "a", "fn": "create_layer", "params": {"name": "v"}},
                {"id": "b", "fn": "set_layer", "params": {"layer": "v"}},
                {"id": "c", "fn": "rect", "params": {"rect": [0, 0, 8, 8]}},
                {"id": "d", "fn": "select_rect"},
                {"id": "e", "fn": "color_preset", "params": {"color": "#000000ff"}},
                {"id": "f", "fn": "fill_selected_color"},
                {"id": "g", "fn": "select_ellipse"},
                {"id": "h", "fn": "delete_selected"},
                {"id": "s", "fn": "save", "params": {"if_exists": "overwrite"}}
            ]}"##,
        )
        .unwrap();
        let report = run_batch(&BatchRequest {
            stack,
            input,
            output: output.clone(),
            settings: Settings::default(),
            recursive: false,
            dry_run: false,
            allow_no_save: false,
            files: Vec::new(),
            beside_sources: false,
        })
        .unwrap();
        assert_eq!(report.written(), 1);
        let (saved, _) = decode(&output.join("a.png"), &Settings::default()).unwrap();
        assert_eq!(
            saved.pixel(4, 4),
            [0, 255, 0, 255],
            "the hole shows the photo"
        );
        assert_eq!(
            saved.pixel(0, 0),
            [0, 0, 0, 255],
            "the layer is black outside it"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
