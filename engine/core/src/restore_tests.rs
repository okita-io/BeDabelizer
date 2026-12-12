//! The restoration operation without a model: which model runs, how alpha is carried,
//! and what the alerts say. Real models are tested in `tests/restoration_models.rs`.

use super::*;

fn only(ids: &'static [Id]) -> impl Fn(Id) -> bool {
    move |id| ids.contains(&id)
}

#[test]
fn auto_prefers_real_esrgan_for_4x_and_real_cugan_for_2x() {
    let all = only(&[Id::RealEsrganX4, Id::RealCugan2x, Id::RealCugan4x]);
    assert_eq!(
        choose(&MODELS, "auto", 4, &all).unwrap().id,
        Id::RealEsrganX4
    );
    assert_eq!(
        choose(&MODELS, "auto", 2, &all).unwrap().id,
        Id::RealCugan2x
    );
    let cugan = only(&[Id::RealCugan4x]);
    assert_eq!(
        choose(&MODELS, "auto", 4, &cugan).unwrap().id,
        Id::RealCugan4x
    );
}

#[test]
fn auto_never_picks_a_restricted_model() {
    let mut fake = MODELS;
    fake[0].restricted = true;
    let all = only(&[Id::RealEsrganX4, Id::RealCugan4x]);
    assert_eq!(choose(&fake, "auto", 4, &all).unwrap().id, Id::RealCugan4x);
    // Only the restricted one is installed: Auto refuses; naming it still works.
    let esrgan = only(&[Id::RealEsrganX4]);
    let (code, _) = choose(&fake, "auto", 4, &esrgan).unwrap_err();
    assert_eq!(code, ErrorCode::BackendMissing);
    assert_eq!(
        choose(&fake, "realesrgan", 4, &esrgan).unwrap().id,
        Id::RealEsrganX4
    );
}

#[test]
fn a_named_model_that_is_missing_or_lacks_the_scale_says_so() {
    let (code, text) = choose(&MODELS, "realcugan", 2, &only(&[Id::RealCugan4x])).unwrap_err();
    assert_eq!(code, ErrorCode::BackendMissing);
    assert!(text.contains("Real-CUGAN 2x"), "{text}");
    let (code, text) = choose(&MODELS, "realesrgan", 2, &only(&[Id::RealEsrganX4])).unwrap_err();
    assert_eq!(code, ErrorCode::ParamInvalid);
    assert!(
        text.contains("does not do 2x") && text.contains("4x"),
        "{text}"
    );
    let (_, text) = choose(&MODELS, "auto", 2, &only(&[Id::RealEsrganX4])).unwrap_err();
    assert!(text.contains("2x"), "{text}");
}

#[test]
fn colour_under_transparent_pixels_does_not_reach_the_edge() {
    // Left pixel: opaque red. Middle: transparent with garbage green. Right: transparent blue.
    let rgba = [255, 0, 0, 255, 0, 255, 0, 0, 0, 0, 255, 0];
    let (rgb, alpha) = split_alpha(&rgba, 3, 1);
    assert_eq!(alpha.unwrap(), [255, 0, 0]);
    assert_eq!(rgb, [255, 0, 0, 255, 0, 0, 255, 0, 0]);
    let opaque = [1, 2, 3, 255, 4, 5, 6, 255];
    assert_eq!(split_alpha(&opaque, 2, 1), (vec![1, 2, 3, 4, 5, 6], None));
}

#[test]
fn alpha_is_resized_not_restored() {
    // 2x1 picture, alpha 0 then 255, scaled 2x: the alpha ramps, colour is the model's.
    let big = vec![9u8; 4 * 2 * 3];
    let out = join_alpha(&big, Some(vec![0, 255]), 2, 1, 2);
    assert_eq!(out.len(), 4 * 2 * 4);
    assert_eq!(&out[0..4], [9, 9, 9, 0]);
    let alphas: Vec<u8> = out.chunks_exact(4).take(4).map(|p| p[3]).collect();
    assert!(alphas[0] <= alphas[1] && alphas[1] <= alphas[2] && alphas[2] <= alphas[3]);
    assert_eq!(alphas[3], 255);
    let opaque = join_alpha(&big, None, 2, 1, 2);
    assert!(opaque.chunks_exact(4).all(|p| p[3] == 255));
}

#[test]
fn a_proxy_preview_is_a_plain_resize_with_the_right_size() {
    let mut image = Image::from_rgba8(3, 2, vec![200; 24]).unwrap();
    plain_resize(&mut image, 4).unwrap();
    assert_eq!((image.width(), image.height()), (12, 8));
}

#[test]
fn the_restoration_descriptors_match_the_pinned_models() {
    for model in MODELS {
        assert!(model.id.is_restoration());
        assert!(model.overlap >= 16, "{}", model.name);
    }
    let cugan: Vec<_> = MODELS.iter().filter(|m| m.family == "realcugan").collect();
    assert!(cugan.iter().all(|m| m.strength_input && m.output_u8));
    assert!(cugan.iter().all(|m| m.overlap >= 18));
}
