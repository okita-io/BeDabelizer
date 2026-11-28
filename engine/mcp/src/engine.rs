//! The thing the MCP tools talk to: the open app, or a headless session in this process.

use std::path::PathBuf;

use serde_json::Value;

/// One JSON request in, one JSON reply out. The same request language the app window and
/// the command line use, so a tool behaves the same whichever side it reaches.
pub trait Engine: Send + Sync {
    fn raw(&self, request: &str) -> Result<String, String>;

    /// `"app"` when the calls go to the open window, `"local"` for a headless session.
    fn mode(&self) -> &'static str;

    /// Send a request and return the reply. An `ok: false` reply becomes `Err("CODE: message")`.
    fn call(&self, request: &Value) -> Result<Value, String> {
        let reply = self.raw(&request.to_string())?;
        let value: Value = serde_json::from_str(&reply)
            .map_err(|err| format!("the engine sent bad JSON: {err}"))?;
        if value["ok"] == true {
            return Ok(value);
        }
        Err(format!(
            "{}: {}",
            value["code"].as_str().unwrap_or("E_ERROR"),
            value["message"]
                .as_str()
                .unwrap_or("the engine refused the request")
        ))
    }
}

/// A headless session that lives in this process.
pub struct Local;

impl Engine for Local {
    fn raw(&self, request: &str) -> Result<String, String> {
        Ok(bedabelizer_bridge::call_guarded(request))
    }

    fn mode(&self) -> &'static str {
        "local"
    }
}

/// The app that is open on this computer, reached through its control socket. Each call
/// opens its own connection, so a cancel can get through while a long call is running.
pub struct Remote {
    pub socket: PathBuf,
}

impl Engine for Remote {
    fn raw(&self, request: &str) -> Result<String, String> {
        bedabelizer_core::control::request(&self.socket, request, None).map_err(|err| err.message)
    }

    fn mode(&self) -> &'static str {
        "app"
    }
}
