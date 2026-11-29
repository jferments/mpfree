//! What the screen tests share.

/// The performance pages, redone for touch (A9): a sample page named one of
/// these, or starting with one and a dash, is held to the touch design's
/// floors (layout spec 1a): no text under 14 px (tests/text_sizes.rs) and
/// every word at 4.5:1 (tests/theme_contrast.rs).
pub const DONE: &[&str] = &["play", "sequencer", "looper", "arrange", "clips", "mixer"];

/// Whether `page` is one of [`DONE`]'s.
pub fn done(page: &str) -> bool {
    DONE.iter().any(|d| {
        page == *d
            || page
                .strip_prefix(d)
                .is_some_and(|rest| rest.starts_with('-'))
    })
}

#[test]
fn the_done_pages_are_named_by_their_screen() {
    assert!(done("play"));
    assert!(done("play-loops"));
    assert!(done("clips-scene-card"));
    assert!(done("mixer-perform"));
    assert!(!done("playlist"));
    assert!(!done("sample-chop"));
    assert!(!done("synth"));
}
