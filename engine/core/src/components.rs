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

/// The ONNX Runtime release the engine's bindings were written for (C API 22 or later).
pub const ORT_VERSION: &str = "1.31.1";
const ORT_PACKAGE: &str = "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.31.1/microsoft.ml.onnxruntime.1.31.1.nupkg";

const ORT_LICENSE: &str = include_str!("../licenses/onnxruntime.txt");
const BIREFNET_LICENSE: &str = include_str!("../licenses/birefnet.txt");
const BEN3_LICENSE: &str = include_str!("../licenses/ben3.txt");
const FFMPEG_LICENSE: &str = include_str!("../licenses/ffmpeg-lgpl-2.1.txt");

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

const ORT_LICENSE_FILES: [PackageFile; 2] = [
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
        sha256: "c53a76501ef60db6f865f20599f220761201ac4057683acefdab37d861b86622",
        packed: 33_312,
        size: 344_457,
    },
];

/// This platform's ONNX Runtime library in the package, or why there is none.
fn ort_library() -> std::result::Result<PackageFile, &'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok(PackageFile {
            entry: "runtimes/osx-arm64/native/libonnxruntime.dylib",
            file: "libonnxruntime.dylib",
            sha256: "2685dc296147c47b0dbd8e0615547b12fc0c445d158d1f374cbd0705d9626fdc",
            packed: 12_566_259,
            size: 44_830_288,
        }),
        ("linux", "x86_64") => Ok(PackageFile {
            entry: "runtimes/linux-x64/native/libonnxruntime.so",
            file: "libonnxruntime.so",
            sha256: "a96f132e5eb5ca04e23a7d2fc1078fb95aa591e8d71d0f237702ece3a1e0f4ea",
            packed: 11_156_791,
            size: 29_345_384,
        }),
        ("linux", "aarch64") => Ok(PackageFile {
            entry: "runtimes/linux-arm64/native/libonnxruntime.so",
            file: "libonnxruntime.so",
            sha256: "7e17c55d675be73f67a218dbecb55522395f61dafb3da03ebc7ade56a4c2f813",
            packed: 10_083_741,
            size: 25_266_408,
        }),
        ("windows", "x86_64") => Ok(PackageFile {
            entry: "runtimes/win-x64/native/onnxruntime.dll",
            file: "onnxruntime.dll",
            sha256: "cb2fa518b18356617f6f9f460c012501da2819ec7e5c1d80bd8f5de20492db0c",
            packed: 6_331_924,
            size: 17_253_728,
        }),
        ("windows", "aarch64") => Ok(PackageFile {
            entry: "runtimes/win-arm64/native/onnxruntime.dll",
            file: "onnxruntime.dll",
            sha256: "3ec71b45c71ed057096f4914fddb379a38b9ec813794052b96fec7de81e2ea20",
            packed: 6_307_971,
            size: 17_507_640,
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
    Ffmpeg,
}

impl Id {
    pub const ALL: [Self; 5] = [
        Self::OnnxRuntime,
        Self::BiRefNetLite,
        Self::BiRefNet,
        Self::Ben3,
        Self::Ffmpeg,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnnxRuntime => "onnxruntime",
            Self::BiRefNetLite => "birefnet_lite",
            Self::BiRefNet => "birefnet",
            Self::Ben3 => "ben3",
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

    fn folder(self) -> String {
        match self {
            Self::OnnxRuntime => format!("onnxruntime-{ORT_VERSION}"),
            Self::BiRefNetLite => "birefnet-lite-de15b22".to_owned(),
            Self::BiRefNet => "birefnet-534d3c8".to_owned(),
            Self::Ben3 => "ben3-65375e5".to_owned(),
            Self::Ffmpeg => "ffmpeg-7.1.1".to_owned(),
        }
    }

    /// The file the engine loads, relative to the component's folder.
    fn main_file(self) -> Option<&'static str> {
        match self {
            Self::OnnxRuntime => ort_library().ok().map(|file| file.file),
            Self::BiRefNetLite | Self::BiRefNet | Self::Ben3 => Some("model.onnx"),
            Self::Ffmpeg => Some(if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            }),
        }
    }

    fn model(self) -> Option<ModelFile> {
        match self {
            Self::OnnxRuntime | Self::Ffmpeg => None,
            Self::BiRefNetLite => Some(ModelFile {
                url: "https://huggingface.co/onnx-community/BiRefNet_lite-ONNX/resolve/de15b22ba131738a16dff04aab8bdf8dc32e3ac1/onnx/model.onnx",
                sha256: "5600024376f572a557870a5eb0afb1e5961636bef4e1e22132025467d0f03333",
                size: 224_005_088,
            }),
            Self::BiRefNet => Some(ModelFile {
                url: "https://huggingface.co/onnx-community/BiRefNet-ONNX/resolve/534d3c82d3bb8b2f0867db6dfbc3a525b8e42f67/onnx/model.onnx",
                sha256: "58f621f00f5d756097615970a88a791584600dcf7c45b18a0a6267535a1ebd3c",
                size: 972_666_916,
            }),
            Self::Ben3 => Some(ModelFile {
                url: "https://huggingface.co/PramaLLC/BEN3/resolve/65375e59851e9ce58ca5033bfa44f4ff75aa00d5/ben3.onnx",
                sha256: "a8aee342cb7742e95cf1a3251201608e0978701c6ddc39598ca1b6fce7ccd4f3",
                size: 431_727_379,
            }),
        }
    }

    fn download_bytes(self) -> u64 {
        match self {
            Self::OnnxRuntime => {
                ort_library().map_or(0, |file| file.packed)
                    + ORT_LICENSE_FILES.iter().map(|f| f.packed).sum::<u64>()
            }
            Self::Ffmpeg => ffmpeg_build().map_or(0, |build| build.download),
            _ => self.model().map_or(0, |model| model.size),
        }
    }

    fn disk_bytes(self) -> u64 {
        match self {
            Self::OnnxRuntime => {
                ort_library().map_or(0, |file| file.size)
                    + ORT_LICENSE_FILES.iter().map(|f| f.size).sum::<u64>()
            }
            Self::Ffmpeg => ffmpeg_build().map_or(0, |build| build.disk),
            _ => self.model().map_or(0, |model| model.size),
        }
    }

    fn unavailable(self) -> Option<&'static str> {
        match self {
            Self::OnnxRuntime => ort_library().err(),
            Self::Ffmpeg => ffmpeg_build().err(),
            _ => None,
        }
    }

    fn describe(self) -> Value {
        match self {
            Self::OnnxRuntime => json!({
                "name": format!("ONNX Runtime {ORT_VERSION}"),
                "group": "Background removal",
                "description": "Microsoft's engine for running AI models on this computer. Needed by the background-removal operations.",
                "license": "MIT",
                "license_text": ORT_LICENSE,
                "license_url": "https://github.com/microsoft/onnxruntime/blob/main/LICENSE",
                "source": ORT_PACKAGE,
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

struct ModelFile {
    url: &'static str,
    sha256: &'static str,
    size: u64,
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
    let components: Vec<Value> = Id::ALL
        .into_iter()
        .map(|id| {
            let mut entry = id.describe();
            entry["id"] = json!(id.as_str());
            entry["download_bytes"] = json!(id.download_bytes());
            entry["disk_bytes"] = json!(id.disk_bytes());
            entry["installed"] = json!(installed(id).is_some());
            entry["accepted"] = json!(choices.accepted.contains(id.as_str()));
            entry["unavailable"] = json!(id.unavailable());
            entry["progress"] = progress(id).unwrap_or(Value::Null);
            entry
        })
        .collect();
    json!({
        "folder": dir().display().to_string(),
        "components": components,
        "planned": planned(),
        "coreml": choices.coreml,
        "coreml_supported": std::env::consts::OS == "macos",
        "memory_bytes": memory_bytes(),
    })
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
    progress.total.store(id.download_bytes(), Ordering::SeqCst);
    progress.done.store(0, Ordering::SeqCst);
    let root = dir();
    std::fs::create_dir_all(&root).map_err(io_error)?;
    let staging = root.join(format!(".{}.part", id.folder()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(io_error)?;
    let result = match id {
        Id::OnnxRuntime => install_ort(&staging, progress),
        Id::Ffmpeg => install_ffmpeg(&staging, progress),
        Id::BiRefNetLite | Id::BiRefNet | Id::Ben3 => install_model(id, &staging, progress),
    };
    if let Err(err) = result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(err);
    }
    let target = root.join(id.folder());
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&staging, &target).map_err(io_error)?;
    Ok(())
}

/// Delete an installed component. The license choice is kept.
pub fn remove(id: Id) -> Result<()> {
    let target = dir().join(id.folder());
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(io_error)?;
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

fn install_model(id: Id, staging: &Path, progress: &Install) -> Result<()> {
    let Some(model) = id.model() else {
        return Ok(());
    };
    let path = staging.join("model.onnx");
    curl_to_file(model.url, None, &path, progress, 0)?;
    progress.cancel.check()?;
    check_sha256(
        &std::fs::read(&path).map_err(io_error)?,
        model.sha256,
        id.as_str(),
    )
}

fn install_ort(staging: &Path, progress: &Install) -> Result<()> {
    let library = ort_library().map_err(|reason| EngineError::new(ErrorCode::Setup, reason))?;
    let directory = ZipDirectory::read(ORT_PACKAGE)?;
    let mut base = 0;
    for file in std::iter::once(&library).chain(ORT_LICENSE_FILES.iter()) {
        let bytes = directory.extract(ORT_PACKAGE, file.entry, staging, progress, base)?;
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
                    || text.contains("GNU LESSER GENERAL PUBLIC LICENSE")
                    || text.contains("DINOv3 License"),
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
