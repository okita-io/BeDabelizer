//! In-process FFI surface for the Flutter app.
//!
//! The desktop UI calls `bd_call` with one JSON request and gets one JSON
//! response. There is no server and no port.

mod ffi;
mod session;

pub use session::{Session, call, call_guarded, call_session};

/// Engine version exposed to the UI.
#[must_use]
pub fn engine_version() -> &'static str {
    bedabelizer_core::version()
}

#[cfg(test)]
mod tests {
    #[test]
    fn bridge_version_matches_engine() {
        assert_eq!(super::engine_version(), bedabelizer_core::version());
    }
}
