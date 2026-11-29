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
//!
//! Text size, control size and holds come in the profile's later steps.

use mpfree_ui::touch::DRAG_AFTER;
use mpfree_ui::{Theme, Thresholds};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_setting_reads_back_from_its_key() {
        for c in Contrast::ALL {
            assert_eq!(Contrast::parse(c.key()), Some(c));
        }
        for d in DragAfter::ALL {
            assert_eq!(DragAfter::parse(&d.key()), Some(d));
        }
        assert_eq!(Contrast::parse("loud"), None);
        assert_eq!(DragAfter::parse("16"), None);
    }

    #[test]
    fn the_defaults_change_nothing() {
        let t = Theme::dark();
        assert_eq!(Contrast::default().apply(t.clone()), t);
        assert_eq!(DragAfter::default().thresholds(), Thresholds::STANDARD);
        assert_eq!(DragAfter::Far.thresholds().pickup, 28);
    }
}
