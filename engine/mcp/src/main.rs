//! `bedabelizer-mcp`: MCP server over stdio.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bedabelizer_core::control::{control_dir, discover};
use bedabelizer_mcp::{Engine, Local, Remote, Roots, Server, Sink};
use clap::Parser;

#[derive(Parser)]
#[command(
    name = "bedabelizer-mcp",
    version,
    about = "MCP server that lets an AI agent use BeDabelizer"
)]
struct Args {
    /// A folder the agent may read from and write to. Repeat for more. Default: the current folder.
    #[arg(long = "root")]
    roots: Vec<PathBuf>,
    /// Let the agent use any path the current user can reach.
    #[arg(long)]
    unrestricted: bool,
    /// Work on a headless session even if the app is open.
    #[arg(long, conflicts_with_all = ["app", "socket"])]
    local: bool,
    /// Require the open app. Fail if none is accepting commands.
    #[arg(long)]
    app: bool,
    /// Talk to this control socket.
    #[arg(long)]
    socket: Option<PathBuf>,
}

fn pick_engine(args: &Args) -> Result<Arc<dyn Engine>, String> {
    if args.local {
        return Ok(Arc::new(Local));
    }
    if let Some(socket) = &args.socket {
        return Ok(Arc::new(Remote {
            socket: socket.clone(),
        }));
    }
    match discover(&control_dir()).into_iter().next() {
        Some(socket) => Ok(Arc::new(Remote { socket })),
        None if args.app => Err(
            "no BeDabelizer app is accepting commands. Open the app and switch on \"Allow agents to control this app\"."
                .to_owned(),
        ),
        None => Ok(Arc::new(Local)),
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    let roots = match Roots::new(&args.roots, args.unrestricted) {
        Ok(roots) => roots,
        Err(err) => {
            eprintln!("bedabelizer-mcp: {err}");
            return ExitCode::from(4);
        }
    };
    let engine = match pick_engine(&args) {
        Ok(engine) => engine,
        Err(err) => {
            eprintln!("bedabelizer-mcp: {err}");
            return ExitCode::from(4);
        }
    };
    // Standard output carries protocol messages only. Anything for a person goes to stderr.
    eprintln!(
        "bedabelizer-mcp: {} mode, folders: {}",
        engine.mode(),
        roots.describe().join(", ")
    );
    let server = Server::new(engine, roots);
    let stdout = Arc::new(Mutex::new(std::io::stdout()));
    let sink: Sink = Arc::new(move |message| {
        let mut out = stdout
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = writeln!(out, "{message}");
        let _ = out.flush();
    });
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str(&line) {
            Ok(message) => server.handle(message, &sink),
            Err(err) => sink(serde_json::json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("parse error: {err}") },
            })),
        }
    }
    server.wait_idle(Duration::from_secs(30));
    ExitCode::SUCCESS
}
