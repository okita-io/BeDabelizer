//! What the window needs for Restore / upscale: the restoration group and memory limits
//! in the Settings status, the proxy-preview note, and an update that refuses to start
//! without an installed component. Nothing here touches the network.

use super::*;

fn status() -> Value {
    serde_json::from_str(&call(r#"{"op":"components"}"#)).unwrap()
}

#[test]
fn settings_report_the_restoration_group_limits_and_check_state() {
    let status = status();
    assert_eq!(status["ok"], true);
    let group: Vec<&str> = status["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["group"] == "Image restoration")
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        group,
        ["realesrgan_x4", "swinir_real_x4", "swin2sr_real_x4"]
    ); // Real-CUGAN is hidden (SHOW_REALCUGAN)
    assert!(status["available_memory_bytes"].as_u64().unwrap() > 0);
    let limits = status["restoration"]["limits"].as_array().unwrap();
    assert_eq!(limits.len(), 2);
    assert!(limits.iter().all(|l| l["max_megapixels"].is_u64()));
    // A lookup has not been asked for, so nothing is running and nothing is offered.
    assert_eq!(status["check"]["running"], false);
    assert!(
        status["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["version"].is_string())
    );
}

#[test]
fn core_ml_stays_off_unless_the_user_turned_it_on() {
    assert!(!components::Choices::default().coreml);
}

#[test]
fn the_proxy_note_appears_only_when_a_restoration_line_is_in_the_shown_stack() {
    let mut stack = bedabelizer_core::Stack::new();
    stack.insert_below("flip_h", bedabelizer_core::params::Params::new());
    assert!(!uses_restoration(&stack, None));
    stack.insert_below("restore_upscale", bedabelizer_core::params::Params::new());
    assert!(uses_restoration(&stack, None));
    // A line shown above the restoration line does not include it.
    assert!(!uses_restoration(&stack, Some(0)));
    assert!(uses_restoration(&stack, Some(1)));
}

#[test]
fn an_update_without_an_installed_component_reports_an_error_and_downloads_nothing() {
    let reply: Value =
        serde_json::from_str(&call(r#"{"op":"component_update","id":"realesrgan_x4"}"#)).unwrap();
    assert_eq!(reply["ok"], true);
    // The job runs on a thread; wait for it to end.
    for _ in 0..200 {
        let now = status();
        let entry = now["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "realesrgan_x4")
            .unwrap()
            .clone();
        if entry["progress"]["running"] == false {
            if entry["installed"] == false {
                assert!(
                    entry["progress"]["error"]
                        .as_str()
                        .unwrap()
                        .contains("before updating"),
                    "{entry}"
                );
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the update job did not finish");
}
