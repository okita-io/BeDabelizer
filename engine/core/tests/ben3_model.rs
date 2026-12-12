//! BEN3 as a downloadable mask model: its component entry, its licence text and its place
//! in the Model setting. The real model is exercised by the ignored-by-default test in
//! `ml.rs` (set `BEDABELIZER_TEST_MODELS` with the components installed).

use bedabelizer_core::builtin_registry;
use bedabelizer_core::components::{self, Id};

#[test]
fn ben3_is_a_component_with_both_licences_shown() {
    let id = Id::parse("ben3").unwrap();
    assert!(Id::ALL.contains(&id));
    let status = components::status_json(&|_| None);
    let entry = status["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "ben3")
        .expect("ben3 listed");
    let text = entry["license_text"].as_str().unwrap();
    assert!(text.contains("DINOv3 License"));
    assert!(text.contains("military"));
    assert!(text.contains("reverse engineer"));
    assert!(entry["license"].as_str().unwrap().contains("DINOv3"));
    // 431_727_379 bytes, the size of the pinned ben3.onnx.
    assert_eq!(entry["download_bytes"], 431_727_379_u64);
}

#[test]
fn the_model_setting_offers_ben3_and_auto_stays_the_default() {
    let registry = builtin_registry();
    for op in ["select_subject", "remove_background"] {
        let spec = registry.spec(op).unwrap();
        let text = format!("{spec:?}");
        assert!(text.contains("\"ben3\""), "{op} lacks ben3");
        assert!(text.contains("\"auto\""));
    }
}
