//! The case rule of `Skip if name matches`: ignored where the file system ignores it, and
//! counted everywhere else.

use crate::flow::name_matches;

#[test]
fn a_pattern_in_the_same_case_matches_on_every_platform() {
    assert!(name_matches("Photo.*", "Photo.PNG"));
    assert!(name_matches("*.PNG", "Photo.PNG"));
    assert!(!name_matches("Photo.*", "Other.PNG"));
}

#[test]
fn the_case_is_ignored_only_where_the_file_system_ignores_it() {
    let folds = cfg!(any(target_os = "macos", target_os = "windows"));
    assert_eq!(name_matches("photo.*", "Photo.PNG"), folds);
    assert_eq!(name_matches("*.png", "Photo.PNG"), folds);
}
