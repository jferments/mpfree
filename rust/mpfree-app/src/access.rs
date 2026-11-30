//! Prefs › Touch and text: the profile (layout spec 1a, "Profiles"; the
//! touch design set, tab 6; touch A10). Settings for the player, not the
//! music: kept on this MPC, the same in every project, and separate from
//! the themes and from Make and Perform.
//!
//! - **Contrast**: the theme's own, or **High**: every word at 7:1 and
//!   control edges at 4.5:1 over any theme ([`mpfree_ui::Theme::high_contrast`]).
//! - **A drag starts after**: 12 px (today), 20 or 28: how far a finger
//!   may move before a tap becomes a drag, a clip or block lifts, or a
//!   held row lets go ([`mpfree_ui::Thresholds::drag_after`]). Faders,
//!   knobs and the XY pad still follow the finger from where it lands.
//! - **Perform's holds**: Perform's guarded buttons (Delete, Clear,
//!   Erase, Remove, a layer's × and ½, and an empty clip cell that makes a
//!   clip) act after a half-second hold; **Hold or tap twice** lets a second tap
//!   on the same button within [`TAP_AGAIN_S`] do it too (touch A10, step
//!   2). Only there: everywhere else a tap already does something of its
//!   own (a step goes in, the BPM taps the tempo, a row's number launches
//!   its scene), so two taps can't stand in for a hold.
//!
//! - **Text size**: **Compact**, the screens as they are, or
//!   **Standard**: names, labels and values at 20 px, titles at 24, what
//!   is happening at 28 and the tempo and position at 36
//!   ([`mpfree_ui::TextSize`]). A screen laid out for it follows (Play so
//!   far); the others keep their sizes until they are redone. Large comes
//!   later.
//!
//! - **Control size**: **Standard**, the screens as they are, or
//!   **Large**: on a screen laid out for it, its buttons at
//!   [`mpfree_ui::sizes::LARGE_CONTROL`] or more and fewer a page (the
//!   Perform mixer's strips and the Perform clip grid's tracks six a
//!   page, not eight)
//!   ([`mpfree_ui::ControlSize`]).
//!
//! - **Presets** ([`Preset`]): **Standard**, **Large** and **Stage** each
//!   set the five settings above at once; the button lit is the one they
//!   match, and none is lit once one of them is changed on its own. A
//!   preset never changes the theme.

use mpfree_ui::touch::DRAG_AFTER;
use mpfree_ui::{ControlSize, TextSize, Theme, Thresholds};

/// The control sizes Prefs offers.
pub const CONTROL_SIZES: [ControlSize; 2] = [ControlSize::Standard, ControlSize::Large];

/// A control size's name in Prefs.
pub fn controls_name(c: ControlSize) -> &'static str {
    match c {
        ControlSize::Standard => "Standard",
        ControlSize::Large => "Large",
    }
}

/// The line under its button in Prefs.
pub fn controls_line(c: ControlSize) -> &'static str {
    match c {
        ControlSize::Standard => "as before",
        ControlSize::Large => "bigger, fewer a page",
    }
}

/// As the settings file keeps it.
pub fn controls_key(c: ControlSize) -> &'static str {
    match c {
        ControlSize::Standard => "standard",
        ControlSize::Large => "large",
    }
}

/// A kept control size.
pub fn parse_controls(v: &str) -> Option<ControlSize> {
    CONTROL_SIZES
        .into_iter()
        .find(|&c| controls_key(c) == v.trim())
}

/// `t` at the control size `c`.
pub fn at_controls(mut t: Theme, c: ControlSize) -> Theme {
    t.control_size = c;
    t
}

/// The text sizes Prefs offers so far: Large comes when its screens are
/// laid out (touch A10).
pub const TEXT_SIZES: [TextSize; 2] = [TextSize::Compact, TextSize::Standard];

/// A text size's name in Prefs.
pub fn size_name(s: TextSize) -> &'static str {
    match s {
        TextSize::Compact => "Compact",
        TextSize::Standard => "Standard",
        TextSize::Large => "Large",
    }
}

/// The line under its button in Prefs.
pub fn size_line(s: TextSize) -> &'static str {
    match s {
        TextSize::Compact => "as before",
        TextSize::Standard => "names at 20 px",
        TextSize::Large => "names at 26 px",
    }
}

/// As the settings file keeps it.
pub fn size_key(s: TextSize) -> &'static str {
    match s {
        TextSize::Compact => "compact",
        TextSize::Standard => "standard",
        TextSize::Large => "large",
    }
}

/// A kept text size, of those Prefs offers.
pub fn parse_size(v: &str) -> Option<TextSize> {
    TEXT_SIZES.into_iter().find(|&s| size_key(s) == v.trim())
}

/// `t` at the text size `s`.
pub fn at_size(mut t: Theme, s: TextSize) -> Theme {
    t.text_size = s;
    t
}

/// How soon a second tap must follow the first on a guarded button, at
/// Hold or tap twice, in seconds.
pub const TAP_AGAIN_S: f32 = 1.0;

/// How Perform's guarded buttons take a deliberate press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holds {
    /// Held half a second, as before.
    #[default]
    Hold,
    /// Held, or tapped twice within a second.
    TapTwice,
}

impl Holds {
    pub const ALL: [Holds; 2] = [Holds::Hold, Holds::TapTwice];

    pub fn name(self) -> &'static str {
        ["Hold", "Hold or tap twice"][self as usize]
    }

    /// The line under its button in Prefs.
    pub fn line(self) -> &'static str {
        ["half a second", "within a second"][self as usize]
    }

    pub fn key(self) -> &'static str {
        ["hold", "tap-twice"][self as usize]
    }

    pub fn parse(v: &str) -> Option<Holds> {
        Holds::ALL.into_iter().find(|h| h.key() == v.trim())
    }
}

/// How strong the words and edges are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Contrast {
    /// The theme's own colours.
    #[default]
    Theme,
    /// Every word at 7:1, control edges at 4.5:1.
    High,
}

impl Contrast {
    pub const ALL: [Contrast; 2] = [Contrast::Theme, Contrast::High];

    pub fn name(self) -> &'static str {
        ["Theme's own", "High"][self as usize]
    }

    /// The line under its button in Prefs.
    pub fn line(self) -> &'static str {
        ["as it was made", "words at 7:1"][self as usize]
    }

    pub fn key(self) -> &'static str {
        ["theme", "high"][self as usize]
    }

    pub fn parse(v: &str) -> Option<Contrast> {
        Contrast::ALL.into_iter().find(|c| c.key() == v.trim())
    }

    /// `t` as this contrast draws it.
    pub fn apply(self, t: Theme) -> Theme {
        match self {
            Contrast::Theme => t,
            Contrast::High => t.high_contrast(),
        }
    }
}

/// How far a finger moves before a touch is a drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragAfter {
    /// 12 px (1.4 mm), as before.
    #[default]
    Near,
    /// 20 px (2.4 mm).
    Mid,
    /// 28 px (3.3 mm).
    Far,
}

impl DragAfter {
    pub const ALL: [DragAfter; 3] = [DragAfter::Near, DragAfter::Mid, DragAfter::Far];

    /// The distance, in pixels.
    pub fn px(self) -> i32 {
        DRAG_AFTER[self as usize]
    }

    pub fn name(self) -> String {
        format!("{} px", self.px())
    }

    /// The line under its button in Prefs.
    pub fn line(self) -> &'static str {
        ["as before", "a steadier tap", "a shaky finger"][self as usize]
    }

    /// As the settings file keeps it: the pixels.
    pub fn key(self) -> String {
        self.px().to_string()
    }

    pub fn parse(v: &str) -> Option<DragAfter> {
        DragAfter::ALL
            .into_iter()
            .find(|d| d.px().to_string() == v.trim())
    }

    /// The touch thresholds it sets.
    pub fn thresholds(self) -> Thresholds {
        Thresholds::drag_after(self.px())
    }
}

/// A preset on Prefs › Touch and text (layout spec 1a, "Profiles"): the
/// five settings set at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// Words at 20 px; everything else as before.
    Standard,
    /// Standard's words, Large controls, a drag after 20 px and holds
    /// that take two taps too.
    Large,
    /// Large, with every word at 7:1 (High contrast), for dark stages and
    /// bright sun.
    Stage,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Standard, Preset::Large, Preset::Stage];

    pub fn name(self) -> &'static str {
        ["Standard", "Large", "Stage"][self as usize]
    }

    /// What it is for, in a line.
    pub fn line(self) -> &'static str {
        [
            "Bigger words; the rest as before.",
            "Bigger buttons and steadier taps, for a finger that shakes.",
            "Large, with every word at 7:1, for dark stages and bright sun.",
        ][self as usize]
    }

    /// Its tile's words in Prefs: what it is for, then each setting it
    /// sets, a line each.
    pub fn what(self) -> String {
        let (text, contrast, controls, drag, holds) = self.values();
        format!(
            "{}\n\nText size: {}\nContrast: {}\nControl size: {}\nA drag starts after: {}\nPerform's holds: {}",
            self.line(),
            size_name(text),
            contrast.name(),
            controls_name(controls),
            drag.name(),
            holds.name(),
        )
    }

    /// The five settings it sets: Text size, Contrast, Control size, A
    /// drag starts after, and Perform's holds. Large text isn't laid out
    /// yet, so Large and Stage keep Standard's words for now.
    pub fn values(self) -> (TextSize, Contrast, ControlSize, DragAfter, Holds) {
        match self {
            Preset::Standard => (
                TextSize::Standard,
                Contrast::Theme,
                ControlSize::Standard,
                DragAfter::Near,
                Holds::Hold,
            ),
            Preset::Large => (
                TextSize::Standard,
                Contrast::Theme,
                ControlSize::Large,
                DragAfter::Mid,
                Holds::TapTwice,
            ),
            Preset::Stage => (
                TextSize::Standard,
                Contrast::High,
                ControlSize::Large,
                DragAfter::Mid,
                Holds::TapTwice,
            ),
        }
    }

    /// The preset `s` matches, if any.
    pub fn of(s: &crate::app::Settings) -> Option<Preset> {
        let now = (
            s.text_size,
            s.contrast,
            s.control_size,
            s.drag_after,
            s.holds,
        );
        Preset::ALL.into_iter().find(|p| p.values() == now)
    }

    /// Sets the five settings in `s`, and nothing else.
    pub fn apply(self, s: &mut crate::app::Settings) {
        (
            s.text_size,
            s.contrast,
            s.control_size,
            s.drag_after,
            s.holds,
        ) = self.values();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each preset sets the five settings and reads back as itself; the
    /// defaults (Compact words) match none, and one setting changed on
    /// its own leaves none lit. The theme stays.
    #[test]
    fn a_preset_sets_the_five_and_reads_back() {
        let mut s = crate::app::Settings::default();
        assert_eq!(Preset::of(&s), None, "as before: none");
        let theme = s.theme.clone();
        for p in Preset::ALL {
            p.apply(&mut s);
            assert_eq!(Preset::of(&s), Some(p));
            assert_eq!(s.theme, theme);
        }
        assert_eq!(s.contrast, Contrast::High);
        assert_eq!(s.control_size, ControlSize::Large);
        s.drag_after = DragAfter::Far;
        assert_eq!(Preset::of(&s), None);
        Preset::Standard.apply(&mut s);
        assert_eq!(
            (
                s.text_size,
                s.contrast,
                s.control_size,
                s.drag_after,
                s.holds
            ),
            (
                TextSize::Standard,
                Contrast::Theme,
                ControlSize::Standard,
                DragAfter::Near,
                Holds::Hold
            )
        );
    }

    #[test]
    fn each_setting_reads_back_from_its_key() {
        for c in Contrast::ALL {
            assert_eq!(Contrast::parse(c.key()), Some(c));
        }
        for d in DragAfter::ALL {
            assert_eq!(DragAfter::parse(&d.key()), Some(d));
        }
        for h in Holds::ALL {
            assert_eq!(Holds::parse(h.key()), Some(h));
        }
        for s in TEXT_SIZES {
            assert_eq!(parse_size(size_key(s)), Some(s));
        }
        // Not offered yet: its screens aren't laid out.
        assert_eq!(parse_size("large"), None);
        assert_eq!(Contrast::parse("loud"), None);
        assert_eq!(DragAfter::parse("16"), None);
    }

    #[test]
    fn the_defaults_change_nothing() {
        let t = Theme::dark();
        assert_eq!(Contrast::default().apply(t.clone()), t);
        assert_eq!(at_size(t.clone(), TextSize::default()), t);
        assert_eq!(DragAfter::default().thresholds(), Thresholds::STANDARD);
        assert_eq!(DragAfter::Far.thresholds().pickup, 28);
    }
}
