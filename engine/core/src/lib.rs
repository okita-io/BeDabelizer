//! BeDabelizer image engine.
//!
//! The stack model, registry, preview cache, and batch runner live here.
//! This crate has no UI dependency.

pub mod batch;
pub mod cancel;
pub mod conformance;
pub mod control;
pub mod describe;
pub mod error;
pub mod image;
pub mod io;
pub mod ops;
pub mod output;
pub mod params;
pub mod pipeline;
pub mod preview;
pub mod registry;
pub mod settings;
pub mod stack;
pub mod value;

pub use batch::{BatchControl, BatchRequest, Report, run_batch, run_batch_with};
pub use cancel::CancelToken;
pub use error::{EngineError, ErrorCode, Result};
pub use image::Image;
pub use ops::builtin_registry;
pub use settings::Settings;
pub use stack::Stack;

/// Crate version. The command-line tool and the bridge report this string.
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_package() {
        assert_eq!(crate::version(), env!("CARGO_PKG_VERSION"));
    }
}
