//! `bedabelizer` command-line runner.

use std::path::PathBuf;
use std::process::ExitCode;

use bedabelizer_core::{
    BatchRequest, EngineError, ErrorCode, Settings, Stack, builtin_registry, run_batch, version,
};
use clap::{Parser, Subcommand, ValueEnum};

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
            })?;
            let body = match format_report {
                ReportFormat::Text => result.to_text(),
                ReportFormat::Json => result.to_json()?,
            };
            println!("{body}");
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
                &bedabelizer_core::registry::Backends::native_only(),
            );
            if alerts.is_empty() {
                println!("no alerts");
                Ok(ExitCode::SUCCESS)
            } else {
                for alert in &alerts {
                    println!("{}: {} {}", alert.line_id, alert.code, alert.message);
                }
                Ok(ExitCode::from(2))
            }
        }
        Command::Ops => {
            println!("bedabelizer {}", version());
            for spec in builtin_registry().list(bedabelizer_core::registry::Backends::native_only())
            {
                println!("{}\t{}", spec.id, spec.name);
            }
            Ok(ExitCode::SUCCESS)
        }
    }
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
}
