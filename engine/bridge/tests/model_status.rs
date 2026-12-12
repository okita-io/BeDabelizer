//! `model_status` answers at once, without the session, and is empty when the model is idle.

use serde_json::Value;

#[test]
fn model_status_is_null_when_the_model_is_idle() {
    let reply: Value =
        serde_json::from_str(&bedabelizer_bridge::call(r#"{"op":"model_status"}"#)).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply["model"].is_null(), "{reply}");
}

#[test]
fn model_status_does_not_move_the_revision() {
    let rev = |reply: &str| -> u64 {
        let reply: Value = serde_json::from_str(reply).unwrap();
        reply["rev"].as_u64().unwrap_or(0)
    };
    let before = rev(&bedabelizer_bridge::call(r#"{"op":"state"}"#));
    bedabelizer_bridge::call(r#"{"op":"model_status"}"#);
    let after = rev(&bedabelizer_bridge::call(r#"{"op":"state"}"#));
    assert_eq!(before, after);
}
