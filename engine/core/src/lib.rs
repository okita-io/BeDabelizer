//! BeDabelizer image engine.
//!
//! The stack model, registry, preview cache, and batch runner live here.
//! This crate has no UI dependency.

pub mod background_alpha;
pub mod batch;
pub mod cancel;
#[cfg(test)]
mod catalog_accept;
mod color;
pub mod components;
mod composite;
pub mod conformance;
pub mod control;
pub mod describe;
pub mod error;
mod exif;
mod features;
mod filters;
mod flow;
mod geometry;
pub mod gpu;
pub mod image;
pub mod io;
mod layers;
mod metadata;
mod ml;
mod opencv_ops;
pub mod ops;
pub mod output;
pub mod params;
pub mod pipeline;
pub mod preview;
pub mod registry;
mod restore;
mod selection;
mod set_color;
pub mod settings;
pub mod stack;
mod subject;
pub mod tiles;
pub mod value;
pub mod video;

#[cfg(test)]
mod backdrop_and_position_tests;
#[cfg(test)]
mod name_case_tests;
#[cfg(test)]
mod path_prefix_tests;
mod values;
#[cfg(test)]
mod verify;
mod warp;

pub use batch::{BatchControl, BatchRequest, Report, list_images, run_batch, run_batch_with};
pub use cancel::CancelToken;
pub use error::{EngineError, ErrorCode, Result};
pub use image::Image;
pub use ml::interrupt as interrupt_model;
pub use ml::status as model_status;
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
