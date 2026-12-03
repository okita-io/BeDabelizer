//! The `\\?\` prefix Windows adds to a canonical path is taken off the paths the window
//! sees. The text rule runs on every platform; only Windows applies it.

use crate::batch::strip_verbatim;

#[test]
fn a_drive_path_loses_the_prefix() {
    assert_eq!(
        strip_verbatim(r"\\?\C:\Users\me\a.png").as_deref(),
        Some(r"C:\Users\me\a.png")
    );
    assert_eq!(strip_verbatim(r"\\?\d:\x").as_deref(), Some(r"d:\x"));
}

#[test]
fn a_network_path_keeps_its_two_leading_slashes() {
    assert_eq!(
        strip_verbatim(r"\\?\UNC\host\share\a.png").as_deref(),
        Some(r"\\host\share\a.png")
    );
}

#[test]
fn other_paths_are_left_alone() {
    assert_eq!(strip_verbatim(r"C:\Users\me"), None);
    assert_eq!(strip_verbatim("/home/me/a.png"), None);
    assert_eq!(strip_verbatim(r"\\?\Volume{1234}\a"), None);
    assert_eq!(strip_verbatim(r"\\?\"), None);
}
