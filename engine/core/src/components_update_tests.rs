//! "Check for models" and "Update": the manifest rules, the comparison with what is
//! installed, and an update that installs beside the old version. No test touches the
//! network: the check gets a fake manifest and the update downloads a `file://` URL.

use super::*;

/// The last check is process-wide state, so these tests take turns.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("bedabelizer-update-{name}-{}", std::process::id()))
}

#[cfg(unix)]
fn pin(version: &str, url: &str, bytes: &[u8]) -> ModelPin {
    ModelPin {
        version: version.to_owned(),
        url: url.to_owned(),
        sha256: format!("{:x}", Sha256::digest(bytes)),
        size: bytes.len() as u64,
    }
}

const GOOD: &str = r#"{"schema":1,"models":{"realcugan_2x":{"version":"abc1234","url":"https://huggingface.co/x/y/resolve/abc/m.onnx","sha256":"0000000000000000000000000000000000000000000000000000000000000000","size":10}},"onnxruntime":{"version":"1.32.0"}}"#;

#[test]
fn the_embedded_manifest_pins_every_model_and_matches_the_code() {
    let manifest = manifest(MANIFEST).unwrap();
    for id in Id::ALL {
        if matches!(id, Id::OnnxRuntime | Id::Ffmpeg) {
            continue;
        }
        let found = manifest
            .models
            .iter()
            .filter(|(name, _)| name == id.as_str())
            .count();
        assert_eq!(found, 1, "{id:?} must be pinned exactly once");
        assert!(id.model().is_some());
        assert_eq!(id.download_bytes(), id.model().unwrap().size);
    }
    assert_eq!(manifest.onnxruntime.as_deref(), Some("1.32.0"));
    assert!(ORT_RELEASES.contains(&"1.32.0"));
}

#[test]
fn a_manifest_must_name_hugging_face_files_with_a_checksum() {
    assert!(manifest(GOOD).is_ok());
    let wrong_host = GOOD.replace("https://huggingface.co/", "https://example.com/");
    assert!(manifest(&wrong_host).is_err());
    let short_sum = GOOD.replace(&"0".repeat(64), "abc");
    assert!(manifest(&short_sum).is_err());
    assert!(manifest(&GOOD.replace("\"size\":10", "\"size\":0")).is_err());
    assert!(manifest(&GOOD.replace("abc1234", "../x")).is_err());
    assert!(manifest("not json").is_err());
    assert!(manifest("{}").is_err());
}

#[test]
fn a_check_offers_updates_only_for_installed_components_with_a_different_version() {
    let remote = manifest(GOOD).unwrap();
    let nothing_installed = compare(&remote, &|_| None);
    assert!(nothing_installed.models.is_empty() && nothing_installed.onnxruntime.is_none());
    let old = compare(&remote, &|id| match id {
        Id::RealCugan2x => Some("b680c4a".to_owned()),
        Id::OnnxRuntime => Some("1.31.1".to_owned()),
        _ => None,
    });
    assert_eq!(old.models.len(), 1);
    assert_eq!(old.models[0].1.version, "abc1234");
    assert_eq!(old.onnxruntime.as_deref(), Some("1.32.0"));
    let current = compare(&remote, &|id| match id {
        Id::RealCugan2x => Some("abc1234".to_owned()),
        Id::OnnxRuntime => Some("1.32.0".to_owned()),
        _ => None,
    });
    assert!(current.models.is_empty() && current.onnxruntime.is_none());
}

#[test]
fn a_runtime_release_the_engine_has_no_table_for_is_never_offered() {
    let remote = manifest(&GOOD.replace("1.32.0", "9.9.9")).unwrap();
    let found = compare(&remote, &|id| {
        (id == Id::OnnxRuntime).then(|| "1.31.1".to_owned())
    });
    assert!(found.onnxruntime.is_none());
    assert!(newer_release("1.32.0", "1.31.1") && newer_release("1.10.0", "1.9.9"));
    assert!(!newer_release("1.31.1", "1.31.1") && !newer_release("1.30.0", "1.31.1"));
}

#[test]
fn a_failed_lookup_is_reported_and_downloads_nothing() {
    let _turn = turn();
    let dir = TestDir::new(temp("lookup"));
    std::fs::create_dir_all(&dir.0).unwrap();
    check_with(|| Err(EngineError::new(ErrorCode::BackendFailed, "offline")));
    let status = status_json(&|_| None);
    assert_eq!(status["check"]["done"], true);
    assert_eq!(status["check"]["error"], "offline");
    assert_eq!(status["check"]["running"], false);
    assert!(
        status["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["update"].is_null())
    );
    assert_eq!(
        std::fs::read_dir(&dir.0).unwrap().count(),
        0,
        "nothing was written"
    );
}

#[test]
fn the_status_names_the_update_for_an_installed_component_only() {
    let _turn = turn();
    let dir = TestDir::new(temp("status"));
    let folder = dir.0.join(Id::RealEsrganX4.folder());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("model.onnx"), b"old").unwrap();
    check_with(|| Ok(GOOD.replace("realcugan_2x", "realesrgan_x4")));
    let status = status_json(&|_| None);
    let entry = |id: &str| {
        status["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(entry("realesrgan_x4")["update"]["version"], "abc1234");
    assert!(
        entry("birefnet_lite")["update"].is_null(),
        "not installed, so no Update"
    );
    assert!(
        entry("onnxruntime")["update"].is_null(),
        "runtime not installed here"
    );
}

// curl reads `file://` paths with a leading slash; the Windows form differs.
#[cfg(unix)]
#[test]
fn an_update_installs_beside_the_old_version_then_switches() {
    let _turn = turn();
    let dir = TestDir::new(temp("switch"));
    let old_folder = dir.0.join(Id::RealCugan2x.folder());
    std::fs::create_dir_all(&old_folder).unwrap();
    std::fs::write(old_folder.join("model.onnx"), b"old model").unwrap();
    save_choices(&Choices {
        accepted: [Id::RealCugan2x.as_str().to_owned()].into_iter().collect(),
        ..Choices::default()
    })
    .unwrap();
    let new_file = dir.0.join("new-source.onnx");
    std::fs::write(&new_file, b"new model bytes").unwrap();
    let url = format!("file://{}", new_file.display());
    *lock_found() = Some(Found {
        checked: true,
        models: vec![(
            "realcugan_2x".to_owned(),
            pin("feedbee", &url, b"new model bytes"),
        )],
        ..Found::default()
    });
    update(Id::RealCugan2x, &Install::default()).unwrap();
    assert_eq!(Id::RealCugan2x.version(), "feedbee");
    let now = installed(Id::RealCugan2x).unwrap();
    assert!(
        now.ends_with("realcugan-2x-conservative-feedbee/model.onnx"),
        "{now:?}"
    );
    assert_eq!(std::fs::read(&now).unwrap(), b"new model bytes");
    assert!(
        !old_folder.exists(),
        "the old version was removed after the switch"
    );
    assert!(status_json(&|_| None)["components"][4]["update"].is_null());
    // Removing it forgets the update, so a later Download is the build's pinned version.
    remove(Id::RealCugan2x).unwrap();
    assert_eq!(Id::RealCugan2x.version(), "b680c4a");
}

// curl reads `file://` paths with a leading slash; the Windows form differs.
#[cfg(unix)]
#[test]
fn an_update_with_a_wrong_checksum_leaves_the_old_version_working() {
    let _turn = turn();
    let dir = TestDir::new(temp("badsum"));
    let old_folder = dir.0.join(Id::RealCugan2x.folder());
    std::fs::create_dir_all(&old_folder).unwrap();
    std::fs::write(old_folder.join("model.onnx"), b"old model").unwrap();
    save_choices(&Choices {
        accepted: [Id::RealCugan2x.as_str().to_owned()].into_iter().collect(),
        ..Choices::default()
    })
    .unwrap();
    let new_file = dir.0.join("tampered.onnx");
    std::fs::write(&new_file, b"tampered").unwrap();
    let url = format!("file://{}", new_file.display());
    let mut wrong = pin("badbad1", &url, b"what was promised");
    wrong.size = 8;
    *lock_found() = Some(Found {
        checked: true,
        models: vec![("realcugan_2x".to_owned(), wrong)],
        ..Found::default()
    });
    let err = update(Id::RealCugan2x, &Install::default()).unwrap_err();
    assert!(err.message.contains("checksum"), "{}", err.message);
    assert_eq!(Id::RealCugan2x.version(), "b680c4a");
    assert!(
        installed(Id::RealCugan2x).is_some(),
        "old version still installed"
    );
    assert!(!dir.0.join("realcugan-2x-conservative-badbad1").exists());
}

#[test]
fn an_update_needs_an_installed_component_and_a_found_version() {
    let _turn = turn();
    let dir = TestDir::new(temp("refuse"));
    std::fs::create_dir_all(&dir.0).unwrap();
    let err = update(Id::RealCugan2x, &Install::default()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Usage);
    // Installed and accepted, but no check has found anything.
    let folder = dir.0.join(Id::RealCugan2x.folder());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("model.onnx"), b"x").unwrap();
    save_choices(&Choices {
        accepted: [Id::RealCugan2x.as_str().to_owned()].into_iter().collect(),
        ..Choices::default()
    })
    .unwrap();
    *lock_found() = None;
    assert!(update(Id::RealCugan2x, &Install::default()).is_err());
}

#[test]
fn the_runtime_updates_only_to_a_release_with_a_checksum_table() {
    assert!(install_ort("9.9.9", Path::new("/nonexistent"), &Install::default()).is_err());
    for version in ORT_RELEASES {
        assert!(ort_package(version).contains(version));
        assert!(ort_sizes(version, true) > 0, "{version}");
        let library = ort_library(version);
        if let Ok(library) = library {
            assert_eq!(library.sha256.len(), 64);
        }
    }
}

#[test]
fn vm_stat_output_gives_available_memory() {
    let sample = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                               10000.\nPages active:                             50000.\nPages inactive:                           20000.\nPages speculative:                         5000.\n";
    assert_eq!(parse_vm_stat(sample), Some(35_000 * 16384));
    assert_eq!(parse_vm_stat("nonsense"), None);
}

/// Downloads the real 1.32.0 library (about 13 MB of ranges from NuGet). Run by hand:
/// `cargo test -p bedabelizer-core --lib real_runtime_update -- --ignored`.
#[test]
#[ignore = "downloads from NuGet"]
fn real_runtime_update_installs_1_32_and_checks_its_checksum() {
    let _turn = turn();
    let dir = TestDir::new(temp("real-ort"));
    std::fs::create_dir_all(&dir.0).unwrap();
    install_version(Id::OnnxRuntime, "1.32.0", None, &Install::default()).unwrap();
    let library = dir
        .0
        .join("onnxruntime-1.32.0")
        .join(ort_library("1.32.0").unwrap().file);
    assert!(library.is_file());
    assert_eq!(
        std::fs::metadata(library).unwrap().len(),
        ort_library("1.32.0").unwrap().size
    );
}
