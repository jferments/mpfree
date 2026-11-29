//! The layout's sizes: the text sizes, the space between panels and
//! inside them, and the faces text is drawn in. They are the same in
//! every theme (owner, 22 Nov 2026: no theme may break a layout), so a
//! theme file can't set them; the [layout spec] owns them. A theme still
//! carries them ([`crate::Theme::size_body`] and the rest) so drawing code
//! reads every measure from one place, always these.
//!
//! [layout spec]: ../../../docs/dev/design/layout-spec.md

use crate::text::FontId;
use std::cell::Cell;

/// Space between panels and around the page.
pub const GAP: i32 = 12;
/// Space inside a panel, from its edge to its content.
pub const PAD: i32 = 14;
/// The wordmark's size.
pub const SIZE_BRAND: f32 = 28.0;
/// A panel's title.
pub const SIZE_TITLE: f32 = 19.0;
/// Body text and button labels.
pub const SIZE_BODY: f32 = 17.0;
/// Small text: values, notes, hints.
pub const SIZE_SMALL: f32 = 14.0;
/// The smallest size for text anyone needs to read: nothing on Play, Mix,
/// the Sequencer, the Looper or Arrange is drawn smaller (the touch
/// design's 14 px floor, layout spec 1a), and the app's text size check
/// (`mpfree-app/tests/text_sizes.rs`) lets no screen gain text under it.
pub const SIZE_FLOOR: f32 = 14.0;
/// Numbers and code in the mono face.
pub const SIZE_MONO: f32 = 14.0;
/// The face drawn wherever a widget asks for the regular face.
pub const FACE_BODY: FontId = FontId::Sans;
/// The face drawn wherever a widget asks for the bold face.
pub const FACE_TITLE: FontId = FontId::Bold;

/// What a run of text is for, so the text size in Prefs (Touch and text)
/// can scale each kind its own way (the touch design set's tab 6). A
/// screen asks [`crate::Theme::sized`] for a role's size with the size it
/// draws today, which Compact keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRole {
    /// Units, scale marks, "of 4", a line under a name.
    Annotation,
    /// Numbers and settings on controls.
    Value,
    /// Button and chip labels.
    Label,
    /// Sentences and list rows.
    Body,
    /// Track, clip, loop and sound names.
    Name,
    /// Panel titles.
    Title,
    /// What is happening now: STOPPED, REC, a countdown's word.
    Live,
    /// Tempo, the position, countdowns.
    Critical,
}

impl TextRole {
    pub const ALL: [TextRole; 8] = [
        TextRole::Annotation,
        TextRole::Value,
        TextRole::Label,
        TextRole::Body,
        TextRole::Name,
        TextRole::Title,
        TextRole::Live,
        TextRole::Critical,
    ];
}

/// Prefs' Text size (Touch and text), kept on the MPC, never in a theme
/// or a project. Compact is the screens as they are; a bigger size gives
/// each [`TextRole`] the size in the touch design set's table, and a
/// screen that follows it lays itself out for that size (layout spec 1a,
/// Profiles): a screen not redone yet keeps its sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextSize {
    #[default]
    Compact,
    Standard,
    Large,
}

impl TextSize {
    /// `role`'s size at this text size: `None` at Compact, where each
    /// screen keeps the size it draws today.
    pub fn px(self, role: TextRole) -> Option<f32> {
        use TextRole::*;
        let (standard, large) = match role {
            Annotation => (16.0, 20.0),
            Value => (20.0, 24.0),
            Label => (20.0, 24.0),
            Body => (20.0, 24.0),
            Name => (20.0, 26.0),
            Title => (24.0, 30.0),
            Live => (28.0, 36.0),
            Critical => (36.0, 48.0),
        };
        match self {
            TextSize::Compact => None,
            TextSize::Standard => Some(standard),
            TextSize::Large => Some(large),
        }
    }

    /// Bigger than the screens as they are.
    pub fn bigger(self) -> bool {
        self != TextSize::Compact
    }

    /// The text size the screen on this thread draws at: its theme's
    /// ([`crate::Ui::set_theme`] sets it), for layout code with no theme at
    /// hand (where a button sits, as tapped and as drawn).
    pub fn now() -> TextSize {
        NOW.with(Cell::get)
    }

    /// Sets [`TextSize::now`] for this thread.
    pub fn set(s: TextSize) {
        NOW.with(|n| n.set(s));
    }
}

thread_local! {
    static NOW: Cell<TextSize> = const { Cell::new(TextSize::Compact) };
}

/// The theme file keys these replaced: a line setting one is ignored,
/// with a note ([`crate::theme::ProblemKind::Ignored`]).
pub const RETIRED_KEYS: [&str; 9] = [
    "gap",
    "pad",
    "size_brand",
    "size_title",
    "size_body",
    "size_small",
    "size_mono",
    "face_body",
    "face_title",
];

/// Prefs' Control size (Touch and text), kept on the MPC, never in a
/// theme or a project (the touch design set's tab 6; layout spec 1a's
/// "Large profile" class). Standard is the screens as they are; at Large a
/// screen laid out for it gives its discrete controls [`LARGE_CONTROL`]
/// and shows fewer a page (six Perform strips, not eight). A screen not
/// redone yet keeps its sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ControlSize {
    #[default]
    Standard,
    Large,
}

/// A discrete control's least size at Large (layout spec 1a: 104 px, 12.3
/// mm).
pub const LARGE_CONTROL: i32 = 104;

impl ControlSize {
    pub fn large(self) -> bool {
        self == ControlSize::Large
    }

    /// The control size the screen on this thread draws at: its theme's
    /// ([`crate::Ui::set_theme`] sets it), for layout code with no theme at
    /// hand (where a button sits, as tapped and as drawn).
    pub fn now() -> ControlSize {
        CONTROLS_NOW.with(Cell::get)
    }

    /// Sets [`ControlSize::now`] for this thread.
    pub fn set(s: ControlSize) {
        CONTROLS_NOW.with(|n| n.set(s));
    }
}

thread_local! {
    static CONTROLS_NOW: Cell<ControlSize> = const { Cell::new(ControlSize::Standard) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compact is today's screens; each bigger size gives every role at
    /// least the floor and grows from Standard to Large.
    #[test]
    fn a_bigger_text_size_grows_every_role_and_compact_keeps_todays() {
        for role in TextRole::ALL {
            assert_eq!(TextSize::Compact.px(role), None);
            let s = TextSize::Standard.px(role).unwrap();
            let l = TextSize::Large.px(role).unwrap();
            assert!(s >= SIZE_FLOOR + 2.0, "{role:?}");
            assert!(l > s, "{role:?}");
        }
        assert_eq!(TextSize::Standard.px(TextRole::Name), Some(20.0));
        assert_eq!(TextSize::Large.px(TextRole::Critical), Some(48.0));
    }
}
