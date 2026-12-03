//! A local control channel, so another program can command a running BeDabelizer.
//!
//! The app opens a Unix domain socket in a private folder. A client (the command line,
//! or the MCP server) connects, sends one JSON request per line and reads one JSON reply
//! per line. The socket is a file with mode 0600 inside a folder with mode 0700, so only
//! the same user can connect. It carries no network traffic.
//!
//! Windows is not supported yet: `ControlServer::start` returns an error there and no
//! client can find a socket. A named-pipe transport can slot in behind the same API.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::error::{EngineError, ErrorCode, Result};

/// What a server does with each request line. It returns the reply line.
pub type Handler = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// Longest request line a server will read. Only the Unix socket server reads requests.
#[cfg(unix)]
const MAX_REQUEST_BYTES: u64 = 8 * 1024 * 1024;

/// Folder that holds control sockets. `BEDABELIZER_CONTROL_DIR` overrides the default.
#[must_use]
pub fn control_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("BEDABELIZER_CONTROL_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(runtime).join("bedabelizer");
    }
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "user".to_owned());
    std::env::temp_dir().join(format!("bedabelizer-{user}"))
}

fn control_error(message: impl Into<String>) -> EngineError {
    EngineError::new(ErrorCode::Setup, message)
}

#[cfg(unix)]
mod imp {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::thread::JoinHandle;

    use super::{
        Arc, Duration, EngineError, ErrorCode, Handler, MAX_REQUEST_BYTES, Path, PathBuf, Result,
        control_error,
    };

    /// Longest socket path that fits `sun_path` on macOS, with a little room to spare.
    const MAX_SOCKET_PATH: usize = 100;

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A running control socket. Dropping it stops the server and removes the socket file.
    pub struct ControlServer {
        path: PathBuf,
        stop: Arc<AtomicBool>,
        accept: Option<JoinHandle<()>>,
    }

    impl ControlServer {
        /// Listen in `dir` and answer each request line with `handler`.
        pub fn start(dir: &Path, handler: Handler) -> Result<Self> {
            ensure_private_dir(dir)?;
            let name = format!(
                "a{}-{}.sock",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            );
            let path = dir.join(name);
            if path.as_os_str().len() > MAX_SOCKET_PATH {
                return Err(control_error(format!(
                    "the control socket path is too long ({}). Set BEDABELIZER_CONTROL_DIR to a shorter folder",
                    path.display()
                )));
            }
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path)
                .map_err(|err| control_error(format!("{}: {err}", path.display())))?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(|err| control_error(format!("{}: {err}", path.display())))?;
            let stop = Arc::new(AtomicBool::new(false));
            let accept = {
                let stop = Arc::clone(&stop);
                std::thread::spawn(move || {
                    for stream in listener.incoming() {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let Ok(stream) = stream else { continue };
                        let handler = Arc::clone(&handler);
                        std::thread::spawn(move || serve_connection(stream, &handler));
                    }
                })
            };
            Ok(Self {
                path,
                stop,
                accept: Some(accept),
            })
        }

        #[must_use]
        pub fn path(&self) -> &Path {
            &self.path
        }

        /// Stop accepting connections and remove the socket file.
        pub fn stop(mut self) {
            self.shutdown();
        }

        fn shutdown(&mut self) {
            if self.stop.swap(true, Ordering::SeqCst) {
                return;
            }
            // `accept` blocks, so one last connection wakes it to see the stop flag.
            let _ = UnixStream::connect(&self.path);
            if let Some(handle) = self.accept.take() {
                let _ = handle.join();
            }
            let _ = std::fs::remove_file(&self.path);
        }
    }

    impl Drop for ControlServer {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    fn ensure_private_dir(dir: &Path) -> Result<()> {
        if !dir.exists() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder
                .create(dir)
                .map_err(|err| control_error(format!("{}: {err}", dir.display())))?;
        }
        let mode = std::fs::metadata(dir)
            .map_err(|err| control_error(format!("{}: {err}", dir.display())))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(
                |err| {
                    control_error(format!(
                        "{} is readable by other users and could not be locked down: {err}",
                        dir.display()
                    ))
                },
            )?;
        }
        Ok(())
    }

    fn serve_connection(stream: UnixStream, handler: &Handler) {
        let Ok(mut writer) = stream.try_clone() else {
            return;
        };
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = String::new();
            let read = (&mut reader).take(MAX_REQUEST_BYTES).read_line(&mut line);
            match read {
                Ok(0) | Err(_) => return,
                Ok(_) if !line.ends_with('\n') => {
                    // A request that fills the whole limit without a newline is refused.
                    let _ = writeln!(
                        writer,
                        r#"{{"ok":false,"code":"E_USAGE","message":"request line is too long"}}"#
                    );
                    return;
                }
                Ok(_) => {}
            }
            let request = line.trim();
            if request.is_empty() {
                continue;
            }
            let response = handler(request);
            if writeln!(writer, "{response}")
                .and_then(|()| writer.flush())
                .is_err()
            {
                return;
            }
        }
    }

    /// Live sockets in `dir`, newest first. Sockets nobody listens on are removed.
    #[must_use]
    pub fn discover(dir: &Path) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut live = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("sock") {
                continue;
            }
            match UnixStream::connect(&path) {
                Ok(_) => {
                    let modified = entry.metadata().and_then(|meta| meta.modified()).ok();
                    live.push((modified, path));
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound
                    ) =>
                {
                    let _ = std::fs::remove_file(&path);
                }
                Err(_) => {}
            }
        }
        live.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        live.into_iter().map(|(_, path)| path).collect()
    }

    /// Send one request line to the app at `socket` and return its reply line.
    pub fn request(socket: &Path, request: &str, timeout: Option<Duration>) -> Result<String> {
        let mut stream = UnixStream::connect(socket).map_err(|err| {
            control_error(format!(
                "could not reach the app at {}: {err}",
                socket.display()
            ))
        })?;
        stream
            .set_read_timeout(timeout)
            .map_err(|err| control_error(err.to_string()))?;
        let one_line = request.replace('\n', " ");
        // A server that refuses an oversized line replies and hangs up before the client has
        // finished writing. The write then fails, but the refusal is still waiting to be read.
        let write = writeln!(stream, "{one_line}");
        let mut reply = String::new();
        let read = BufReader::new(stream).read_line(&mut reply);
        if reply.is_empty() {
            if let Err(err) = write {
                return Err(control_error(err.to_string()));
            }
            if let Err(err) = read {
                return Err(EngineError::new(
                    ErrorCode::Io,
                    format!("no reply from the app at {}: {err}", socket.display()),
                ));
            }
            return Err(control_error(
                "the app closed the connection without replying",
            ));
        }
        Ok(reply.trim_end().to_owned())
    }
}

#[cfg(not(unix))]
mod imp {
    use super::{Duration, Handler, Path, PathBuf, Result, control_error};

    /// Placeholder: agent control needs a transport this platform does not have yet.
    pub struct ControlServer;

    impl ControlServer {
        pub fn start(_dir: &Path, _handler: Handler) -> Result<Self> {
            Err(control_error(
                "agent control is not available on this platform yet",
            ))
        }

        #[must_use]
        pub fn path(&self) -> &Path {
            Path::new("")
        }

        pub fn stop(self) {}
    }

    #[must_use]
    pub fn discover(_dir: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    pub fn request(_socket: &Path, _request: &str, _timeout: Option<Duration>) -> Result<String> {
        Err(control_error(
            "agent control is not available on this platform yet",
        ))
    }
}

pub use imp::{ControlServer, discover, request};

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn short_dir(name: &str) -> PathBuf {
        // Unix socket paths are short, so keep the test folder short too.
        let dir = std::env::temp_dir().join(format!("bdc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn echo() -> Handler {
        Arc::new(|line: &str| format!("echo:{line}"))
    }

    #[test]
    fn a_client_gets_one_reply_per_request_line() {
        let dir = short_dir("echo");
        let server = ControlServer::start(&dir, echo()).unwrap();
        assert_eq!(
            request(server.path(), r#"{"op":"a"}"#, None).unwrap(),
            r#"echo:{"op":"a"}"#
        );
        assert_eq!(
            request(server.path(), "second", None).unwrap(),
            "echo:second"
        );
        server.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_socket_and_its_folder_are_private_to_the_user() {
        let dir = short_dir("perm");
        let server = ControlServer::start(&dir, echo()).unwrap();
        let socket_mode = std::fs::metadata(server.path())
            .unwrap()
            .permissions()
            .mode();
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(socket_mode & 0o077, 0, "socket mode {socket_mode:o}");
        assert_eq!(dir_mode & 0o077, 0, "folder mode {dir_mode:o}");
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_shared_folder_is_locked_down_before_use() {
        let dir = short_dir("lock");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let server = ControlServer::start(&dir, echo()).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "folder mode {mode:o}");
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stopping_removes_the_socket_and_discovery_skips_dead_ones() {
        let dir = short_dir("stale");
        let server = ControlServer::start(&dir, echo()).unwrap();
        let path = server.path().to_path_buf();
        assert_eq!(discover(&dir), vec![path.clone()]);
        server.stop();
        assert!(!path.exists());

        // A socket file left by a crashed app has nobody listening and is cleaned up.
        let stale = dir.join("a1-0.sock");
        drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());
        assert!(stale.exists());
        assert!(discover(&dir).is_empty());
        assert!(!stale.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requests_with_no_server_fail_with_a_clear_error() {
        let dir = short_dir("none");
        let err =
            request(&dir.join("missing.sock"), "x", Some(Duration::from_secs(1))).unwrap_err();
        assert!(err.message.contains("could not reach"), "{}", err.message);
    }

    #[test]
    fn an_oversized_request_is_refused_not_buffered_forever() {
        let dir = short_dir("big");
        let server = ControlServer::start(&dir, echo()).unwrap();
        let big = "x".repeat(usize::try_from(MAX_REQUEST_BYTES).unwrap() + 10);
        let reply = request(server.path(), &big, Some(Duration::from_secs(10))).unwrap();
        assert!(reply.contains("too long"), "{reply}");
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
