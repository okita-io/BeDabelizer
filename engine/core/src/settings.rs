//! Engine settings. Unknown JSON keys are ignored so newer files still load.

use serde::{Deserialize, Serialize};

/// What to do when a geometry parameter falls outside an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OobPolicy {
    #[default]
    Clamp,
    Fail,
}

/// Defaults match the specification: orient on load, 1600 px proxy, 512 MB cache,
/// clamp out-of-bounds geometry, and a 500 megapixel decode cap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_true")]
    pub auto_orient: bool,
    #[serde(default = "default_proxy")]
    pub proxy_long_edge: u32,
    #[serde(default = "default_cache")]
    pub cache_bytes: u64,
    /// `None` means one worker per available parallelism unit.
    #[serde(default)]
    pub jobs: Option<usize>,
    #[serde(default)]
    pub oob_policy: OobPolicy,
    #[serde(default)]
    pub magick_path: Option<String>,
    #[serde(default)]
    pub ffmpeg_path: Option<String>,
    #[serde(default = "default_max_pixels")]
    pub max_pixels: u64,
}

fn default_true() -> bool {
    true
}

fn default_proxy() -> u32 {
    1600
}

fn default_cache() -> u64 {
    512 * 1024 * 1024
}

fn default_max_pixels() -> u64 {
    500_000_000
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_orient: true,
            proxy_long_edge: default_proxy(),
            cache_bytes: default_cache(),
            jobs: None,
            oob_policy: OobPolicy::Clamp,
            magick_path: None,
            ffmpeg_path: None,
            max_pixels: default_max_pixels(),
        }
    }
}

impl Settings {
    #[must_use]
    pub fn job_count(&self) -> usize {
        self.jobs.unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(std::num::NonZero::get)
                .unwrap_or(1)
        })
    }

    /// Parse settings JSON. Unknown keys are kept out of the struct and ignored.
    pub fn from_json(text: &str) -> crate::error::Result<Self> {
        serde_json::from_str(text).map_err(|err| {
            crate::error::EngineError::new(
                crate::error::ErrorCode::Usage,
                format!("settings JSON is invalid: {err}"),
            )
        })
    }

    pub fn to_json(&self) -> crate::error::Result<String> {
        serde_json::to_string_pretty(self).map_err(|err| {
            crate::error::EngineError::new(crate::error::ErrorCode::Io, err.to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_spec() {
        let settings = Settings::default();
        assert!(settings.auto_orient);
        assert_eq!(settings.proxy_long_edge, 1600);
        assert_eq!(settings.cache_bytes, 512 * 1024 * 1024);
        assert_eq!(settings.oob_policy, OobPolicy::Clamp);
        assert_eq!(settings.max_pixels, 500_000_000);
        assert!(settings.job_count() >= 1);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let settings = Settings::from_json(r#"{"jobs": 3, "from_the_future": true}"#).unwrap();
        assert_eq!(settings.jobs, Some(3));
        assert!(settings.auto_orient);
    }
}
