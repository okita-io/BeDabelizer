//! Optional components the user downloads from the Settings panel: the ONNX Runtime
//! library and the BiRefNet background-removal models.
//!
//! Nothing here ships with the app. Each component is downloaded only after the user
//! accepts its license, from a pinned URL, and checked against a pinned SHA-256 before it
//! is moved into place. Downloads use the system `curl`, so the engine carries no HTTP or
//! TLS code. ONNX Runtime comes from Microsoft's NuGet package, which holds every
//! platform; only this platform's library is fetched, with HTTP ranges into the package.
//!
//! The folder is `BEDABELIZER_COMPONENTS` when set, otherwise the platform's per-user
//! application data folder.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::cancel::CancelToken;
use crate::error::{EngineError, ErrorCode, Result};

/// The ONNX Runtime release the app installs first (C API 22 or later). A newer release
/// in `ORT_RELEASES` is offered by "Check for models" in Settings.
pub const ORT_VERSION: &str = "1.31.1";
/// Releases the engine has a checksum table for and has been run with. Update offers only
/// these. 1.32.0 was run against BiRefNet Lite, BEN3, Real-CUGAN and Real-ESRGAN (see the
/// tests in `tests/restoration_models.rs`).
pub const ORT_RELEASES: [&str; 2] = ["1.31.1", "1.32.0"];

fn ort_package(version: &str) -> String {
    format!(
        "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/{version}/microsoft.ml.onnxruntime.{version}.nupkg"
    )
}

const ORT_LICENSE: &str = include_str!("../licenses/onnxruntime.txt");
const BIREFNET_LICENSE: &str = include_str!("../licenses/birefnet.txt");
const BEN3_LICENSE: &str = include_str!("../licenses/ben3.txt");
const REALCUGAN_LICENSE: &str = include_str!("../licenses/realcugan.txt");
const REALESRGAN_LICENSE: &str = include_str!("../licenses/realesrgan.txt");
const SWINIR_LICENSE: &str = include_str!("../licenses/swinir.txt");
const SWIN2SR_LICENSE: &str = include_str!("../licenses/swin2sr.txt");
const FFMPEG_LICENSE: &str = include_str!("../licenses/ffmpeg-lgpl-2.1.txt");
/// The pinned models, and the default the app starts from. The same file on the main
/// branch is what "Check for models" reads.
const MANIFEST: &str = include_str!("../models.json");
const MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/okita-io/BeDabelizer/main/engine/core/models.json";

/// LGPL static ffmpeg 7.1.1 for Apple silicon, published with its checksum.
const FFMPEG_MACOS_ARM_URL: &str = "https://github.com/myndrai/myndr-ffmpeg-lgpl/releases/download/n7.1.1-4/ffmpeg-7.1.1-macos-arm64.zip";
const FFMPEG_MACOS_ARM_SHA: &str =
    "31a56b291f0a91dc43d0d79d2a3d326b4c3bc1915a424b361ca6af6b791cc5fc";
const FFMPEG_MACOS_ARM_DOWNLOAD: u64 = 11_459_685;
const FFMPEG_MACOS_ARM_DISK: u64 = 24_362_336;

/// One file taken out of the NuGet package.
struct PackageFile {
    entry: &'static str,
    file: &'static str,
    sha256: &'static str,
    /// Compressed size in the package, for progress.
    packed: u64,
    size: u64,
}

fn ort_license_files(version: &str) -> [PackageFile; 2] {
    let notices = if version == "1.32.0" {
        (
            "bf8073fd6a112ac2a656bb60799652127e881689e51d37ad20df446cd5188b2d",
            32_228,
            341_120,
        )
    } else {
        (
            "c53a76501ef60db6f865f20599f220761201ac4057683acefdab37d861b86622",
            33_312,
            344_457,
        )
    };
    [
        PackageFile {
            entry: "LICENSE",
            file: "LICENSE",
            sha256: "c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674",
            packed: 637,
            size: 1094,
        },
        PackageFile {
            entry: "ThirdPartyNotices.txt",
            file: "ThirdPartyNotices.txt",
            sha256: notices.0,
            packed: notices.1,
            size: notices.2,
        },
    ]
}

/// This platform's ONNX Runtime library in the `version` package, or why there is none.
fn ort_library(version: &str) -> std::result::Result<PackageFile, &'static str> {
    let lib = |entry, file, sha256, packed, size| PackageFile {
        entry,
        file,
        sha256,
        packed,
        size,
    };
    let v132 = version == "1.32.0";
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok(if v132 {
            lib(
                "runtimes/osx-arm64/native/libonnxruntime.dylib",
                "libonnxruntime.dylib",
                "21ff304871400e846a30c8a1165d15173add56598afb45f98227e2dfc716a497",
                13_463_688,
                47_622_768,
            )
        } else {
            lib(
                "runtimes/osx-arm64/native/libonnxruntime.dylib",
                "libonnxruntime.dylib",
                "2685dc296147c47b0dbd8e0615547b12fc0c445d158d1f374cbd0705d9626fdc",
                12_566_259,
                44_830_288,
            )
        }),
        ("linux", "x86_64") => Ok(if v132 {
            lib(
                "runtimes/linux-x64/native/libonnxruntime.so",
                "libonnxruntime.so",
                "4213d6d8c42ac4754865849cb139d31fc39127db6a326babf90bbc81a6eb52fc",
                13_161_265,
                34_824_680,
            )
        } else {
            lib(
                "runtimes/linux-x64/native/libonnxruntime.so",
                "libonnxruntime.so",
                "a96f132e5eb5ca04e23a7d2fc1078fb95aa591e8d71d0f237702ece3a1e0f4ea",
                11_156_791,
                29_345_384,
            )
        }),
        ("linux", "aarch64") => Ok(if v132 {
            lib(
                "runtimes/linux-arm64/native/libonnxruntime.so",
                "libonnxruntime.so",
                "fd1db07c49cb1ad11370ef4393a405eef959fa9622fb5b2880f85d025757e719",
                10_908_162,
                27_165_936,
            )
        } else {
            lib(
                "runtimes/linux-arm64/native/libonnxruntime.so",
                "libonnxruntime.so",
                "7e17c55d675be73f67a218dbecb55522395f61dafb3da03ebc7ade56a4c2f813",
                10_083_741,
                25_266_408,
            )
        }),
        ("windows", "x86_64") => Ok(if v132 {
            lib(
                "runtimes/win-x64/native/onnxruntime.dll",
                "onnxruntime.dll",
                "348c3d29d6995eee37e3451825eaddb7ea7400be3afda6ca2286b12bc775f042",
                7_192_376,
                20_602_168,
            )
        } else {
            lib(
                "runtimes/win-x64/native/onnxruntime.dll",
                "onnxruntime.dll",
                "cb2fa518b18356617f6f9f460c012501da2819ec7e5c1d80bd8f5de20492db0c",
                6_331_924,
                17_253_728,
            )
        }),
        ("windows", "aarch64") => Ok(if v132 {
            lib(
                "runtimes/win-arm64/native/onnxruntime.dll",
                "onnxruntime.dll",
                "d9db6113549a3bd1eae55dbcb96bd95ee1f35c2823f39a42972664abab6517d2",
                6_884_614,
                19_053_920,
            )
        } else {
            lib(
                "runtimes/win-arm64/native/onnxruntime.dll",
                "onnxruntime.dll",
                "3ec71b45c71ed057096f4914fddb379a38b9ec813794052b96fec7de81e2ea20",
                6_307_971,
                17_507_640,
            )
        }),
        ("macos", _) => Err("ONNX Runtime has no Intel Mac library in this release."),
        _ => Err("ONNX Runtime has no library for this platform in this release."),
    }
}

/// A component the Settings panel lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Id {
    OnnxRuntime,
    BiRefNetLite,
    BiRefNet,
    Ben3,
    RealCugan2x,
    RealCugan4x,
    RealEsrganX4,
    SwinIrRealX4,
    Swin2SrRealX4,
    Ffmpeg,
}

/// Real-CUGAN is switched off for now: its exported ONNX files are not hosted. While this is
/// `false` it is left out of the Settings list and the restoration operation's model choice.
/// Its code, `tools/export_realcugan.py` and its tests stay; set `true` to show it again.
pub const SHOW_REALCUGAN: bool = false;

/// The group of the restoration models in the Settings panel.
pub const RESTORATION_GROUP: &str = "Image restoration";

impl Id {
    pub const ALL: [Self; 10] = [
        Self::OnnxRuntime,
        Self::BiRefNetLite,
        Self::BiRefNet,
        Self::Ben3,
        Self::RealCugan2x,
        Self::RealCugan4x,
        Self::RealEsrganX4,
        Self::SwinIrRealX4,
        Self::Swin2SrRealX4,
        Self::Ffmpeg,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnnxRuntime => "onnxruntime",
            Self::BiRefNetLite => "birefnet_lite",
            Self::BiRefNet => "birefnet",
            Self::Ben3 => "ben3",
            Self::RealCugan2x => "realcugan_2x",
            Self::RealCugan4x => "realcugan_4x",
            Self::RealEsrganX4 => "realesrgan_x4",
            Self::SwinIrRealX4 => "swinir_real_x4",
            Self::Swin2SrRealX4 => "swin2sr_real_x4",
            Self::Ffmpeg => "ffmpeg",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|id| id.as_str() == text)
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCode::Usage,
                    format!("\"{text}\" is not a downloadable component"),
                )
            })
    }

    /// Whether Settings lists this component (Real-CUGAN only when `SHOW_REALCUGAN`).
    #[must_use]
    pub fn listed(self) -> bool {
        SHOW_REALCUGAN || !matches!(self, Self::RealCugan2x | Self::RealCugan4x)
    }

    /// Whether this is a restoration model (not the runtime, a mask model or ffmpeg).
    #[must_use]
    pub fn is_restoration(self) -> bool {
        matches!(
            self,
            Self::RealCugan2x
                | Self::RealCugan4x
                | Self::RealEsrganX4
                | Self::SwinIrRealX4
                | Self::Swin2SrRealX4
        )
    }

    /// Folder name without the version.
    fn prefix(self) -> &'static str {
        match self {
            Self::OnnxRuntime => "onnxruntime",
            Self::BiRefNetLite => "birefnet-lite",
            Self::BiRefNet => "birefnet",
            Self::Ben3 => "ben3",
            Self::RealCugan2x => "realcugan-2x-conservative",
            Self::RealCugan4x => "realcugan-4x-conservative",
            Self::RealEsrganX4 => "realesrgan-x4plus",
            Self::SwinIrRealX4 => "swinir-real-x4",
            Self::Swin2SrRealX4 => "swin2sr-real-x4",
            Self::Ffmpeg => "ffmpeg",
        }
    }

    /// The version this build starts from: the pinned revision of a model, the runtime
    /// release, or the ffmpeg release.
    fn default_version(self) -> String {
        match self {
            Self::OnnxRuntime => ORT_VERSION.to_owned(),
            Self::Ffmpeg => "7.1.1".to_owned(),
            _ => self.model().map(|pin| pin.version).unwrap_or_default(),
        }
    }

    /// The installed version: the one chosen by an update, else the default.
    #[must_use]
    pub fn version(self) -> String {
        choices()
            .versions
            .get(self.as_str())
            .cloned()
            .unwrap_or_else(|| self.default_version())
    }

    fn folder_for(self, version: &str) -> String {
        format!("{}-{version}", self.prefix())
    }

    fn folder(self) -> String {
        self.folder_for(&self.version())
    }

    /// The file the engine loads, relative to the component's folder.
    fn main_file(self) -> Option<&'static str> {
        match self {
            Self::OnnxRuntime => ort_library(ORT_VERSION).ok().map(|file| file.file),
            Self::Ffmpeg => Some(if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            }),
            _ => Some("model.onnx"),
        }
    }

    /// The model file this build pins, from the embedded manifest.
    fn model(self) -> Option<ModelPin> {
        if matches!(self, Self::OnnxRuntime | Self::Ffmpeg) {
            return None;
        }
        manifest(MANIFEST)
            .ok()?
            .models
            .into_iter()
            .find(|(id, _)| id == self.as_str())
            .map(|(_, pin)| pin)
    }

    fn download_bytes(self) -> u64 {
        match self {
            Self::OnnxRuntime => ort_sizes(&self.version(), true),
            Self::Ffmpeg => ffmpeg_build().map_or(0, |build| build.download),
            _ => self.model().map_or(0, |model| model.size),
        }
    }

    fn disk_bytes(self) -> u64 {
        match self {
            Self::OnnxRuntime => ort_sizes(&self.version(), false),
            Self::Ffmpeg => ffmpeg_build().map_or(0, |build| build.disk),
            _ => self.model().map_or(0, |model| model.size),
        }
    }

    fn unavailable(self) -> Option<&'static str> {
        match self {
            Self::OnnxRuntime => ort_library(ORT_VERSION).err(),
            Self::Ffmpeg => ffmpeg_build().err(),
            // A pin with no URL: the file is exported and checksummed but not hosted yet.
            _ if self.model().is_some_and(|pin| pin.url.is_empty()) => Some(
                "This model's licensed ONNX export is not published yet, so it cannot be downloaded from here. Put the file exported with tools/export_realcugan.py in the component folder by hand to use it.",
            ),
            _ => None,
        }
    }

    fn describe(self) -> Value {
        match self {
            Self::OnnxRuntime => json!({
                "name": format!("ONNX Runtime {}", self.version()),
                "group": "Background removal",
                "description": "Microsoft's engine for running AI models on this computer. Needed by the background-removal and image-restoration operations.",
                "license": "MIT",
                "license_text": ORT_LICENSE,
                "license_url": "https://github.com/microsoft/onnxruntime/blob/main/LICENSE",
                "source": ort_package(&self.version()),
            }),
            Self::BiRefNetLite => json!({
                "name": "BiRefNet Lite",
                "group": "Background removal",
                "description": "A smaller background-removal model. Faster and lighter on memory, with slightly rougher edges.",
                "license": "MIT",
                "license_text": BIREFNET_LICENSE,
                "license_url": "https://github.com/ZhengPeng7/BiRefNet/blob/main/LICENSE",
                "source": self.model().map(|model| model.url),
            }),
            Self::BiRefNet => json!({
                "name": "BiRefNet",
                "group": "Background removal",
                "description": "The full background-removal model, as in the Hugging Face demo. The best edges. Suits a computer with 16 GB of memory or more.",
                "license": "MIT",
                "license_text": BIREFNET_LICENSE,
                "license_url": "https://github.com/ZhengPeng7/BiRefNet/blob/main/LICENSE",
                "source": self.model().map(|model| model.url),
            }),
            Self::Ben3 => json!({
                "name": "BEN3",
                "group": "Background removal",
                "description": "Prama's BEN3 mask generator (the open part of BEN3; the commercial refinement network is not included). Pick it with the Model setting; Auto never uses it. It contains Meta's DINOv3 encoder, so Meta's DINOv3 licence applies as well: no military, weapons, nuclear or espionage use, no reverse engineering, and a licence that ends if you sue Meta over it.",
                "license": "MIT + DINOv3",
                "license_text": BEN3_LICENSE,
                "license_url": "https://github.com/facebookresearch/dinov3/blob/main/LICENSE.md",
                "source": self.model().map(|model| model.url),
            }),
            Self::RealCugan2x => json!({
                "name": "Real-CUGAN 2x",
                "group": RESTORATION_GROUP,
                "description": "Anime upscaler that also removes noise and compression artefacts, doubling the size. Anime and line art only. Small (5 MB) and fast. The file is exported from bilibili's own MIT-licensed code and weights (conservative variant) with tools/export_realcugan.py.",
                "license": "MIT",
                "license_text": REALCUGAN_LICENSE,
                "license_url": "https://github.com/bilibili/ailab/blob/main/Real-CUGAN/LICENSE",
                "source": self.model().map(|model| model.url),
            }),
            Self::RealCugan4x => json!({
                "name": "Real-CUGAN 4x",
                "group": RESTORATION_GROUP,
                "description": "The same anime upscaler at four times the size. Anime and line art only. Small (6 MB); uses more memory per picture than 2x.",
                "license": "MIT",
                "license_text": REALCUGAN_LICENSE,
                "license_url": "https://github.com/bilibili/ailab/blob/main/Real-CUGAN/LICENSE",
                "source": self.model().map(|model| model.url),
            }),
            Self::RealEsrganX4 => json!({
                "name": "Real-ESRGAN x4plus",
                "group": RESTORATION_GROUP,
                "description": "General restoration and 4x upscaling for photographs and other real-world pictures. 67 MB, and slow on large pictures (seconds per 256-pixel tile on the CPU). Auto picks it first when it is installed.",
                "license": "BSD-3-Clause",
                "license_text": REALESRGAN_LICENSE,
                "license_url": "https://github.com/xinntao/Real-ESRGAN/blob/master/LICENSE",
                "source": self.model().map(|model| model.url),
            }),
            Self::SwinIrRealX4 => json!({
                "name": "SwinIR real-world x4",
                "group": RESTORATION_GROUP,
                "description": "Transformer restoration and 4x upscaling for photographs (SwinIR-M, trained on BSRGAN-style real-world damage). 61 MB. Slow on the CPU: a couple of minutes for a 1-megapixel picture. Pick it with the Model setting; Auto never uses it. The file is a third party's ONNX export of the authors' weights.",
                "license": "Apache-2.0",
                "license_text": SWINIR_LICENSE,
                "license_url": "https://github.com/JingyunLiang/SwinIR/blob/main/LICENSE",
                "source": self.model().map(|model| model.url),
            }),
            Self::Swin2SrRealX4 => json!({
                "name": "Swin2SR real-world x4",
                "group": RESTORATION_GROUP,
                "description": "Transformer restoration and 4x upscaling for photographs (Swin2SR, trained on BSRGAN-style real-world damage, PSNR-oriented, so smooth rather than sharpened). 53 MB. Slow on the CPU. Pick it with the Model setting; Auto never uses it. The file is a Transformers.js conversion of the authors' weights.",
                "license": "Apache-2.0",
                "license_text": SWIN2SR_LICENSE,
                "license_url": "https://github.com/mv-lab/swin2sr/blob/main/LICENSE",
                "source": self.model().map(|model| model.url),
            }),
            Self::Ffmpeg => json!({
                "name": "ffmpeg 7.1.1",
                "group": "Video",
                "description": "Required to read a video file. Installs ffmpeg for this computer.",
                "license": "LGPL-2.1-or-later",
                "license_text": FFMPEG_LICENSE,
                "license_url": "https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html",
                "source": FFMPEG_MACOS_ARM_URL,
            }),
        }
    }
}

/// Download or disk size of the runtime package files for `version`.
fn ort_sizes(version: &str, download: bool) -> u64 {
    let pick = |file: &PackageFile| if download { file.packed } else { file.size };
    ort_library(version).map_or(0, |file| pick(&file))
        + ort_license_files(version).iter().map(pick).sum::<u64>()
}

/// A model file pinned by revision and checksum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPin {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// The parsed `models.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub models: Vec<(String, ModelPin)>,
    pub onnxruntime: Option<String>,
}

/// Read a manifest, refusing anything that is not a Hugging Face URL, a 64-digit checksum
/// and a size under 4 GB. The manifest comes from the network, so it is checked here.
pub fn manifest(text: &str) -> Result<Manifest> {
    let bad =
        |what: String| EngineError::new(ErrorCode::BackendFailed, format!("model list: {what}"));
    let root: Value = serde_json::from_str(text).map_err(|err| bad(err.to_string()))?;
    let models = root
        .get("models")
        .and_then(Value::as_object)
        .ok_or_else(|| bad("no models".into()))?;
    let mut out = Vec::new();
    for (id, entry) in models {
        let field = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        let pin = ModelPin {
            version: field("version").to_owned(),
            url: field("url").to_owned(),
            sha256: field("sha256").to_owned(),
            size: entry.get("size").and_then(Value::as_u64).unwrap_or(0),
        };
        let version_ok = !pin.version.is_empty()
            && pin.version.len() <= 40
            && pin
                .version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
        let sha_ok = pin.sha256.len() == 64 && pin.sha256.chars().all(|c| c.is_ascii_hexdigit());
        if !version_ok
            || !sha_ok
            || !(pin.url.is_empty() || pin.url.starts_with("https://huggingface.co/"))
            || pin.size == 0
            || pin.size > 4_000_000_000
        {
            return Err(bad(format!(
                "entry \"{id}\" is not a pinned Hugging Face file"
            )));
        }
        out.push((id.clone(), pin));
    }
    let onnxruntime = root
        .pointer("/onnxruntime/version")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(Manifest {
        models: out,
        onnxruntime,
    })
}

struct FfmpegBuild {
    url: &'static str,
    sha256: &'static str,
    download: u64,
    disk: u64,
}

fn ffmpeg_build() -> std::result::Result<FfmpegBuild, &'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok(FfmpegBuild {
            url: FFMPEG_MACOS_ARM_URL,
            sha256: FFMPEG_MACOS_ARM_SHA,
            download: FFMPEG_MACOS_ARM_DOWNLOAD,
            disk: FFMPEG_MACOS_ARM_DISK,
        }),
        _ => Err(
            "ffmpeg has no download for this platform yet. Install it yourself and the app will use the one on PATH.",
        ),
    }
}

#[cfg(test)]
thread_local! {
    static TEST_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Points component installs at `path` until dropped. Tests use this instead of the
/// process environment, which Rust now treats as unsafe to change.
#[cfg(test)]
struct TestDir(PathBuf);

#[cfg(test)]
impl TestDir {
    fn new(path: PathBuf) -> Self {
        TEST_DIR.with(|slot| *slot.borrow_mut() = Some(path.clone()));
        Self(path)
    }
}

#[cfg(test)]
impl Drop for TestDir {
    fn drop(&mut self) {
        TEST_DIR.with(|slot| *slot.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Where components live.
#[must_use]
pub fn dir() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_DIR.with(|slot| slot.borrow().clone()) {
        return dir;
    }
    if let Some(dir) = std::env::var_os("BEDABELIZER_COMPONENTS") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(std::env::temp_dir, PathBuf::from);
    let base = match std::env::consts::OS {
        "macos" => home.join("Library/Application Support/BeDabelizer"),
        "windows" => std::env::var_os("LOCALAPPDATA")
            .map_or_else(|| home.join("AppData/Local"), PathBuf::from)
            .join("BeDabelizer"),
        _ => std::env::var_os("XDG_DATA_HOME")
            .map_or_else(|| home.join(".local/share"), PathBuf::from)
            .join("bedabelizer"),
    };
    base.join("components")
}

/// The installed file for `id`, when it is there.
#[must_use]
pub fn installed(id: Id) -> Option<PathBuf> {
    let path = dir().join(id.folder()).join(id.main_file()?);
    path.is_file().then_some(path)
}

/// User choices stored beside the components.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    /// Components whose license the user accepted.
    #[serde(default)]
    pub accepted: BTreeSet<String>,
    /// Let ONNX Runtime use Core ML (the Neural Engine and GPU) on macOS.
    #[serde(default)]
    pub coreml: bool,
    /// Run the GPU-enabled operations on the GPU.
    #[serde(default)]
    pub gpu: bool,
    /// Versions installed by an update, by component id. A component not listed is at the
    /// version this build pins.
    #[serde(default)]
    pub versions: std::collections::BTreeMap<String, String>,
}

fn choices_path() -> PathBuf {
    dir().join("settings.json")
}

#[must_use]
pub fn choices() -> Choices {
    std::fs::read(choices_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_choices(choices: &Choices) -> Result<()> {
    std::fs::create_dir_all(dir()).map_err(io_error)?;
    let text = serde_json::to_vec_pretty(choices).unwrap_or_default();
    crate::io::atomic_write(&choices_path(), &text)
}

/// Physical memory, when the platform reports it.
#[must_use]
pub fn memory_bytes() -> Option<u64> {
    match std::env::consts::OS {
        "macos" => Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| text.trim().parse().ok()),
        "linux" => std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|line| line.starts_with("MemTotal:"))
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|kb| kb.parse::<u64>().ok())
                    .map(|kb| kb * 1024)
            }),
        _ => None,
    }
}

/// Progress of one download.
#[derive(Debug, Default)]
pub struct Install {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub running: AtomicBool,
    pub cancel: CancelToken,
    pub error: Mutex<Option<String>>,
}

/// Every component, its state, and the stored choices, as the Settings panel shows them.
#[must_use]
pub fn status_json(progress: &dyn Fn(Id) -> Option<Value>) -> Value {
    let choices = choices();
    let found = lock_found().clone();
    let components: Vec<Value> = Id::ALL
        .into_iter()
        .filter(|id| id.listed())
        .map(|id| {
            let mut entry = id.describe();
            entry["id"] = json!(id.as_str());
            entry["download_bytes"] = json!(id.download_bytes());
            entry["disk_bytes"] = json!(id.disk_bytes());
            entry["installed"] = json!(installed(id).is_some());
            entry["accepted"] = json!(choices.accepted.contains(id.as_str()));
            entry["unavailable"] = json!(id.unavailable());
            entry["progress"] = progress(id).unwrap_or(Value::Null);
            entry["version"] = json!(id.version());
            // A newer version found by the last check, offered only for an installed one.
            let newer = found.as_ref().and_then(|found| {
                if id == Id::OnnxRuntime {
                    found.onnxruntime.clone().map(|version| (version, 0))
                } else {
                    found
                        .models
                        .iter()
                        .find(|(name, _)| name == id.as_str())
                        .map(|(_, pin)| (pin.version.clone(), pin.size))
                }
            });
            entry["update"] = match newer {
                Some((version, size)) if installed(id).is_some() => {
                    json!({ "version": version, "bytes": size })
                }
                _ => Value::Null,
            };
            entry
        })
        .collect();
    let available = available_memory_bytes();
    let limits: Vec<Value> = [(2u32, 512u32), (4, 256)]
        .into_iter()
        .map(|(scale, tile)| {
            json!({
                "scale": scale,
                "tile": tile,
                "max_megapixels": crate::tiles::max_output_pixels(available, scale, tile) / 1_000_000,
            })
        })
        .collect();
    json!({
        "folder": dir().display().to_string(),
        "components": components,
        "planned": planned(),
        "coreml": choices.coreml,
        "coreml_supported": std::env::consts::OS == "macos",
        "memory_bytes": memory_bytes(),
        "available_memory_bytes": available,
        "restoration": {
            "usable_bytes": crate::tiles::usable_bytes(available),
            "limits": limits,
        },
        "check": {
            "running": CHECKING.load(Ordering::SeqCst),
            "done": found.as_ref().is_some_and(|found| found.checked),
            "error": found.as_ref().and_then(|found| found.error.clone()),
            "source": MANIFEST_URL,
        },
    })
}

/// Memory the system could give a new job right now (free, cached and reclaimable pages),
/// in bytes. `BEDABELIZER_AVAILABLE_MEMORY` overrides it, for tests and for a user who
/// wants a lower ceiling. When the platform does not say, half of the physical memory, or
/// 4 GiB when that is unknown too.
#[must_use]
pub fn available_memory_bytes() -> u64 {
    if let Some(bytes) = std::env::var("BEDABELIZER_AVAILABLE_MEMORY")
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
    {
        return bytes;
    }
    let measured = match std::env::consts::OS {
        "macos" => Command::new("vm_stat")
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| parse_vm_stat(&text)),
        "linux" => std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|line| line.starts_with("MemAvailable:"))
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|kb| kb.parse::<u64>().ok())
                    .map(|kb| kb * 1024)
            }),
        _ => None,
    };
    measured.unwrap_or_else(|| memory_bytes().map_or(4 << 30, |total| total / 2))
}

/// Free, inactive and speculative pages from `vm_stat` output, in bytes.
fn parse_vm_stat(text: &str) -> Option<u64> {
    let page: u64 = text
        .lines()
        .next()?
        .split("page size of ")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let pages = |name: &str| -> u64 {
        text.lines()
            .find(|line| line.starts_with(name))
            .and_then(|line| line.split(':').nth(1))
            .and_then(|value| value.trim().trim_end_matches('.').parse().ok())
            .unwrap_or(0)
    };
    let total = pages("Pages free") + pages("Pages inactive") + pages("Pages speculative");
    (total > 0).then_some(total * page)
}

/// Tools the panel names but cannot download yet, and why.
fn planned() -> Value {
    json!([
        {
            "id": "imagemagick",
            "name": "ImageMagick",
            "license": "ImageMagick License (Apache 2.0 style)",
            "license_url": "https://imagemagick.org/script/license.php",
            "reason": "The ImageMagick operations are not built yet.",
        },
        {
            "id": "opencv",
            "name": "OpenCV",
            "license": "Apache 2.0",
            "license_url": "https://opencv.org/license/",
            "reason": "OpenCV is built into the engine with --features opencv, so it cannot be downloaded into a finished app.",
        },
    ])
}

/// Download and check `id`. The user must have accepted its license in this call or
/// before. Blocks until done; the bridge runs it on a thread and reads `progress`.
pub fn install(id: Id, accept_license: bool, progress: &Install) -> Result<()> {
    if let Some(reason) = id.unavailable() {
        return Err(EngineError::new(ErrorCode::Setup, reason));
    }
    let mut stored = choices();
    if !stored.accepted.contains(id.as_str()) {
        if !accept_license {
            return Err(EngineError::new(
                ErrorCode::Usage,
                format!("accept the {} license to download it", id.as_str()),
            ));
        }
        stored.accepted.insert(id.as_str().to_owned());
        save_choices(&stored)?;
    }
    if installed(id).is_some() {
        return Ok(());
    }
    let version = id.version();
    let pin = id.model();
    install_version(id, &version, pin.as_ref(), progress)
}

/// Download `version` of `id` into its own folder. `pin` is the model file to fetch (None
/// for the runtime and ffmpeg). Nothing is visible to the engine until the checksum passed
/// and the folder was renamed into place.
fn install_version(
    id: Id,
    version: &str,
    pin: Option<&ModelPin>,
    progress: &Install,
) -> Result<()> {
    let total = match (id, pin) {
        (Id::OnnxRuntime, _) => ort_sizes(version, true),
        (_, Some(pin)) => pin.size,
        _ => id.download_bytes(),
    };
    progress.total.store(total, Ordering::SeqCst);
    progress.done.store(0, Ordering::SeqCst);
    let root = dir();
    std::fs::create_dir_all(&root).map_err(io_error)?;
    let folder = id.folder_for(version);
    let staging = root.join(format!(".{folder}.part"));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(io_error)?;
    let result = match (id, pin) {
        (Id::OnnxRuntime, _) => install_ort(version, &staging, progress),
        (Id::Ffmpeg, _) => install_ffmpeg(&staging, progress),
        (_, Some(pin)) => install_model(id, pin, &staging, progress),
        (_, None) => Err(EngineError::new(
            ErrorCode::Setup,
            format!("{} has no pinned file", id.as_str()),
        )),
    };
    if let Err(err) = result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(err);
    }
    let target = root.join(&folder);
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&staging, &target).map_err(io_error)?;
    Ok(())
}

/// Delete an installed component. The license choice is kept; an update choice is not, so
/// the next download is the version this build pins.
pub fn remove(id: Id) -> Result<()> {
    let target = dir().join(id.folder());
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(io_error)?;
    }
    let mut stored = choices();
    if stored.versions.remove(id.as_str()).is_some() {
        save_choices(&stored)?;
    }
    Ok(())
}

/// What "Check for models" found, kept until the next check.
#[derive(Debug, Clone, Default)]
struct Found {
    /// A check has finished (successfully or not).
    checked: bool,
    error: Option<String>,
    /// Newer pins by component id.
    models: Vec<(String, ModelPin)>,
    /// A newer ONNX Runtime release the engine has a table for.
    onnxruntime: Option<String>,
}

static FOUND: Mutex<Option<Found>> = Mutex::new(None);
static CHECKING: AtomicBool = AtomicBool::new(false);

fn lock_found() -> std::sync::MutexGuard<'static, Option<Found>> {
    FOUND
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether `later` is a later release than `current`, comparing dotted numbers.
fn newer_release(later: &str, current: &str) -> bool {
    let parts = |text: &str| -> Vec<u64> {
        text.split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    parts(later) > parts(current)
}

/// Compare a fetched manifest with what is installed. Only components that are installed
/// and whose pinned version differs are listed; the runtime is listed only for a release
/// the engine knows (`ORT_RELEASES`).
fn compare(remote: &Manifest, installed_version: &dyn Fn(Id) -> Option<String>) -> Found {
    let mut models = Vec::new();
    for (name, pin) in &remote.models {
        let Ok(id) = Id::parse(name) else { continue };
        if let Some(have) = installed_version(id)
            && have != pin.version
            && !pin.url.is_empty()
        {
            models.push((name.clone(), pin.clone()));
        }
    }
    let onnxruntime = remote.onnxruntime.clone().filter(|latest| {
        ORT_RELEASES.contains(&latest.as_str())
            && installed_version(Id::OnnxRuntime).is_some_and(|have| newer_release(latest, &have))
    });
    Found {
        checked: true,
        error: None,
        models,
        onnxruntime,
    }
}

fn fetch_manifest() -> Result<String> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "20",
            "--max-filesize",
            "1000000",
            MANIFEST_URL,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            EngineError::new(
                ErrorCode::Setup,
                format!("could not run curl to look for models: {err}"),
            )
        })?;
    if !out.status.success() {
        return Err(EngineError::new(
            ErrorCode::BackendFailed,
            format!(
                "could not look up the latest models: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    String::from_utf8(out.stdout)
        .map_err(|_| EngineError::new(ErrorCode::BackendFailed, "the model list is not text"))
}

/// Look up the latest pinned version of every installed model and of ONNX Runtime. Reads
/// only the manifest; downloads nothing. Blocks on the network, so the bridge runs it on
/// a thread and the panel reads `status_json`.
pub fn check_for_updates() {
    check_with(fetch_manifest);
}

fn check_with(fetch: impl FnOnce() -> Result<String>) {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let outcome = fetch()
        .and_then(|text| manifest(&text))
        .map(|remote| compare(&remote, &|id| installed(id).map(|_| id.version())));
    *lock_found() = Some(match outcome {
        Ok(found) => found,
        Err(err) => Found {
            checked: true,
            error: Some(err.message),
            ..Found::default()
        },
    });
    CHECKING.store(false, Ordering::SeqCst);
}

/// Install the newer version found by the last check, beside the old one, then switch to
/// it and remove the old folder. Never runs by itself. The license was accepted for the
/// component when it was first installed.
pub fn update(id: Id, progress: &Install) -> Result<()> {
    let stored = choices();
    if !stored.accepted.contains(id.as_str()) || installed(id).is_none() {
        return Err(EngineError::new(
            ErrorCode::Usage,
            format!("install {} before updating it", id.as_str()),
        ));
    }
    let found = lock_found().clone().unwrap_or_default();
    let old_folder = id.folder();
    let (version, pin) = if id == Id::OnnxRuntime {
        let latest = found
            .onnxruntime
            .ok_or_else(|| EngineError::new(ErrorCode::Usage, "no newer ONNX Runtime was found"))?;
        (latest, None)
    } else {
        let (_, pin) = found
            .models
            .into_iter()
            .find(|(name, _)| name == id.as_str())
            .ok_or_else(|| EngineError::new(ErrorCode::Usage, "no newer version was found"))?;
        (pin.version.clone(), Some(pin))
    };
    install_version(id, &version, pin.as_ref(), progress)?;
    let mut stored = choices();
    stored
        .versions
        .insert(id.as_str().to_owned(), version.clone());
    save_choices(&stored)?;
    if let Some(found) = lock_found().as_mut() {
        found.models.retain(|(name, _)| name != id.as_str());
        if id == Id::OnnxRuntime {
            found.onnxruntime = None;
        }
    }
    if id.folder_for(&version) != old_folder {
        let _ = std::fs::remove_dir_all(dir().join(old_folder));
    }
    Ok(())
}

fn install_ffmpeg(staging: &Path, progress: &Install) -> Result<()> {
    let build = ffmpeg_build().map_err(|reason| EngineError::new(ErrorCode::Setup, reason))?;
    let zip_path = staging.join("ffmpeg.zip");
    curl_to_file(build.url, None, &zip_path, progress, 0)?;
    progress.cancel.check()?;
    let zip = std::fs::read(&zip_path).map_err(io_error)?;
    let _ = std::fs::remove_file(&zip_path);
    check_sha256(&zip, build.sha256, "ffmpeg")?;
    let binary = unzip_named(&zip, "ffmpeg")?;
    let dest = staging.join(Id::Ffmpeg.main_file().unwrap_or("ffmpeg"));
    crate::io::atomic_write(&dest, &binary)?;
    make_executable(&dest)?;
    for name in [
        "licenses/COPYING.LGPLv2.1",
        "licenses/COPYING.LGPLv3",
        "licenses/LICENSE.md",
    ] {
        let Ok(text) = unzip_named(&zip, name) else {
            continue;
        };
        let path = staging.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_error)?;
        }
        crate::io::atomic_write(&path, &text)?;
    }
    Ok(())
}

fn unzip_named(zip: &[u8], name: &str) -> Result<Vec<u8>> {
    let directory = ZipDirectory::parse_tail(zip, |offset, size| {
        let start = usize::try_from(offset).map_err(|_| broken("range"))?;
        let end = start
            .checked_add(usize::try_from(size).map_err(|_| broken("range"))?)
            .ok_or_else(|| broken("range"))?;
        zip.get(start..end)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| broken("range"))
    })?;
    let entry = directory
        .entries
        .iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| broken("missing file"))?;
    let header = usize::try_from(entry.header).map_err(|_| broken("local header"))?;
    let local = zip.get(header..).ok_or_else(|| broken("local header"))?;
    if le32(local, 0) != Some(0x0403_4b50) {
        return Err(broken("local header"));
    }
    let skip = 30
        + usize::from(le16(local, 26).ok_or_else(|| broken("local header"))?)
        + usize::from(le16(local, 28).ok_or_else(|| broken("local header"))?);
    let packed = local
        .get(skip..skip + entry.packed as usize)
        .ok_or_else(|| broken("compressed data"))?;
    inflate(entry, packed)
}

fn make_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(io_error)?;
    }
    if std::env::consts::OS == "macos" {
        let _ = Command::new("xattr")
            .args(["-d", "com.apple.quarantine"])
            .arg(path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(())
}

fn install_model(id: Id, pin: &ModelPin, staging: &Path, progress: &Install) -> Result<()> {
    if pin.url.is_empty() {
        return Err(EngineError::new(
            ErrorCode::Setup,
            format!("{} has no published download yet", id.as_str()),
        ));
    }
    let path = staging.join("model.onnx");
    curl_to_file(&pin.url, None, &path, progress, 0)?;
    progress.cancel.check()?;
    check_sha256(
        &std::fs::read(&path).map_err(io_error)?,
        &pin.sha256,
        id.as_str(),
    )
}

fn install_ort(version: &str, staging: &Path, progress: &Install) -> Result<()> {
    if !ORT_RELEASES.contains(&version) {
        return Err(EngineError::new(
            ErrorCode::Setup,
            format!("ONNX Runtime {version} is not a release this app has a checksum table for"),
        ));
    }
    let library =
        ort_library(version).map_err(|reason| EngineError::new(ErrorCode::Setup, reason))?;
    let package = ort_package(version);
    let directory = ZipDirectory::read(&package)?;
    let mut base = 0;
    for file in std::iter::once(&library).chain(ort_license_files(version).iter()) {
        let bytes = directory.extract(&package, file.entry, staging, progress, base)?;
        check_sha256(&bytes, file.sha256, file.entry)?;
        crate::io::atomic_write(&staging.join(file.file), &bytes)?;
        base += file.packed;
    }
    Ok(())
}

fn check_sha256(bytes: &[u8], expected: &str, what: &str) -> Result<()> {
    let actual = format!("{:x}", Sha256::digest(bytes));
    if actual == expected {
        Ok(())
    } else {
        Err(EngineError::new(
            ErrorCode::BackendFailed,
            format!("{what} did not match its checksum, so it was not installed"),
        ))
    }
}

/// Run `curl` into `path`, counting bytes into `progress.done` on top of `base`.
fn curl_to_file(
    url: &str,
    range: Option<(u64, u64)>,
    path: &Path,
    progress: &Install,
    base: u64,
) -> Result<()> {
    let mut command = Command::new("curl");
    command.args(["-fsSL", "--retry", "3", "--connect-timeout", "20", "-o"]);
    command.arg(path);
    if let Some((start, end)) = range {
        command.arg("-r").arg(format!("{start}-{end}"));
    }
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|err| {
        EngineError::new(
            ErrorCode::Setup,
            format!("could not run curl to download: {err}"),
        )
    })?;
    loop {
        if let Some(status) = child.try_wait().map_err(io_error)? {
            let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
            progress.done.store(base + size, Ordering::SeqCst);
            if status.success() {
                return Ok(());
            }
            let mut message = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut stderr, &mut message);
            }
            return Err(EngineError::new(
                ErrorCode::BackendFailed,
                format!("download failed: {}", message.trim()),
            ));
        }
        if progress.cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(EngineError::new(ErrorCode::Cancelled, "download cancelled"));
        }
        let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
        progress.done.store(base + size, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Bytes of a range, read into memory. For the small parts of the package.
fn curl_bytes(url: &str, range: &str) -> Result<Vec<u8>> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--retry",
            "3",
            "--connect-timeout",
            "20",
            "-r",
            range,
            url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            EngineError::new(
                ErrorCode::Setup,
                format!("could not run curl to download: {err}"),
            )
        })?;
    if !out.status.success() {
        return Err(EngineError::new(
            ErrorCode::BackendFailed,
            format!(
                "download failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    Ok(out.stdout)
}

/// Entries of a remote zip file, read from its central directory with HTTP ranges.
struct ZipDirectory {
    entries: Vec<ZipEntry>,
}

struct ZipEntry {
    name: String,
    method: u16,
    packed: u64,
    size: u64,
    header: u64,
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn broken(what: &str) -> EngineError {
    EngineError::new(
        ErrorCode::BackendFailed,
        format!("the download package is not a zip file as expected ({what})"),
    )
}

impl ZipDirectory {
    fn read(url: &str) -> Result<Self> {
        let tail = curl_bytes(url, "-65536")?;
        Self::parse_tail(&tail, |offset, size| {
            curl_bytes(url, &format!("{offset}-{}", offset + size - 1))
        })
    }

    /// Find the end record in `tail`, then read the directory with `fetch(offset, size)`.
    fn parse_tail(tail: &[u8], fetch: impl Fn(u64, u64) -> Result<Vec<u8>>) -> Result<Self> {
        let end = (0..tail.len().saturating_sub(21))
            .rev()
            .find(|&at| le32(tail, at) == Some(0x0605_4b50))
            .ok_or_else(|| broken("no end record"))?;
        let size = u64::from(le32(tail, end + 12).ok_or_else(|| broken("end record"))?);
        let offset = u64::from(le32(tail, end + 16).ok_or_else(|| broken("end record"))?);
        if size == 0 || size > 16 * 1024 * 1024 {
            return Err(broken("directory size"));
        }
        let directory = fetch(offset, size)?;
        let mut entries = Vec::new();
        let mut at = 0;
        while le32(&directory, at) == Some(0x0201_4b50) {
            let field = |off: usize| le16(&directory, at + off).ok_or_else(|| broken("entry"));
            let word = |off: usize| le32(&directory, at + off).ok_or_else(|| broken("entry"));
            let (name_len, extra_len, comment_len) = (
                usize::from(field(28)?),
                usize::from(field(30)?),
                usize::from(field(32)?),
            );
            let name = directory
                .get(at + 46..at + 46 + name_len)
                .ok_or_else(|| broken("entry name"))?;
            entries.push(ZipEntry {
                name: String::from_utf8_lossy(name).into_owned(),
                method: field(10)?,
                packed: u64::from(word(20)?),
                size: u64::from(word(24)?),
                header: u64::from(word(42)?),
            });
            at += 46 + name_len + extra_len + comment_len;
        }
        if entries.is_empty() {
            return Err(broken("empty directory"));
        }
        Ok(Self { entries })
    }

    /// Download and inflate one entry.
    fn extract(
        &self,
        url: &str,
        name: &str,
        staging: &Path,
        progress: &Install,
        base: u64,
    ) -> Result<Vec<u8>> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .ok_or_else(|| broken("missing file"))?;
        let local = curl_bytes(url, &format!("{}-{}", entry.header, entry.header + 29))?;
        if le32(&local, 0) != Some(0x0403_4b50) {
            return Err(broken("local header"));
        }
        let skip = 30
            + u64::from(le16(&local, 26).ok_or_else(|| broken("local header"))?)
            + u64::from(le16(&local, 28).ok_or_else(|| broken("local header"))?);
        let start = entry.header + skip;
        let part = staging.join("download.part");
        if entry.packed > 0 {
            curl_to_file(
                url,
                Some((start, start + entry.packed - 1)),
                &part,
                progress,
                base,
            )?;
        } else {
            std::fs::File::create(&part)
                .map_err(io_error)?
                .flush()
                .map_err(io_error)?;
        }
        let packed = std::fs::read(&part).map_err(io_error)?;
        let _ = std::fs::remove_file(&part);
        inflate(entry, &packed)
    }
}

fn inflate(entry: &ZipEntry, packed: &[u8]) -> Result<Vec<u8>> {
    let bytes = match entry.method {
        0 => packed.to_vec(),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(
            packed,
            usize::try_from(entry.size).unwrap_or(usize::MAX),
        )
        .map_err(|_| broken("compressed data"))?,
        _ => return Err(broken("compression method")),
    };
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) == entry.size {
        Ok(bytes)
    } else {
        Err(broken("size"))
    }
}

fn io_error(err: std::io::Error) -> EngineError {
    EngineError::new(ErrorCode::Io, err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A two-entry zip: one stored, one deflated.
    fn sample_zip() -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        let files: [(&str, &[u8], bool); 2] =
            [("a.txt", b"hello", false), ("dir/b.bin", &[7u8; 300], true)];
        for (name, data, deflate) in files {
            let packed = if deflate {
                miniz_oxide::deflate::compress_to_vec(data, 6)
            } else {
                data.to_vec()
            };
            let offset = u32::try_from(out.len()).unwrap();
            let method: u16 = if deflate { 8 } else { 0 };
            out.extend(0x0403_4b50u32.to_le_bytes());
            out.extend([20, 0, 0, 0]);
            out.extend(method.to_le_bytes());
            out.extend([0; 8]); // time, date, crc
            out.extend(u32::try_from(packed.len()).unwrap().to_le_bytes());
            out.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
            out.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
            out.extend(3u16.to_le_bytes());
            out.extend(name.as_bytes());
            out.extend([1, 2, 3]); // local extra field, longer than the central one
            out.extend(&packed);
            central.extend(0x0201_4b50u32.to_le_bytes());
            central.extend([20, 0, 20, 0, 0, 0]);
            central.extend(method.to_le_bytes());
            central.extend([0; 8]);
            central.extend(u32::try_from(packed.len()).unwrap().to_le_bytes());
            central.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
            central.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
            central.extend([0; 12]); // extra, comment, disk, attributes
            central.extend(offset.to_le_bytes());
            central.extend(name.as_bytes());
        }
        let directory_at = u32::try_from(out.len()).unwrap();
        out.extend(&central);
        out.extend(0x0605_4b50u32.to_le_bytes());
        out.extend([0; 4]);
        out.extend(2u16.to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(u32::try_from(central.len()).unwrap().to_le_bytes());
        out.extend(directory_at.to_le_bytes());
        out.extend([0; 2]);
        out
    }

    #[test]
    fn a_remote_zip_entry_is_found_and_inflated_from_ranges() {
        let zip = sample_zip();
        let fetch =
            |offset: u64, size: u64| Ok(zip[offset as usize..(offset + size) as usize].to_vec());
        let tail_start = zip.len().saturating_sub(40);
        let directory = ZipDirectory::parse_tail(&zip[tail_start..], fetch).unwrap();
        assert_eq!(directory.entries.len(), 2);
        for (name, expected) in [("a.txt", b"hello".to_vec()), ("dir/b.bin", vec![7u8; 300])] {
            let entry = directory.entries.iter().find(|e| e.name == name).unwrap();
            let local = &zip[entry.header as usize..];
            let skip =
                30 + usize::from(le16(local, 26).unwrap()) + usize::from(le16(local, 28).unwrap());
            let packed = &local[skip..skip + entry.packed as usize];
            assert_eq!(inflate(entry, packed).unwrap(), expected, "{name}");
        }
        assert!(ZipDirectory::parse_tail(b"not a zip at all, just text", fetch).is_err());
    }

    #[test]
    fn checksums_must_match_and_every_component_has_a_license() {
        assert!(
            check_sha256(
                b"abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                "x"
            )
            .is_ok()
        );
        assert!(
            check_sha256(
                b"abd",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                "x"
            )
            .is_err()
        );
        for id in Id::ALL {
            let entry = id.describe();
            let text = entry["license_text"].as_str().unwrap();
            assert!(
                text.starts_with("MIT License")
                    || text.starts_with("BSD 3-Clause License")
                    || text.contains("GNU LESSER GENERAL PUBLIC LICENSE")
                    || text.contains("DINOv3 License")
                    || text.contains("Apache License"),
                "{id:?}"
            );
            assert_eq!(Id::parse(id.as_str()).unwrap(), id);
            assert!(id.download_bytes() > 0 || id.unavailable().is_some());
        }
        assert!(Id::parse("nope").is_err());
    }

    #[test]
    fn install_needs_the_license_and_choices_round_trip() {
        let choices = Choices {
            accepted: ["birefnet".to_owned()].into_iter().collect(),
            coreml: true,
            gpu: true,
            ..Choices::default()
        };
        let text = serde_json::to_string(&choices).unwrap();
        assert_eq!(serde_json::from_str::<Choices>(&text).unwrap(), choices);
        assert_eq!(
            serde_json::from_str::<Choices>("{}").unwrap(),
            Choices::default()
        );
        // Without acceptance nothing is downloaded. (Acceptance may already be stored on a
        // developer machine, in which case this checks nothing beyond not panicking.)
        if !self::choices().accepted.contains("birefnet_lite") {
            let progress = Install::default();
            let err = install(Id::BiRefNetLite, false, &progress).unwrap_err();
            assert_eq!(err.code, ErrorCode::Usage);
            assert_eq!(progress.done.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn the_pinned_ffmpeg_archive_installs_and_reads_a_frame() {
        if std::env::var("BEDABELIZER_TEST_FFMPEG").ok().as_deref() != Some("1") {
            return;
        }
        let root =
            std::env::temp_dir().join(format!("bedabelizer-ffmpeg-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let _hold = TestDir::new(root.clone());
        let progress = Install::default();
        install(Id::Ffmpeg, true, &progress).unwrap();
        let ffmpeg = installed(Id::Ffmpeg).expect("ffmpeg installed");
        let clip = root.join("tiny.mp4");
        let made = Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=16x16:rate=10:duration=0.3",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "1",
            ])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(
            made.success(),
            "the installed ffmpeg could not write a clip"
        );
        let info = crate::video::probe(&clip, None).unwrap();
        assert_eq!(info.frames, 3, "{info:?}");
        assert_eq!((info.width, info.height), (16, 16));
    }
}

#[cfg(test)]
#[path = "components_update_tests.rs"]
mod update_tests;
