//! `examples/realcugan-2x.bdstack` checks clean when the restoration backend is ready and
//! shows the "needs image restoration" alert when it is not.

use bedabelizer_core::registry::Backends;
use bedabelizer_core::{Stack, builtin_registry};

fn example() -> Stack {
    let text = include_str!("../../../examples/realcugan-2x.bdstack");
    Stack::from_json(text).unwrap()
}

// Real-CUGAN is hidden (`SHOW_REALCUGAN`), so its model choice is not valid and the example
// cannot check clean. These tests run again when it is switched back on.
fn hidden() -> bool {
    !bedabelizer_core::components::SHOW_REALCUGAN
}

#[test]
fn the_example_has_no_alerts_when_the_backend_is_ready_and_the_model_is_listed() {
    if hidden() {
        return;
    }
    // `Backends` is what the engine found; the model check also needs the component, so
    // test the backend half here and the model half in `restoration_models.rs`.
    let alerts = example().alerts(
        &builtin_registry(),
        &Backends {
            onnx_restore: true,
            ..Backends::native_only()
        },
    );
    let text = format!("{alerts:?}");
    assert!(!text.contains("needs image restoration"), "{text}");
}

#[test]
fn the_example_says_what_to_download_when_nothing_is_installed() {
    if hidden() {
        return;
    }
    let alerts = example().alerts(&builtin_registry(), &Backends::native_only());
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(
        format!("{alerts:?}").contains(
            "Restore / upscale (AI) needs image restoration (download a model in Settings, Components)"
        ),
        "{alerts:?}"
    );
}
