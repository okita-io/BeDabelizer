//! `bedabelizer` command-line runner.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use bedabelizer_core::{
    BatchRequest, EngineError, ErrorCode, Settings, Stack, builtin_registry, run_batch, version,
};
use clap::{Parser, Subcommand, ValueEnum};

/// `println!` that exits quietly when stdout is closed (`| head`) instead of panicking.
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::print_line(&format!($($arg)*))
    };
}

fn print_line(line: &str) {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    if let Err(err) = writeln!(stdout, "{line}").and_then(|()| stdout.flush()) {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            std::process::exit(0);
        }
        eprintln!("failed writing to stdout: {err}");
        std::process::exit(1);
    }
}

#[derive(Parser)]
#[command(name = "bedabelizer", version, about = "Batch image editor")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a stack on every readable image in a folder.
    Run {
        #[arg(long)]
        stack: PathBuf,
        #[arg(long)]
        r#in: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        recursive: bool,
        #[arg(long)]
        jobs: Option<usize>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        report: Option<PathBuf>,
        #[arg(long, value_enum)]
        on_oob: Option<OobArg>,
        #[arg(long, value_enum, default_value_t = ReportFormat::Text)]
        format_report: ReportFormat,
        #[arg(long)]
        allow_no_save: bool,
    },
    /// Print alerts for a stack and exit non-zero when any exist.
    Check {
        #[arg(long)]
        stack: PathBuf,
    },
    /// List registered operations.
    Ops,
    /// List, download or remove optional components (ONNX Runtime, BiRefNet models).
    Components {
        #[command(subcommand)]
        action: Option<ComponentAction>,
    },
    /// Command the BeDabelizer app that is open on this computer.
    ///
    /// The app must have "Allow agents to control this app" switched on.
    App {
        /// Talk to this control socket instead of the newest running app.
        #[arg(long, global = true)]
        socket: Option<PathBuf>,
        #[command(subcommand)]
        action: AppAction,
    },
}

#[derive(Subcommand)]
enum ComponentAction {
    /// Show each component, its license, and whether it is installed (the default).
    List,
    /// Download a component. Prints its license; `--accept-license` agrees to it.
    Install {
        id: String,
        #[arg(long)]
        accept_license: bool,
    },
    /// Delete a downloaded component.
    Remove { id: String },
}

#[derive(Subcommand)]
enum AppAction {
    /// Show which app answers and whether control is on.
    Status,
    /// Send one raw JSON request and print the reply.
    Call { request: String },
    /// Print the stack in the window and its alerts.
    Stack,
    /// Add an operation to the stack in the window.
    Add {
        /// Operation id, for example `resize_pct`.
        func: String,
        /// A parameter as key=value. The value is JSON when it parses, else text.
        #[arg(long = "param", short = 'p')]
        params: Vec<String>,
        /// A line id, `start` or `end`. Default is below the selected line.
        #[arg(long)]
        after: Option<String>,
    },
    /// Change parameters of a line, keeping the ones you do not name.
    Set {
        id: String,
        /// key=value pairs. `key=null` puts a parameter back to its default.
        values: Vec<String>,
    },
    /// Turn a line on or off.
    Enable {
        id: String,
        #[arg(long)]
        off: bool,
    },
    /// Remove a line.
    Remove { id: String },
    /// Open an image in the window.
    Open { image: PathBuf },
    /// Save the window's preview as a PNG file.
    Preview {
        #[arg(long)]
        out: PathBuf,
    },
    /// Run the window's stack over a folder or one image.
    Run {
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        recursive: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Undo the last edit in the window.
    Undo,
    /// Redo the last undone edit in the window.
    Redo,
}

#[derive(Clone, Copy, ValueEnum)]
enum OobArg {
    Clamp,
    Fail,
}

#[derive(Clone, Copy, ValueEnum)]
enum ReportFormat {
    Text,
    Json,
}

impl std::fmt::Display for ReportFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Text => "text",
            Self::Json => "json",
        })
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{err}");
            exit_code(&err)
        }
    }
}

fn execute() -> bedabelizer_core::Result<ExitCode> {
    let cli = Cli::parse();
    match cli.command {
        Command::Run {
            stack,
            r#in,
            out,
            recursive,
            jobs,
            dry_run,
            report,
            on_oob,
            format_report,
            allow_no_save,
        } => {
            let text = std::fs::read_to_string(&stack).map_err(|err| {
                EngineError::new(ErrorCode::Setup, format!("{}: {err}", stack.display()))
            })?;
            let stack = Stack::from_json(&text)?;
            let mut settings = Settings::default();
            if let Some(jobs) = jobs {
                settings.jobs = Some(jobs.max(1));
            }
            if let Some(policy) = on_oob {
                settings.oob_policy = match policy {
                    OobArg::Clamp => bedabelizer_core::settings::OobPolicy::Clamp,
                    OobArg::Fail => bedabelizer_core::settings::OobPolicy::Fail,
                };
            }
            let result = run_batch(&BatchRequest {
                stack,
                input: r#in,
                output: out,
                settings,
                recursive,
                dry_run,
                allow_no_save,
                files: Vec::new(),
                beside_sources: false,
            })?;
            let body = match format_report {
                ReportFormat::Text => result.to_text(),
                ReportFormat::Json => result.to_json()?,
            };
            out!("{body}");
            if let Some(path) = report {
                std::fs::write(&path, body).map_err(|err| {
                    EngineError::new(ErrorCode::Io, format!("{}: {err}", path.display()))
                })?;
            }
            Ok(if result.failed() == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Command::Check { stack } => {
            let text = std::fs::read_to_string(&stack).map_err(|err| {
                EngineError::new(ErrorCode::Setup, format!("{}: {err}", stack.display()))
            })?;
            let stack = Stack::from_json(&text)?;
            let alerts = stack.alerts(
                &builtin_registry(),
                &bedabelizer_core::registry::Backends::available(),
            );
            if alerts.is_empty() {
                out!("no alerts");
                Ok(ExitCode::SUCCESS)
            } else {
                for alert in &alerts {
                    out!("{}: {} {}", alert.line_id, alert.code, alert.message);
                }
                Ok(ExitCode::from(2))
            }
        }
        Command::App { socket, action } => app_command(socket, action),
        Command::Components { action } => {
            components_command(action.unwrap_or(ComponentAction::List))
        }
        Command::Ops => {
            out!("bedabelizer {}", version());
            for spec in builtin_registry().list(bedabelizer_core::registry::Backends::available()) {
                out!("{}\t{}", spec.id, spec.name);
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Find the app to talk to: the given socket, or the newest one that answers.
fn find_app(socket: Option<PathBuf>) -> bedabelizer_core::Result<PathBuf> {
    if let Some(socket) = socket {
        return Ok(socket);
    }
    let dir = bedabelizer_core::control::control_dir();
    bedabelizer_core::control::discover(&dir)
        .into_iter()
        .next()
        .ok_or_else(|| {
            EngineError::new(
                ErrorCode::Setup,
                format!(
                    "no BeDabelizer app is accepting commands (looked in {}). Open the app and switch on \"Allow agents to control this app\".",
                    dir.display()
                ),
            )
        })
}

/// Send one request and return the reply, or the app's error as an `EngineError`.
fn ask(
    socket: &std::path::Path,
    request: &serde_json::Value,
) -> bedabelizer_core::Result<serde_json::Value> {
    let reply = bedabelizer_core::control::request(
        socket,
        &request.to_string(),
        Some(Duration::from_secs(600)),
    )?;
    let value: serde_json::Value = serde_json::from_str(&reply)
        .map_err(|err| EngineError::new(ErrorCode::Io, format!("the app sent bad JSON: {err}")))?;
    if value["ok"] == true {
        return Ok(value);
    }
    let code = match value["code"].as_str() {
        Some("E_USAGE") => ErrorCode::Usage,
        _ => ErrorCode::BackendFailed,
    };
    Err(EngineError::new(
        code,
        format!(
            "{}: {}",
            value["code"].as_str().unwrap_or("E_ERROR"),
            value["message"]
                .as_str()
                .unwrap_or("the app refused the request")
        ),
    ))
}

/// `key=value` where the value is JSON if it parses and plain text otherwise.
fn parse_pairs(
    pairs: &[String],
) -> bedabelizer_core::Result<serde_json::Map<String, serde_json::Value>> {
    let mut map = serde_json::Map::new();
    for pair in pairs {
        let (key, raw) = pair.split_once('=').ok_or_else(|| {
            EngineError::new(
                ErrorCode::Usage,
                format!("expected key=value, got \"{pair}\""),
            )
        })?;
        let value =
            serde_json::from_str(raw).unwrap_or_else(|_| serde_json::Value::String(raw.to_owned()));
        map.insert(key.to_owned(), value);
    }
    Ok(map)
}

fn print_stack(state: &serde_json::Value) {
    let lines = state["lines"].as_array().cloned().unwrap_or_default();
    if lines.is_empty() {
        out!("(empty stack)");
    }
    let selected = state["selection"].as_u64();
    for (index, line) in lines.iter().enumerate() {
        let mark = if selected == Some(index as u64) {
            ">"
        } else {
            " "
        };
        let off = if line["enabled"] == false {
            " (off)"
        } else {
            ""
        };
        out!(
            "{mark} {index} {} {}{off} {}",
            line["id"].as_str().unwrap_or("?"),
            line["fn"].as_str().unwrap_or("?"),
            line.get("params")
                .map_or(String::new(), ToString::to_string)
        );
    }
    for alert in state["alerts"].as_array().cloned().unwrap_or_default() {
        out!(
            "! {} {} {}",
            alert["line_id"].as_str().unwrap_or("?"),
            alert["code"].as_str().unwrap_or("?"),
            alert["message"].as_str().unwrap_or("")
        );
    }
}

fn decode_base64(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut bits = 0u32;
    let mut count = 0;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    out
}

fn app_command(socket: Option<PathBuf>, action: AppAction) -> bedabelizer_core::Result<ExitCode> {
    use serde_json::json;
    let socket = find_app(socket)?;
    match action {
        AppAction::Status => {
            let info = ask(&socket, &json!({"op": "info"}))?;
            out!(
                "BeDabelizer {} (pid {}) at {}",
                info["version"].as_str().unwrap_or("?"),
                info["pid"],
                socket.display()
            );
            out!("image: {}", info["state"]["image"]);
        }
        AppAction::Call { request } => {
            let value: serde_json::Value = serde_json::from_str(&request)
                .map_err(|err| EngineError::new(ErrorCode::Usage, format!("not JSON: {err}")))?;
            let reply = bedabelizer_core::control::request(&socket, &value.to_string(), None)?;
            out!("{reply}");
        }
        AppAction::Stack => print_stack(&ask(&socket, &json!({"op": "state"}))?["state"]),
        AppAction::Add {
            func,
            params,
            after,
        } => {
            let mut request = json!({"op": "insert", "fn": func, "params": parse_pairs(&params)?});
            if let Some(after) = after {
                request["after"] = json!(after);
            }
            let reply = ask(&socket, &request)?;
            out!("added {}", reply["id"].as_str().unwrap_or("?"));
        }
        AppAction::Set { id, values } => {
            ask(
                &socket,
                &json!({"op": "params", "id": id, "merge": true, "params": parse_pairs(&values)?}),
            )?;
        }
        AppAction::Enable { id, off } => {
            ask(&socket, &json!({"op": "enable", "id": id, "enabled": !off}))?;
        }
        AppAction::Remove { id } => {
            ask(&socket, &json!({"op": "remove", "id": id}))?;
        }
        AppAction::Open { image } => {
            let path = image.canonicalize().map_err(|err| {
                EngineError::new(ErrorCode::Io, format!("{}: {err}", image.display()))
            })?;
            ask(&socket, &json!({"op": "open_image", "path": path}))?;
        }
        AppAction::Preview { out } => {
            let reply = ask(&socket, &json!({"op": "preview", "quality": "full"}))?;
            let Some(png) = reply["preview"]["png"].as_str() else {
                return Err(EngineError::new(
                    ErrorCode::Usage,
                    "the app has no image open",
                ));
            };
            std::fs::write(&out, decode_base64(png)).map_err(|err| {
                EngineError::new(ErrorCode::Io, format!("{}: {err}", out.display()))
            })?;
            out!("wrote {}", out.display());
        }
        AppAction::Run {
            input,
            out,
            recursive,
            dry_run,
        } => {
            let reply = ask(
                &socket,
                &json!({"op": "batch", "input": input, "output": out, "recursive": recursive, "dry_run": dry_run}),
            )?;
            out!("{}", reply["report"].as_str().unwrap_or(""));
            if reply["result"]["failed"].as_u64().unwrap_or(0) > 0 {
                return Ok(ExitCode::from(1));
            }
        }
        AppAction::Undo => {
            ask(&socket, &json!({"op": "undo"}))?;
        }
        AppAction::Redo => {
            ask(&socket, &json!({"op": "redo"}))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn status_code(err: &EngineError) -> u8 {
    match err.code {
        ErrorCode::Alerts => 2,
        ErrorCode::Usage | ErrorCode::NoSave => 3,
        ErrorCode::Setup | ErrorCode::Io => 4,
        _ => 1,
    }
}

fn exit_code(err: &EngineError) -> ExitCode {
    ExitCode::from(status_code(err))
}

fn components_command(action: ComponentAction) -> bedabelizer_core::Result<ExitCode> {
    use bedabelizer_core::components::{self, Id, Install};
    match action {
        ComponentAction::List => {
            let status = components::status_json(&|_| None);
            out!("folder\t{}", status["folder"].as_str().unwrap_or(""));
            for entry in status["components"].as_array().into_iter().flatten() {
                let state = if entry["installed"] == true {
                    "installed".to_owned()
                } else if let Some(reason) = entry["unavailable"].as_str() {
                    format!("unavailable: {reason}")
                } else {
                    format!(
                        "{} MB to download",
                        entry["download_bytes"].as_u64().unwrap_or(0) / 1_000_000
                    )
                };
                out!(
                    "{}\t{}\t{}\t{}",
                    entry["id"].as_str().unwrap_or(""),
                    entry["name"].as_str().unwrap_or(""),
                    entry["license"].as_str().unwrap_or(""),
                    state
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        ComponentAction::Install { id, accept_license } => {
            let id = Id::parse(&id)?;
            let accepted = components::choices().accepted.contains(id.as_str());
            if !accepted && !accept_license {
                let status = components::status_json(&|_| None);
                let entry = status["components"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|entry| entry["id"] == id.as_str());
                if let Some(entry) = entry {
                    out!("{}\n", entry["license_text"].as_str().unwrap_or(""));
                }
                eprintln!("Run again with --accept-license to accept this license and download.");
                return Ok(ExitCode::from(2));
            }
            let progress = std::sync::Arc::new(Install::default());
            let watcher = {
                let progress = progress.clone();
                std::thread::spawn(move || {
                    use std::sync::atomic::Ordering;
                    while progress.running.load(Ordering::SeqCst) {
                        let done = progress.done.load(Ordering::SeqCst);
                        let total = progress.total.load(Ordering::SeqCst).max(1);
                        eprint!(
                            "\r{:>5.1}% of {} MB",
                            done as f64 * 100.0 / total as f64,
                            total / 1_000_000
                        );
                        std::thread::sleep(std::time::Duration::from_millis(500));
                    }
                    eprintln!();
                })
            };
            progress
                .running
                .store(true, std::sync::atomic::Ordering::SeqCst);
            let result = components::install(id, accept_license, &progress);
            progress
                .running
                .store(false, std::sync::atomic::Ordering::SeqCst);
            let _ = watcher.join();
            result?;
            out!("installed {}", id.as_str());
            Ok(ExitCode::SUCCESS)
        }
        ComponentAction::Remove { id } => {
            components::remove(Id::parse(&id)?)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_version_is_nonempty() {
        assert!(!version().is_empty());
    }

    #[test]
    fn exit_codes_follow_the_spec() {
        assert_eq!(status_code(&EngineError::new(ErrorCode::Alerts, "x")), 2);
        assert_eq!(status_code(&EngineError::new(ErrorCode::Usage, "x")), 3);
        assert_eq!(status_code(&EngineError::new(ErrorCode::NoSave, "x")), 3);
        assert_eq!(status_code(&EngineError::new(ErrorCode::Setup, "x")), 4);
    }

    #[test]
    fn pairs_parse_json_values_and_fall_back_to_text() {
        let pairs = vec![
            "percent=50".to_owned(),
            "filter=nearest".to_owned(),
            "rect=[1,2,3,4]".to_owned(),
        ];
        let map = parse_pairs(&pairs).unwrap();
        assert_eq!(map["percent"], 50);
        assert_eq!(map["filter"], "nearest");
        assert_eq!(map["rect"], serde_json::json!([1, 2, 3, 4]));
        assert!(parse_pairs(&["nokey".to_owned()]).is_err());
    }

    #[test]
    fn base64_decoding_matches_known_values() {
        assert_eq!(decode_base64("aGVsbG8="), b"hello");
        assert_eq!(decode_base64("aGk="), b"hi");
        assert_eq!(decode_base64("YWJj"), b"abc");
    }
}
