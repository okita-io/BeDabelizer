//! In-process FFI surface for the Flutter app.
//!
//! Milestone M9 replaces this placeholder with `flutter_rust_bridge`.
//! The bridge stays in-process: no server, no ports, no network.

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
