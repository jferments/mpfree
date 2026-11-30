//! Every colour, size, spacing and effect in one place.
//!
//! A [`Theme`] is a set of design tokens. Widgets ask for what a colour
//! *means* (`surface`, `accent`, `text_dim`), never for a hex value, so a
//! new theme changes the whole UI without touching a widget. The effects
//! (corner shape, glow, backdrop pattern, which face the text uses) are
//! applied underneath the widgets by [`crate::style::Styled`], so widgets do
//! not need to know about them either.
//!
//! Built in: `default` (the original dark studio look), `console` (green on
//! black, glowing mono text), `synthwave` (80s neon on a purple grid) and
//! `spaceship` (black, white and purple, cut corners). Users write their own
//! as a small text file that starts from any of them; see [`Theme::parse`].

use crate::color::Color;
use crate::roles::{hex, over, ColorKey, Expr, Mode, Role, ROLES, ROLE_COUNT};
use crate::sizes;
use crate::text::FontId;
use std::collections::HashMap;

/// What a piece of text or a status means; the theme picks its colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Normal,
    Dim,
    Accent,
    /// The theme's second accent (the Perform chip, sequencer S4).
    Accent2,
    Good,
    Warn,
    Bad,
}

/// The shape of panels, pads and buttons (anything drawn as a rounded box).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corners {
    /// Round, with the theme's radius.
    Round,
    /// 45-degree cut corners, as long as the radius. Pills and circles
    /// (a radius of half the box or more) stay round.
    Chamfer,
    /// Square.
    Square,
}

/// What is drawn wherever the background shows (around and between panels,
/// and through translucent panels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    /// `bg` everywhere.
    Solid,
    /// From `bg` at the top of the screen to `backdrop_to` at the bottom.
    Gradient,
    /// The gradient with lines of `backdrop_line` every `backdrop_step` pixels.
    Grid,
    /// The gradient with a dot of `backdrop_line` every `backdrop_step` pixels.
    Dots,
    /// The gradient with every `backdrop_step`-th row in `backdrop_line`,
    /// like a CRT.
    Scanlines,
}

/// Which startup screen goes with the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Startup {
    /// The spiral galaxy (mpfree-splash).
    Galaxy,
    /// A swirl of green characters that settles into the name.
    Console,
    /// A striped sun over rolling neon hills, the name slashed across it.
    /// The default theme's startup screen (Jay, 2026-11-11, for round 8).
    Synthwave,
    /// A purple galaxy seen from a ship's bridge while its controls boot.
    Spaceship,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Shown in the theme picker.
    pub name: String,
    /// Behind everything.
    pub bg: Color,
    /// Panels and cards. May be translucent to let the backdrop through.
    pub surface: Color,
    /// Selected rows, active tabs, pressed controls.
    pub raised: Color,
    pub outline: Color,
    pub text: Color,
    pub text_dim: Color,
    pub text_faint: Color,
    pub accent: Color,
    /// A second accent for highlights that must differ from `accent`.
    pub accent2: Color,
    /// Text drawn on an `accent` fill.
    pub on_accent: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
    /// Colours for tracks, synth layers, series in a graph, in order.
    pub track: [Color; 8],
    /// Corner radius of panels; controls use a little less.
    pub radius: i32,
    /// Space between panels and around the page: [`sizes::GAP`] in every
    /// theme (sizes, spacing and faces are the layout's, not a theme's).
    pub gap: i32,
    /// Space inside a panel, from its edge to its content: [`sizes::PAD`].
    pub pad: i32,
    /// [`sizes::SIZE_BRAND`].
    pub size_brand: f32,
    /// [`sizes::SIZE_TITLE`].
    pub size_title: f32,
    /// [`sizes::SIZE_BODY`].
    pub size_body: f32,
    /// [`sizes::SIZE_SMALL`].
    pub size_small: f32,
    /// [`sizes::SIZE_MONO`].
    pub size_mono: f32,
    pub corners: Corners,
    /// Glow around outlines, 0 (none) to 255.
    pub glow: u8,
    /// Glow around text, 0 (none) to 255.
    pub text_glow: u8,
    pub backdrop: Backdrop,
    pub backdrop_to: Color,
    pub backdrop_line: Color,
    pub backdrop_step: i32,
    /// The face drawn wherever a widget asks for the regular face:
    /// [`sizes::FACE_BODY`] in every theme.
    pub face_body: FontId,
    /// The face drawn wherever a widget asks for the bold face:
    /// [`sizes::FACE_TITLE`].
    pub face_title: FontId,
    pub startup: Startup,
    /// How far colours that come from content (kit and pad colours) are
    /// pulled towards `accent` on screen, 0 (as they are) to 255. The pads'
    /// own lights are not changed.
    pub tint: u8,
    /// Light or dark, for `light_dark()` rules ([`Mode::Auto`] works it
    /// out from `bg` and `text`).
    pub mode: Mode,
    /// The contrast every word reaches through [`Theme::readable`] and
    /// [`Theme::ink_on`]: [`WORDS`] (4.5:1), or [`HIGH_WORDS`] (7:1) under
    /// Prefs' High contrast ([`Theme::high_contrast`]). Not a theme file
    /// key: a theme can't lower it.
    pub words: f32,
    /// Prefs' Text size ([`sizes::TextSize`]): Compact, the screens as
    /// they are, in every theme as built. Not a theme file key: a theme
    /// can't change a size (layout spec 1a).
    pub text_size: sizes::TextSize,
    /// Prefs' Control size ([`sizes::ControlSize`]): Standard, the screens
    /// as they are. Not a theme file key, as `text_size`.
    pub control_size: sizes::ControlSize,
    /// Each role's colour, worked out from `sources` ([`Theme::role`]).
    pub(crate) roles: [Color; ROLE_COUNT],
    /// Each role's rule or colour: the table's rule unless the theme sets
    /// its own.
    sources: Vec<Expr>,
}

/// The built-in themes, by the name a theme file's `base` uses.
pub const BUILTIN: [&str; 8] = [
    "default",
    "slate",
    "light",
    "console",
    "synthwave",
    "spaceship",
    "abletown",
    "stage",
];

/// The least a theme's text and dim text must reach on the page, a panel
/// and a button for MPFree to be usable in it at all: the line the
/// contrast check calls unreadable. Below it, Prefs > Appearance itself
/// couldn't be read to pick another theme ([`Theme::unusable`]).
pub const FLOOR: f32 = crate::lint::FLOOR;

/// What every word reaches on what it is drawn on (touch A9, every word at
/// 4.5:1).
pub const WORDS: f32 = 4.5;

/// What every word reaches under Prefs' High contrast (touch A10): 7:1,
/// the live-text aim of the touch design's tab 7.
pub const HIGH_WORDS: f32 = 7.0;

/// What a control's edge reaches on the panel under High contrast: 4.5:1,
/// where the themes' own reach 3:1.
pub const HIGH_EDGE: f32 = 4.5;

impl Theme {
    /// The default: dark, for a studio, with one blue accent and status colours.
    pub fn dark() -> Theme {
        Theme {
            name: "Default".into(),
            bg: Color::rgb(0x0B0D12),
            surface: Color::rgb(0x151922),
            raised: Color::rgb(0x222838),
            outline: Color::rgb(0x2B3245),
            text: Color::rgb(0xE9ECF2),
            text_dim: Color::rgb(0xABB3C2),
            text_faint: Color::rgb(0x8A91A0),
            accent: Color::rgb(0x6EA8FE),
            accent2: Color::rgb(0xD46CFF),
            on_accent: Color::rgb(0x0B0D12),
            good: Color::rgb(0x3DDC97),
            warn: Color::rgb(0xFFC145),
            bad: Color::rgb(0xFF5C5C),
            track: [
                0x6EA8FE, 0x3DDC97, 0xFFC145, 0xD46CFF, 0xFF7A59, 0x4DD8E8, 0xF26BA8, 0xA3E05B,
            ]
            .map(Color::rgb),
            radius: 14,
            gap: sizes::GAP,
            pad: sizes::PAD,
            size_brand: sizes::SIZE_BRAND,
            size_title: sizes::SIZE_TITLE,
            size_body: sizes::SIZE_BODY,
            size_small: sizes::SIZE_SMALL,
            size_mono: sizes::SIZE_MONO,
            corners: Corners::Round,
            glow: 0,
            text_glow: 0,
            backdrop: Backdrop::Solid,
            // Unused by a solid backdrop; the loading page's sky fades to it.
            backdrop_to: Color::rgb(0x1B2340),
            backdrop_line: Color::rgb(0x151922),
            backdrop_step: 40,
            face_body: sizes::FACE_BODY,
            face_title: sizes::FACE_TITLE,
            startup: Startup::Synthwave,
            tint: 0,
            mode: Mode::Auto,
            words: WORDS,
            text_size: sizes::TextSize::Compact,
            control_size: sizes::ControlSize::Standard,
            roles: [Color::rgb(0); ROLE_COUNT],
            sources: Vec::new(),
        }
        .with_roles(Theme::DEFAULT_ROLES)
    }

    /// Slate: the owner's slate palette (#313B47, #4B5B6C, #6D8196,
    /// #8FA8C1, #C2CDDC) at mid light, between the default's near black
    /// and Light's pale grey: the page (#6D8196 lightened toward the
    /// panels, #778DA3, so dim words on it reach 4.5:1: touch A9), panels
    /// and buttons lighter, words near black, and the accent, status and
    /// track colours deep enough to read on the grey (owner, 22 Nov).
    pub fn slate() -> Theme {
        Theme {
            name: "Slate".into(),
            bg: Color::rgb(0x778DA3),
            surface: Color::rgb(0x8FA8C1),
            raised: Color::rgb(0xC2CDDC),
            outline: Color::rgb(0x4B5B6C),
            text: Color::rgb(0x070A0E),
            text_dim: Color::rgb(0x12181F),
            text_faint: Color::rgb(0x1B232D),
            accent: Color::rgb(0x0F2F57),
            accent2: Color::rgb(0x5B2A86),
            on_accent: Color::rgb(0xFFFFFF),
            good: Color::rgb(0x0A4327),
            // Dark enough that a warning on the hint line reads on `bg` (3.3:1).
            warn: Color::rgb(0x452B00),
            bad: Color::rgb(0x741414),
            track: [
                0x17437A, 0x12512F, 0x5A3B00, 0x4E2A85, 0x7E2F14, 0x08505C, 0x7A2350, 0x314A08,
            ]
            .map(Color::rgb),
            radius: 14,
            gap: sizes::GAP,
            pad: sizes::PAD,
            size_brand: sizes::SIZE_BRAND,
            size_title: sizes::SIZE_TITLE,
            size_body: sizes::SIZE_BODY,
            size_small: sizes::SIZE_SMALL,
            size_mono: sizes::SIZE_MONO,
            corners: Corners::Round,
            glow: 0,
            text_glow: 0,
            backdrop: Backdrop::Solid,
            backdrop_to: Color::rgb(0x8FA8C1),
            backdrop_line: Color::rgb(0x8FA8C1),
            backdrop_step: 40,
            face_body: sizes::FACE_BODY,
            face_title: sizes::FACE_TITLE,
            startup: Startup::Synthwave,
            tint: 0,
            mode: Mode::Light,
            words: WORDS,
            text_size: sizes::TextSize::Compact,
            control_size: sizes::ControlSize::Standard,
            roles: [Color::rgb(0); ROLE_COUNT],
            sources: Vec::new(),
        }
        .with_roles(&[(Role::TextInverse, 0xF4F7FA)])
    }

    /// AbleTown: the owner's pick, after the colours of a well-known DAW
    /// (22 Nov): mid greys, black words, near-black for what is picked
    /// with white words on it, a bright orange as the second highlight,
    /// and bright clip colours for tracks and pads. The Q-Links, graph
    /// lines and status colours are deep versions of those, so they read
    /// as lines and words on the grey.
    pub fn abletown() -> Theme {
        Theme {
            name: "AbleTown".into(),
            bg: Color::rgb(0x929292),
            surface: Color::rgb(0xA5A5A5),
            raised: Color::rgb(0xC2C2C2),
            outline: Color::rgb(0x6E6E6E),
            text: Color::rgb(0x0E0E0E),
            text_dim: Color::rgb(0x1F1F1F),
            text_faint: Color::rgb(0x2A2A2A),
            accent: Color::rgb(0x1E1E1E),
            accent2: Color::rgb(0xFFAD19),
            on_accent: Color::rgb(0xFFFFFF),
            good: Color::rgb(0x174304),
            warn: Color::rgb(0x563201),
            bad: Color::rgb(0xAB0000),
            track: [
                0xFF9F1A, 0xFFF034, 0x25FFA8, 0x18E9FF, 0x8BC5FF, 0xD86CE4, 0xFF94A6, 0xBAD074,
            ]
            .map(Color::rgb),
            radius: 4,
            gap: sizes::GAP,
            pad: sizes::PAD,
            size_brand: sizes::SIZE_BRAND,
            size_title: sizes::SIZE_TITLE,
            size_body: sizes::SIZE_BODY,
            size_small: sizes::SIZE_SMALL,
            size_mono: sizes::SIZE_MONO,
            corners: Corners::Round,
            glow: 0,
            text_glow: 0,
            backdrop: Backdrop::Solid,
            backdrop_to: Color::rgb(0xA5A5A5),
            backdrop_line: Color::rgb(0xA5A5A5),
            backdrop_step: 40,
            face_body: sizes::FACE_BODY,
            face_title: sizes::FACE_TITLE,
            startup: Startup::Synthwave,
            tint: 0,
            mode: Mode::Light,
            words: WORDS,
            text_size: sizes::TextSize::Compact,
            control_size: sizes::ControlSize::Standard,
            roles: [Color::rgb(0); ROLE_COUNT],
            sources: Vec::new(),
        }
        .with_roles(&[
            (Role::Qlink1, 0x7B4700),
            (Role::Qlink2, 0x5A5400),
            (Role::Qlink3, 0x006039),
            (Role::Qlink4, 0x005D67),
            (Role::Series1, 0x7B4700),
            (Role::Series2, 0x5A5400),
            (Role::Series3, 0x006039),
            (Role::Series4, 0x005D67),
            (Role::Series5, 0x0052A4),
            (Role::Series6, 0x8E1C9B),
            (Role::Series7, 0xAD001D),
            (Role::Series8, 0x4B5A1E),
            (Role::Picked, 0xFFAD19),
            (Role::OnPicked, 0x0E0E0E),
            (Role::TextInverse, 0xF2F2F2),
            (Role::Highlight, 0xFFFFFF),
            (Role::Handle, 0xE6E6E6),
        ])
    }

    /// Stage: for playing live under strong or coloured light, where a
    /// shade between two panels or a faint word is the first thing lost
    /// (touch A9, contrast by meaning). Black page, panels and buttons a
    /// big step apart, white words with dim and faint ones at 7:1 or more
    /// on every panel, a yellow accent with black words on it, bright
    /// status and track colours, and a strong edge on controls with
    /// nothing written on them. No glow, no backdrop.
    pub fn stage() -> Theme {
        let mut t = Theme {
            name: "Stage".into(),
            bg: Color::rgb(0x000000),
            surface: Color::rgb(0x14181F),
            raised: Color::rgb(0x313A48),
            outline: Color::rgb(0x6B778A),
            text: Color::rgb(0xFFFFFF),
            text_dim: Color::rgb(0xDDE3EC),
            text_faint: Color::rgb(0xC8D0DB),
            accent: Color::rgb(0xFFD60A),
            accent2: Color::rgb(0x5AD1FF),
            on_accent: Color::rgb(0x000000),
            good: Color::rgb(0x4CF08F),
            warn: Color::rgb(0xFFB627),
            bad: Color::rgb(0xFF6161),
            track: [
                0x6EB4FF, 0x4CF08F, 0xFFD60A, 0xE58CFF, 0xFF9466, 0x4FE3F0, 0xFF7DBE, 0xB9F06A,
            ]
            .map(Color::rgb),
            radius: 14,
            gap: sizes::GAP,
            pad: sizes::PAD,
            size_brand: sizes::SIZE_BRAND,
            size_title: sizes::SIZE_TITLE,
            size_body: sizes::SIZE_BODY,
            size_small: sizes::SIZE_SMALL,
            size_mono: sizes::SIZE_MONO,
            corners: Corners::Round,
            glow: 0,
            text_glow: 0,
            backdrop: Backdrop::Solid,
            backdrop_to: Color::rgb(0x14181F),
            backdrop_line: Color::rgb(0x14181F),
            backdrop_step: 40,
            face_body: sizes::FACE_BODY,
            face_title: sizes::FACE_TITLE,
            startup: Startup::Synthwave,
            tint: 0,
            mode: Mode::Auto,
            words: WORDS,
            text_size: sizes::TextSize::Compact,
            control_size: sizes::ControlSize::Standard,
            roles: [Color::rgb(0); ROLE_COUNT],
            sources: Vec::new(),
        }
        .with_roles(&[(Role::Highlight, 0xFFFFFF), (Role::Shadow, 0x000000)]);
        // A stronger edge than the rule's: 7:1 on the panels.
        t.set_role(
            Role::ControlEdge,
            Expr::parse("mix({text}, {surface}, 35%)").expect("a rule"),
        )
        .expect("no circle");
        t
    }

    /// Light: the default's layout and blue accent on pale grey, for a
    /// bright room or daylight. Every role is on its table rule, turned
    /// for a light theme; status and track colours are darkened so they
    /// read as text and lines on the pale panels.
    pub fn light() -> Theme {
        Theme {
            name: "Light".into(),
            bg: Color::rgb(0xE4E7EB),
            surface: Color::rgb(0xF4F5F7),
            raised: Color::rgb(0xDCE1E8),
            outline: Color::rgb(0xBFC6D1),
            text: Color::rgb(0x161A21),
            text_dim: Color::rgb(0x414856),
            text_faint: Color::rgb(0x5A6373),
            accent: Color::rgb(0x2A63D4),
            accent2: Color::rgb(0x8B3CC6),
            on_accent: Color::rgb(0xFFFFFF),
            good: Color::rgb(0x17784C),
            warn: Color::rgb(0x965700),
            bad: Color::rgb(0xC42B2B),
            track: [
                0x2A63D4, 0x17784C, 0xA96700, 0x8B45D0, 0xC24E22, 0x0D7A8A, 0xBC3374, 0x56820F,
            ]
            .map(Color::rgb),
            radius: 14,
            gap: sizes::GAP,
            pad: sizes::PAD,
            size_brand: sizes::SIZE_BRAND,
            size_title: sizes::SIZE_TITLE,
            size_body: sizes::SIZE_BODY,
            size_small: sizes::SIZE_SMALL,
            size_mono: sizes::SIZE_MONO,
            corners: Corners::Round,
            glow: 0,
            text_glow: 0,
            backdrop: Backdrop::Solid,
            backdrop_to: Color::rgb(0xD3D8E0),
            backdrop_line: Color::rgb(0xF4F5F7),
            backdrop_step: 40,
            face_body: sizes::FACE_BODY,
            face_title: sizes::FACE_TITLE,
            startup: Startup::Synthwave,
            tint: 0,
            mode: Mode::Light,
            words: WORDS,
            text_size: sizes::TextSize::Compact,
            control_size: sizes::ControlSize::Standard,
            roles: [Color::rgb(0); ROLE_COUNT],
            sources: Vec::new(),
        }
        .with_roles(&[])
    }

    /// Green on black, glowing like a phosphor screen.
    pub fn console() -> Theme {
        Theme {
            name: "Console".into(),
            bg: Color::rgb(0x020803),
            surface: Color::rgb(0x061409).with_alpha(235),
            raised: Color::rgb(0x0C2A14),
            outline: Color::rgb(0x1A5C2C),
            text: Color::rgb(0x9CFFB0),
            text_dim: Color::rgb(0x46C56C),
            text_faint: Color::rgb(0x429E5B),
            accent: Color::rgb(0x39FF6A),
            accent2: Color::rgb(0xB8FF3C),
            on_accent: Color::rgb(0x021006),
            good: Color::rgb(0x39FF6A),
            warn: Color::rgb(0xE8FF3C),
            bad: Color::rgb(0xFF4D4D),
            track: [
                0x39FF6A, 0xB8FF3C, 0x3CFFD8, 0x8CFF9E, 0xE8FF3C, 0x2BD9A0, 0x6CFF3C, 0xC6FFD2,
            ]
            .map(Color::rgb),
            radius: 4,
            gap: sizes::GAP,
            pad: sizes::PAD,
            size_brand: sizes::SIZE_BRAND,
            size_title: sizes::SIZE_TITLE,
            size_body: sizes::SIZE_BODY,
            size_small: sizes::SIZE_SMALL,
            size_mono: sizes::SIZE_MONO,
            corners: Corners::Chamfer,
            glow: 150,
            text_glow: 150,
            backdrop: Backdrop::Scanlines,
            backdrop_to: Color::rgb(0x031208),
            backdrop_line: Color::rgb(0x000000),
            backdrop_step: 3,
            face_body: sizes::FACE_BODY,
            face_title: sizes::FACE_TITLE,
            startup: Startup::Console,
            tint: 170,
            mode: Mode::Auto,
            words: WORDS,
            text_size: sizes::TextSize::Compact,
            control_size: sizes::ControlSize::Standard,
            roles: [Color::rgb(0); ROLE_COUNT],
            sources: Vec::new(),
        }
        .with_roles(Theme::FIXED_ROLES)
    }

    /// 80s neon: hot pink and cyan on deep purple, over a perspective-free
    /// grid. Outlines are a quiet violet so the pink marks what is picked;
    /// errors are a sunset red, not the accent's pink; the Q-Links, graphs
    /// and EQ bands take the theme's own neon colours (22 Nov).
    pub fn synthwave() -> Theme {
        Theme {
            name: "Synthwave".into(),
            bg: Color::rgb(0x10042A),
            surface: Color::rgb(0x241048).with_alpha(230),
            raised: Color::rgb(0x351363),
            outline: Color::rgb(0x6B3FA0),
            text: Color::rgb(0xFCE7FF),
            text_dim: Color::rgb(0xC9A6E8),
            text_faint: Color::rgb(0xA382C9),
            accent: Color::rgb(0xFF2E97),
            accent2: Color::rgb(0x2DE2E6),
            on_accent: Color::rgb(0x12052A),
            good: Color::rgb(0x50FFB1),
            warn: Color::rgb(0xFFB443),
            bad: Color::rgb(0xFF4D3D),
            track: [
                0xFF2E97, 0x2DE2E6, 0xFFB443, 0xB967FF, 0xF9F871, 0xFF6C11, 0x01CDFE, 0xFF71CE,
            ]
            .map(Color::rgb),
            radius: 10,
            gap: sizes::GAP,
            pad: sizes::PAD,
            size_brand: sizes::SIZE_BRAND,
            size_title: sizes::SIZE_TITLE,
            size_body: sizes::SIZE_BODY,
            size_small: sizes::SIZE_SMALL,
            size_mono: sizes::SIZE_MONO,
            corners: Corners::Round,
            glow: 170,
            text_glow: 0,
            backdrop: Backdrop::Grid,
            backdrop_to: Color::rgb(0x2B0B4A),
            backdrop_line: Color::rgb(0xFF2E97).with_alpha(51),
            backdrop_step: 40,
            face_body: sizes::FACE_BODY,
            face_title: sizes::FACE_TITLE,
            startup: Startup::Synthwave,
            tint: 70,
            mode: Mode::Auto,
            words: WORDS,
            text_size: sizes::TextSize::Compact,
            control_size: sizes::ControlSize::Standard,
            roles: [Color::rgb(0); ROLE_COUNT],
            sources: Vec::new(),
        }
        .with_roles(&[
            (Role::Highlight, 0xFFFFFF),
            (Role::Shadow, 0x000000),
            (Role::Handle, 0xFFFFFF),
            (Role::Grain, 0xB967FF),
        ])
    }

    /// A dark ship's console: black, white and violet, cut corners, thin
    /// lines and a faint dot grid.
    pub fn spaceship() -> Theme {
        Theme {
            name: "Spaceship".into(),
            bg: Color::rgb(0x07060C),
            surface: Color::rgb(0x110E1C).with_alpha(240),
            raised: Color::rgb(0x2A1F4A),
            outline: Color::rgb(0x3D2F6B),
            text: Color::rgb(0xF2EEFF),
            text_dim: Color::rgb(0xB5A9DD),
            text_faint: Color::rgb(0x9289B0),
            accent: Color::rgb(0xA78BFA),
            accent2: Color::rgb(0xFFFFFF),
            on_accent: Color::rgb(0x07060C),
            good: Color::rgb(0x8BE9C8),
            warn: Color::rgb(0xF5C97A),
            bad: Color::rgb(0xFF6B8B),
            track: [
                0xA78BFA, 0xFFFFFF, 0x7C5CFF, 0xD4C6FF, 0x5B8CFF, 0xE58BFA, 0x8BE9C8, 0xC0B5E8,
            ]
            .map(Color::rgb),
            radius: 10,
            gap: sizes::GAP,
            pad: sizes::PAD,
            size_brand: sizes::SIZE_BRAND,
            size_title: sizes::SIZE_TITLE,
            size_body: sizes::SIZE_BODY,
            size_small: sizes::SIZE_SMALL,
            size_mono: sizes::SIZE_MONO,
            corners: Corners::Chamfer,
            glow: 90,
            text_glow: 0,
            backdrop: Backdrop::Dots,
            backdrop_to: Color::rgb(0x0E0A1C),
            backdrop_line: Color::rgb(0x2E2552),
            backdrop_step: 24,
            face_body: sizes::FACE_BODY,
            face_title: sizes::FACE_TITLE,
            startup: Startup::Spaceship,
            tint: 110,
            mode: Mode::Auto,
            words: WORDS,
            text_size: sizes::TextSize::Compact,
            control_size: sizes::ControlSize::Standard,
            roles: [Color::rgb(0); ROLE_COUNT],
            sources: Vec::new(),
        }
        .with_roles(Theme::FIXED_ROLES)
    }

    /// A built-in theme by name (see [`BUILTIN`]).
    pub fn builtin(name: &str) -> Option<Theme> {
        match name.trim().to_ascii_lowercase().as_str() {
            "default" | "dark" => Some(Theme::dark()),
            "slate" => Some(Theme::slate()),
            "light" => Some(Theme::light()),
            "console" => Some(Theme::console()),
            "synthwave" => Some(Theme::synthwave()),
            "spaceship" => Some(Theme::spaceship()),
            "abletown" => Some(Theme::abletown()),
            "stage" => Some(Theme::stage()),
            _ => None,
        }
    }

    pub fn tone(&self, t: Tone) -> Color {
        match t {
            Tone::Normal => self.text,
            Tone::Dim => self.text_dim,
            Tone::Accent => self.accent,
            Tone::Accent2 => self.accent2,
            Tone::Good => self.good,
            Tone::Warn => self.warn,
            Tone::Bad => self.bad,
        }
    }

    /// A content colour (a kit's or a pad's) as this theme shows it.
    pub fn content(&self, c: Color) -> Color {
        if self.tint == 0 {
            return c;
        }
        // Keep the colour's brightness, take the accent's hue by `tint`.
        let l = |c: Color| (c.r as u32 * 3 + c.g as u32 * 6 + c.b as u32) / 10;
        let (lc, la) = (l(c).max(1), l(self.accent).max(1));
        let k = |v: u8| ((v as u32 * lc / la).min(255)) as u8;
        let toned = Color {
            r: k(self.accent.r),
            g: k(self.accent.g),
            b: k(self.accent.b),
            a: c.a,
        };
        c.mix(toned, self.tint as f32 / 255.0)
    }

    /// Colour `i` of [`Theme::track`], wrapping round.
    pub fn track(&self, i: usize) -> Color {
        self.track[i % self.track.len()]
    }

    /// The roles every built-in theme sets to the colours its screens
    /// drew before roles existed (phase 0 of the theme plan keeps every
    /// built-in theme pixel for pixel the same): the sampler's record red
    /// and grain purple, the EQ's band colours, the white flash and black
    /// shadow of the Play page's pads, and the white of switch knobs and
    /// slider handles. The default theme's Q-Link colours are its first
    /// four track colours, which its rule gives anyway.
    const DEFAULT_ROLES: &'static [(Role, u32)] = &[
        (Role::Record, 0xFF4D5E),
        (Role::Highlight, 0xFFFFFF),
        (Role::Shadow, 0x000000),
        (Role::Series1, 0x6EA8FE),
        (Role::Series2, 0x3DDC97),
        (Role::Series3, 0xFFC145),
        (Role::Series4, 0xD46CFF),
        (Role::Series5, 0xFF8A65),
        (Role::Series6, 0x4FC3C9),
        (Role::Series7, 0xF06292),
        (Role::Series8, 0xAED581),
        (Role::Handle, 0xFFFFFF),
        (Role::Grain, 0xC77DFF),
        (Role::Cut, 0xB8C2D6),
    ];

    /// The other built-in themes: the same, and the default theme's Q-Link
    /// colours, which every theme drew until now.
    const FIXED_ROLES: &'static [(Role, u32)] = &[
        (Role::Record, 0xFF4D5E),
        (Role::Highlight, 0xFFFFFF),
        (Role::Shadow, 0x000000),
        (Role::Series1, 0x6EA8FE),
        (Role::Series2, 0x3DDC97),
        (Role::Series3, 0xFFC145),
        (Role::Series4, 0xD46CFF),
        (Role::Series5, 0xFF8A65),
        (Role::Series6, 0x4FC3C9),
        (Role::Series7, 0xF06292),
        (Role::Series8, 0xAED581),
        (Role::Qlink1, 0x6EA8FE),
        (Role::Qlink2, 0x3DDC97),
        (Role::Qlink3, 0xFFC145),
        (Role::Qlink4, 0xD46CFF),
        (Role::Handle, 0xFFFFFF),
        (Role::Grain, 0xC77DFF),
        (Role::Cut, 0xB8C2D6),
    ];

    /// The theme with every role on its table rule except `fixed`, worked
    /// out.
    fn with_roles(mut self, fixed: &[(Role, u32)]) -> Theme {
        self.sources = Role::ALL.iter().map(|r| r.rule()).collect();
        for &(r, c) in fixed {
            self.sources[r as usize] = Expr::Hex(Color::rgb(c));
        }
        self.resolve_roles();
        self
    }

    /// A role's rule or colour as this theme has it.
    pub fn role_source(&self, r: Role) -> &Expr {
        &self.sources[r as usize]
    }

    /// This theme under Prefs' High contrast (touch A10): every word at
    /// 7:1 ([`HIGH_WORDS`]) on the page, the panels and the buttons, and
    /// control edges at 4.5:1 on the panel ([`HIGH_EDGE`]). Its text, dim
    /// and faint text move towards white (a dark theme) or black (a light
    /// one) just far enough; the words [`Theme::readable`] and
    /// [`Theme::ink_on`] give, the accent's and a picked button's own
    /// words and the edge role go as far as they need; a page too
    /// mid-grey for 7:1 (Slate's) moves away from the words just far
    /// enough, and so does an accent too mid-tone for its words (Light's
    /// blue). The track colours and the rest stay the theme's own, so it
    /// still looks like itself,
    /// and a theme that already meets all that (Stage) comes back with
    /// its colours as they were.
    pub fn high_contrast(&self) -> Theme {
        let mut t = self.clone();
        t.words = HIGH_WORDS;
        let black = Color::rgb(0x000000);
        let white = Color::rgb(0xFFFFFF);
        let (end, away) = if t.is_light() {
            (black, white)
        } else {
            (white, black)
        };
        // A page or button too close to the words' end for 7:1 moves away
        // from it (contrast is the same both ways, so `reach` can move it).
        t.bg = crate::roles::reach(t.bg, away, end, HIGH_WORDS);
        if contrast(t.panel(), end) < HIGH_WORDS {
            t.surface = crate::roles::reach(t.panel(), away, end, HIGH_WORDS);
        }
        let raised = over(t.raised, t.panel());
        if contrast(raised, end) < HIGH_WORDS {
            t.raised = crate::roles::reach(raised, away, end, HIGH_WORDS);
        }
        let under = [t.bg, t.panel(), over(t.raised, t.panel())];
        for c in [&mut t.text, &mut t.text_dim, &mut t.text_faint] {
            for on in under {
                *c = crate::roles::reach(*c, end, on, HIGH_WORDS);
            }
        }
        // The accent's words go on the way they lean; on a mid-tone accent
        // (Light's blue) that isn't enough, and the accent moves the other
        // way just far enough.
        let accent = over(t.accent, t.panel());
        let lum = crate::roles::luminance;
        let (ink_end, other) = if lum(over(t.on_accent, accent)) > lum(accent) {
            (white, black)
        } else {
            (black, white)
        };
        t.on_accent = crate::roles::reach(t.on_accent, ink_end, accent, HIGH_WORDS);
        if contrast(t.on_accent, accent) < HIGH_WORDS {
            t.accent = crate::roles::reach(accent, other, t.on_accent, HIGH_WORDS);
        }
        t.resolve_roles();
        let panel = t.panel();
        // A theme may pick with its own colour, and word it on its own.
        let picked = over(t.picked(), panel);
        if contrast(over(t.on_picked(), picked), picked) < HIGH_WORDS {
            let to = if contrast(black, picked) >= contrast(white, picked) {
                black
            } else {
                white
            };
            let ink = crate::roles::reach(t.on_picked(), to, picked, HIGH_WORDS);
            t.set_role(Role::OnPicked, Expr::Hex(ink))
                .expect("a colour reads nothing");
        }
        let edge = over(t.role(Role::ControlEdge), panel);
        if contrast(edge, panel) < HIGH_EDGE {
            let edge = crate::roles::reach(edge, end, panel, HIGH_EDGE);
            t.set_role(Role::ControlEdge, Expr::Hex(edge))
                .expect("a colour reads nothing");
        }
        t
    }

    /// Sets a role to a colour or rule and works every role out again.
    /// A rule that would go round in a circle is refused.
    pub fn set_role(&mut self, r: Role, e: Expr) -> Result<(), String> {
        let old = std::mem::replace(&mut self.sources[r as usize], e);
        let problems = self.resolve_roles();
        if let Some((_, p)) = problems.into_iter().next() {
            self.sources[r as usize] = old;
            self.resolve_roles();
            return Err(p);
        }
        Ok(())
    }

    /// Works out every role from its source. A role in a circle of rules
    /// takes its table rule instead (the table's rules only read core
    /// colours, so that always works); each one that did is returned with
    /// why.
    fn resolve_roles(&mut self) -> Vec<(Role, String)> {
        let mut sources: HashMap<ColorKey, Expr> = HashMap::new();
        for &r in Role::ALL {
            sources.insert(ColorKey::Role(r), self.sources[r as usize].clone());
        }
        let light = self.is_light();
        let (got, cycles) = resolve(self, &sources, light);
        let mut problems = Vec::new();
        for &r in Role::ALL {
            let k = ColorKey::Role(r);
            self.roles[r as usize] = match got.get(&k) {
                Some(&c) => c,
                None => {
                    let rule = r.rule();
                    problems.push((
                        r,
                        format!(
                            "{}: {}; used its usual rule {rule}",
                            r.def().key,
                            cycles.get(&k).cloned().unwrap_or_default()
                        ),
                    ));
                    rule.eval(light, &mut |k| match k {
                        ColorKey::Role(_) => self.text,
                        k => self.color(k),
                    })
                }
            };
        }
        problems
    }

    /// A theme from a theme file: `key = value` lines, `#` comments. The
    /// first setting may be `base = NAME` (a built-in theme, `default` if
    /// left out); every other key changes one colour, role or effect of
    /// it, so a file only lists what it changes:
    ///
    /// ```text
    /// name = Midnight
    /// base = synthwave
    /// accent = #FF6C11
    /// accent2 = mix({accent}, #FFFFFF, 30%)
    /// corners = chamfer
    /// backdrop = dots
    /// ```
    ///
    /// Colours are `#RRGGBB` or `#RRGGBBAA`, or follow and mix others
    /// (see [`crate::roles`]); `track` takes up to eight, and `track.N`
    /// sets one. This is the strict reading, for `--theme FILE` and tests:
    /// any mistake or unknown key is an error that names the line, and so
    /// is a theme no one could read ([`Theme::unusable`]). The app's themes
    /// folder uses the forgiving one, [`Theme::load`].
    pub fn parse(text: &str) -> Result<Theme, String> {
        let (theme, problems) = Theme::load(text);
        match problems
            .into_iter()
            .find(|p| !matches!(p.kind, ProblemKind::HardToRead | ProblemKind::Ignored))
        {
            Some(p) => Err(match p.line {
                Some(n) => format!("theme line {n}: {}", p.text),
                None => p.text,
            }),
            None => Ok(theme),
        }
    }

    /// A theme from a theme file, never failing: a line with a mistake
    /// leaves what it would have changed as the base theme has it, an
    /// unknown key (from a newer MPFree, say) is skipped, and each is
    /// listed by line with what was used instead, followed by whether the
    /// theme is [`Theme::unusable`] and its readability warnings
    /// ([`Theme::check`]).
    pub fn load(text: &str) -> (Theme, Vec<Problem>) {
        let mut problems = Vec::new();
        let mistake = |line: usize, text: String, used: Option<String>| Problem {
            line: Some(line),
            kind: ProblemKind::Mistake,
            text,
            used,
        };
        // Every setting with its line number, comments gone.
        let mut lines = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let line = strip_comment(raw).trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match line.split_once('=') {
                Some((k, v)) => lines.push((n + 1, k.trim(), v.trim())),
                None => problems.push(mistake(
                    n + 1,
                    format!("expected key = value, got {line:?}"),
                    Some("skipped the line".into()),
                )),
            }
        }
        let mut theme = Theme::dark();
        let mut base_name = "default".to_string();
        if let Some(&(n, "base", v)) = lines.first() {
            match Theme::builtin(v) {
                Some(t) => {
                    theme = t;
                    base_name = v.trim().to_ascii_lowercase();
                }
                None => problems.push(mistake(
                    n,
                    format!("no built-in theme {v:?} (try {})", BUILTIN.join(", ")),
                    Some("started from default".into()),
                )),
            }
        }
        // Colours wait until every line is read (one may follow another
        // set further down); everything else is set as it comes.
        let mut colours: HashMap<ColorKey, (usize, Expr)> = HashMap::new();
        for (i, &(n, k, v)) in lines.iter().enumerate() {
            if k == "base" {
                if i > 0 {
                    problems.push(mistake(
                        n,
                        "base must come first".into(),
                        Some(format!("kept {base_name} as the base")),
                    ));
                }
                continue;
            }
            if k == "track" {
                match split_top(v)
                    .iter()
                    .map(|c| Expr::parse(c))
                    .collect::<Result<Vec<_>, _>>()
                {
                    Ok(cs) if !cs.is_empty() && cs.len() <= 8 => {
                        for i in 0..8 {
                            colours.insert(ColorKey::Track(i as u8), (n, cs[i % cs.len()].clone()));
                        }
                    }
                    Ok(_) => problems.push(mistake(
                        n,
                        "track: give 1 to 8 colours".into(),
                        Some(format!("kept {base_name}'s track colours")),
                    )),
                    Err(e) => problems.push(mistake(
                        n,
                        format!("track: {e}"),
                        Some(format!("kept {base_name}'s track colours")),
                    )),
                }
                continue;
            }
            if let Some(key) = ColorKey::from_name(k) {
                match Expr::parse(v) {
                    Ok(e) => {
                        colours.insert(key, (n, e));
                    }
                    Err(e) => problems.push(mistake(
                        n,
                        format!("{k}: {e}"),
                        Some(format!("kept {base_name}'s {}", hex(theme.color(key)))),
                    )),
                }
                continue;
            }
            let before = theme.clone();
            match theme.set_plain(k, v) {
                Ok(()) => {}
                Err(SetError::Unknown) => problems.push(Problem {
                    line: Some(n),
                    kind: ProblemKind::Unknown,
                    text: format!("unknown key {k:?}"),
                    used: Some("skipped the line".into()),
                }),
                Err(SetError::Retired) => problems.push(Problem {
                    line: Some(n),
                    kind: ProblemKind::Ignored,
                    text: format!(
                        "{k}: text sizes, spacing and faces are the same in every theme, \
                         so no theme can move a control"
                    ),
                    used: Some("ignored the line".into()),
                }),
                Err(SetError::Bad(e)) => {
                    theme = before;
                    problems.push(mistake(n, e, Some(format!("kept {base_name}'s value"))));
                }
            }
        }
        // Each colour from the file, or the base theme's.
        let mut sources: HashMap<ColorKey, Expr> = HashMap::new();
        for k in ColorKey::all() {
            let e = match (colours.get(&k), k) {
                (Some((_, e)), _) => e.clone(),
                (None, ColorKey::Role(r)) => theme.sources[r as usize].clone(),
                (None, k) => Expr::Hex(theme.color(k)),
            };
            sources.insert(k, e);
        }
        // Worked out once on the base's light or dark, then again if the
        // file's own bg and text turned it round (mode auto).
        let mut light = theme.is_light();
        let (mut got, mut cycles) = resolve(&theme, &sources, light);
        let mut probe = theme.clone();
        apply(&mut probe, &got);
        if probe.is_light() != light {
            light = probe.is_light();
            (got, cycles) = resolve(&theme, &sources, light);
        }
        let mut by_line: Vec<(usize, String)> = Vec::new();
        // Only the file's own lines are mistakes: a role the file leaves
        // alone, following a colour that went wrong, follows the colour
        // kept in its place (resolve_roles below).
        for (k, why) in &cycles {
            if let Some((n, _)) = colours.get(k) {
                by_line.push((*n, format!("{}: {why}", k.name())));
            }
        }
        by_line.sort();
        for (n, text) in by_line {
            problems.push(mistake(n, text, Some(format!("kept {base_name}'s colour"))));
        }
        apply(&mut theme, &got);
        for &r in Role::ALL {
            let k = ColorKey::Role(r);
            if let (Some((_, e)), true) = (colours.get(&k), got.contains_key(&k)) {
                theme.sources[r as usize] = e.clone();
            }
        }
        theme.resolve_roles();
        problems.sort_by_key(|p| p.line);
        if let Some(why) = theme.unusable() {
            problems.push(Problem {
                line: None,
                kind: ProblemKind::Unusable,
                text: why,
                used: None,
            });
        }
        for w in theme.check() {
            problems.push(Problem {
                line: None,
                kind: ProblemKind::HardToRead,
                text: w,
                used: None,
            });
        }
        (theme, problems)
    }

    /// Change one setting by its theme-file key: a colour or role (any
    /// colour expression, read against the theme as it is) or an effect.
    pub fn set(&mut self, key: &str, v: &str) -> Result<(), String> {
        if key == "track" {
            let cs = split_top(v)
                .iter()
                .map(|c| Expr::parse(c).map(|e| self.eval(&e)))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("track: {e}"))?;
            if cs.is_empty() || cs.len() > 8 {
                return Err("track: give 1 to 8 colours".into());
            }
            for i in 0..8 {
                self.track[i] = cs[i % cs.len()];
            }
            self.resolve_roles();
            return Ok(());
        }
        if let Some(k) = ColorKey::from_name(key) {
            let e = Expr::parse(v).map_err(|e| format!("{key}: {e}"))?;
            return match k {
                ColorKey::Role(r) => self.set_role(r, e).map_err(|e| format!("{key}: {e}")),
                k => {
                    let c = self.eval(&e);
                    set_core(self, k, c);
                    self.resolve_roles();
                    Ok(())
                }
            };
        }
        match self.set_plain(key, v) {
            Ok(()) => Ok(()),
            Err(SetError::Unknown) => Err(format!("unknown key {key:?}")),
            Err(SetError::Retired) => Err(format!(
                "{key}: text sizes, spacing and faces are the same in every theme"
            )),
            Err(SetError::Bad(e)) => Err(e),
        }
    }

    /// `e`'s colour on this theme as it is.
    pub fn eval(&self, e: &Expr) -> Color {
        e.eval(self.is_light(), &mut |k| self.color(k))
    }

    /// Change one setting that isn't a colour.
    fn set_plain(&mut self, key: &str, v: &str) -> Result<(), SetError> {
        let bad = SetError::Bad;
        let num = |v: &str| {
            v.parse::<i32>()
                .map_err(|_| bad(format!("{key}: expected a whole number, got {v:?}")))
        };
        let byte = |v: &str| {
            v.parse::<u8>()
                .map_err(|_| bad(format!("{key}: expected 0 to 255, got {v:?}")))
        };
        match key {
            "name" => self.name = v.to_string(),
            "radius" => self.radius = num(v)?.clamp(0, 40),
            k if sizes::RETIRED_KEYS.contains(&k) => return Err(SetError::Retired),
            "corners" => {
                self.corners = match v {
                    "round" => Corners::Round,
                    "chamfer" => Corners::Chamfer,
                    "square" => Corners::Square,
                    _ => {
                        return Err(bad(format!(
                            "corners: expected round, chamfer or square, got {v:?}"
                        )))
                    }
                }
            }
            "glow" => self.glow = byte(v)?,
            "tint" => self.tint = byte(v)?,
            "text_glow" => self.text_glow = byte(v)?,
            "backdrop" => {
                self.backdrop = match v {
                    "solid" => Backdrop::Solid,
                    "gradient" => Backdrop::Gradient,
                    "grid" => Backdrop::Grid,
                    "dots" => Backdrop::Dots,
                    "scanlines" => Backdrop::Scanlines,
                    _ => {
                        return Err(bad(format!(
                        "backdrop: expected solid, gradient, grid, dots or scanlines, got {v:?}"
                    )))
                    }
                }
            }
            "backdrop_step" => self.backdrop_step = num(v)?.clamp(2, 400),
            "startup" => {
                self.startup = match v {
                    "galaxy" => Startup::Galaxy,
                    "console" => Startup::Console,
                    "synthwave" => Startup::Synthwave,
                    "spaceship" => Startup::Spaceship,
                    _ => {
                        return Err(bad(format!(
                            "startup: expected galaxy, console, synthwave or spaceship, got {v:?}"
                        )))
                    }
                }
            }
            "mode" => {
                self.mode = match v {
                    "auto" => Mode::Auto,
                    "light" => Mode::Light,
                    "dark" => Mode::Dark,
                    _ => {
                        return Err(bad(format!(
                            "mode: expected auto, light or dark, got {v:?}"
                        )))
                    }
                };
                self.resolve_roles();
            }
            _ => return Err(SetError::Unknown),
        }
        Ok(())
    }

    /// The whole theme as a theme file, every key written out: a starting
    /// point for a user's own theme. [`Theme::parse`] reads it back exactly.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        let mut kv = |k: &str, v: String| {
            s.push_str(&format!("{k:<13} = {v}\n"));
        };
        kv("name", self.name.clone());
        for (k, v) in [
            ("bg", self.bg),
            ("surface", self.surface),
            ("raised", self.raised),
            ("outline", self.outline),
            ("text", self.text),
            ("text_dim", self.text_dim),
            ("text_faint", self.text_faint),
            ("accent", self.accent),
            ("accent2", self.accent2),
            ("on_accent", self.on_accent),
            ("good", self.good),
            ("warn", self.warn),
            ("bad", self.bad),
        ] {
            kv(k, hex(v));
        }
        kv(
            "track",
            self.track
                .iter()
                .map(|&t| hex(t))
                .collect::<Vec<_>>()
                .join(" "),
        );
        kv("radius", self.radius.to_string());
        kv("corners", format!("{:?}", self.corners).to_lowercase());
        kv("glow", self.glow.to_string());
        kv("tint", self.tint.to_string());
        kv("text_glow", self.text_glow.to_string());
        kv("backdrop", format!("{:?}", self.backdrop).to_lowercase());
        kv("backdrop_to", hex(self.backdrop_to));
        kv("backdrop_line", hex(self.backdrop_line));
        kv("backdrop_step", self.backdrop_step.to_string());
        kv("startup", format!("{:?}", self.startup).to_lowercase());
        kv("mode", format!("{:?}", self.mode).to_lowercase());
        for (d, e) in ROLES.iter().zip(&self.sources) {
            kv(d.key, e.to_string());
        }
        s
    }

    /// The ink for a button's label on a `raised` fill: `text` when the
    /// button can be used, `text_dim` when it can't. Never `text_faint`,
    /// which is too close to `raised` to read ([`Theme::check`] holds
    /// both at 4.5:1 or better).
    pub fn button_ink(&self, usable: bool) -> Color {
        if usable {
            self.text
        } else {
            self.text_dim
        }
    }

    /// Why MPFree can't be used in this theme, if it can't: its text or dim
    /// text under [`FLOOR`] on the page (`bg`), a panel (`surface`, as it
    /// shows over `bg`) or a button (`raised`, over the panel), so nothing
    /// could be read, Prefs > Appearance included. The app leaves such a
    /// theme file out and shows the default theme instead. [`Theme::check`]
    /// is stricter (4.5:1 for text); a theme between the two still loads,
    /// with its warnings.
    pub fn unusable(&self) -> Option<String> {
        let panel = self.panel();
        let button = over(self.raised, panel);
        let mut short = Vec::new();
        for (what, ink) in [("text", self.text), ("text_dim", self.text_dim)] {
            for (name, under) in [
                ("the page (bg)", self.bg),
                ("panels (surface)", panel),
                ("buttons (raised)", button),
            ] {
                let r = contrast(over(ink, under), under);
                if r < FLOOR {
                    short.push(format!("{what} on {name} {r:.1}:1"));
                }
            }
        }
        (!short.is_empty()).then(|| {
            format!(
                "nothing could be read: {}, under the {FLOOR}:1 every theme must reach",
                short.join(", ")
            )
        })
    }

    /// Readability problems: text that is too close to what it sits on
    /// (WCAG contrast below 4.5:1 for text, dim and faint text, 3:1 for
    /// accents). A user theme can still be used; the picker shows these as
    /// warnings.
    pub fn check(&self) -> Vec<String> {
        let mut out = Vec::new();
        let on = |c: Color, under: Color| {
            if c.a == 255 {
                c
            } else {
                under.mix(c.with_alpha(255), c.a as f32 / 255.0)
            }
        };
        let surface = on(self.surface, self.bg);
        // Every word anyone reads is 4.5:1 at least, faint ones too (units,
        // counts, hints: touch A9, contrast by meaning).
        for (what, fg, min) in [
            ("text", self.text, 4.5),
            ("text_dim", self.text_dim, 4.5),
            ("text_faint", self.text_faint, 4.5),
            ("accent", self.accent, 3.0),
        ] {
            for (bgname, bg) in [("bg", self.bg), ("surface", surface)] {
                let r = contrast(fg, bg);
                if r < min {
                    out.push(format!(
                        "{what} on {bgname}: contrast {r:.1}:1, below {min}:1"
                    ));
                }
            }
        }
        // Button labels sit on `raised`: both inks a label may use need
        // 4.5:1 there (Jay after live test 3: "light gray on a medium
        // gray button is no bueno"), and faint words sit on buttons too.
        for (what, fg) in [
            ("text", self.text),
            ("text_dim", self.text_dim),
            ("text_faint", self.text_faint),
        ] {
            let r = contrast(fg, self.raised);
            if r < 4.5 {
                out.push(format!(
                    "{what} on raised (button labels): contrast {r:.1}:1, below 4.5:1"
                ));
            }
        }
        let r = contrast(self.on_accent, self.accent);
        if r < 3.0 {
            out.push(format!("on_accent on accent: contrast {r:.1}:1, below 3:1"));
        }
        let (picked, on_picked) = (self.role(Role::Picked), self.role(Role::OnPicked));
        let r = contrast(on(on_picked, picked), on(picked, surface));
        if r < 3.0 {
            out.push(format!("on_picked on picked: contrast {r:.1}:1, below 3:1"));
        }
        // Roles drawn as lines and labels on panels: 3:1, as accents.
        for &r in Role::ALL {
            if !matches!(
                r,
                Role::Record
                    | Role::Qlink1
                    | Role::Qlink2
                    | Role::Qlink3
                    | Role::Qlink4
                    | Role::Series1
                    | Role::Series2
                    | Role::Series3
                    | Role::Series4
                    | Role::Series5
                    | Role::Series6
                    | Role::Series7
                    | Role::Series8
                    | Role::ControlEdge
            ) {
                continue;
            }
            let c = contrast(on(self.role(r), surface), surface);
            if c < 3.0 {
                out.push(format!(
                    "{} on surface: contrast {c:.1}:1, below 3:1",
                    r.def().key
                ));
            }
        }
        out
    }
}

/// What went wrong in a theme file ([`Theme::load`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The file's line (from 1), or None for the theme as a whole.
    pub line: Option<usize>,
    pub kind: ProblemKind,
    /// What is wrong, naming the key.
    pub text: String,
    /// What was used instead, when something was.
    pub used: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    /// A value that can't be used, a circle of rules or a misplaced line.
    Mistake,
    /// A key this MPFree doesn't know.
    Unknown,
    /// Text or lines too close to what they sit on ([`Theme::check`]).
    HardToRead,
    /// A key themes no longer set (text sizes, `gap`, `pad`, faces): the
    /// line is ignored, and an older theme file still loads.
    Ignored,
    /// Text or dim text under [`FLOOR`] on the page, panels or buttons
    /// ([`Theme::unusable`]): the app won't use the theme.
    Unusable,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(n) = self.line {
            write!(f, "line {n}: ")?;
        }
        f.write_str(&self.text)?;
        if let Some(u) = &self.used {
            write!(f, " ({u})")?;
        }
        Ok(())
    }
}

enum SetError {
    Unknown,
    /// A key themes no longer set ([`sizes::RETIRED_KEYS`]).
    Retired,
    Bad(String),
}

/// Splits on spaces outside brackets (a `track` line's colours).
fn split_top(v: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0i32);
    for ch in v.chars() {
        match ch {
            '(' | '{' => depth += 1,
            ')' | '}' => depth -= 1,
            _ => {}
        }
        if ch.is_whitespace() && depth <= 0 {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Sets one core (non-role) colour.
fn set_core(t: &mut Theme, k: ColorKey, c: Color) {
    match k {
        ColorKey::Bg => t.bg = c,
        ColorKey::Surface => t.surface = c,
        ColorKey::Raised => t.raised = c,
        ColorKey::Outline => t.outline = c,
        ColorKey::Text => t.text = c,
        ColorKey::TextDim => t.text_dim = c,
        ColorKey::TextFaint => t.text_faint = c,
        ColorKey::Accent => t.accent = c,
        ColorKey::Accent2 => t.accent2 = c,
        ColorKey::OnAccent => t.on_accent = c,
        ColorKey::Good => t.good = c,
        ColorKey::Warn => t.warn = c,
        ColorKey::Bad => t.bad = c,
        ColorKey::Track(i) => t.track[i as usize % 8] = c,
        ColorKey::BackdropTo => t.backdrop_to = c,
        ColorKey::BackdropLine => t.backdrop_line = c,
        ColorKey::Role(r) => t.roles[r as usize] = c,
    }
}

/// Every resolved colour into `t` (core fields and role values).
fn apply(t: &mut Theme, got: &HashMap<ColorKey, Color>) {
    for (&k, &c) in got {
        set_core(t, k, c);
    }
}

/// Works out every key in `sources`, each read from its source, the keys
/// it names worked out first; a key missing from `sources` reads `t`'s
/// colour. Keys in a circle are left out of the result and listed with
/// the circle.
fn resolve(
    t: &Theme,
    sources: &HashMap<ColorKey, Expr>,
    light: bool,
) -> (HashMap<ColorKey, Color>, HashMap<ColorKey, String>) {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Working,
        Done,
        Failed,
    }
    struct Cx<'a> {
        t: &'a Theme,
        sources: &'a HashMap<ColorKey, Expr>,
        light: bool,
        state: HashMap<ColorKey, State>,
        got: HashMap<ColorKey, Color>,
        failed: HashMap<ColorKey, String>,
        stack: Vec<ColorKey>,
    }
    fn visit(cx: &mut Cx, k: ColorKey) -> bool {
        match cx.state.get(&k) {
            Some(State::Done) => return true,
            Some(State::Failed) => return false,
            Some(State::Working) => {
                let from = cx.stack.iter().position(|&s| s == k).unwrap_or(0);
                let names: Vec<String> = cx.stack[from..]
                    .iter()
                    .chain(std::iter::once(&k))
                    .map(|k| k.name())
                    .collect();
                let why = format!("goes round in a circle ({})", names.join(" → "));
                for &s in &cx.stack[from..] {
                    cx.failed.entry(s).or_insert_with(|| why.clone());
                }
                return false;
            }
            None => {}
        }
        let Some(e) = cx.sources.get(&k) else {
            cx.got.insert(k, cx.t.color(k));
            cx.state.insert(k, State::Done);
            return true;
        };
        cx.state.insert(k, State::Working);
        cx.stack.push(k);
        let mut deps = Vec::new();
        e.keys(&mut deps);
        let mut ok = true;
        for d in deps {
            if !visit(cx, d) {
                ok = false;
                cx.failed
                    .entry(k)
                    .or_insert_with(|| format!("follows {}, which can't be worked out", d.name()));
            }
        }
        cx.stack.pop();
        if ok {
            let got = &cx.got;
            let c = e.eval(cx.light, &mut |d| got.get(&d).copied().unwrap_or(cx.t.text));
            cx.got.insert(k, c);
            cx.state.insert(k, State::Done);
        } else {
            cx.state.insert(k, State::Failed);
        }
        ok
    }
    let mut cx = Cx {
        t,
        sources,
        light,
        state: HashMap::new(),
        got: HashMap::new(),
        failed: HashMap::new(),
        stack: Vec::new(),
    };
    let mut keys: Vec<ColorKey> = sources.keys().copied().collect();
    keys.sort();
    for k in keys {
        visit(&mut cx, k);
    }
    for k in cx.failed.keys() {
        cx.got.remove(k);
    }
    (cx.got, cx.failed)
}

impl Default for Theme {
    fn default() -> Theme {
        Theme::dark()
    }
}

/// A line without its comment: `#` at the start, or `#` followed by a space
/// or the end of the line (so colours like `#FF2E97` are kept).
fn strip_comment(line: &str) -> &str {
    let b = line.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if c == b'#'
            && (line[..i].trim().is_empty() || b.get(i + 1).is_none_or(|n| n.is_ascii_whitespace()))
        {
            return &line[..i];
        }
    }
    line
}

/// `#RRGGBB` or `#RRGGBBAA`.
pub fn parse_color(v: &str) -> Result<Color, String> {
    crate::roles::parse_hex(v)
}

/// WCAG contrast ratio between two opaque colours (1 to 21).
pub fn contrast(a: Color, b: Color) -> f32 {
    fn lum(c: Color) -> f32 {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    }
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_round_trip_through_text() {
        for name in BUILTIN {
            let t = Theme::builtin(name).unwrap();
            let back = Theme::parse(&t.to_text()).unwrap();
            assert_eq!(back, t, "{name}");
        }
    }

    #[test]
    fn the_theme_files_match_the_builtins() {
        let files = [
            ("default", include_str!("../themes/default.theme")),
            ("slate", include_str!("../themes/slate.theme")),
            ("light", include_str!("../themes/light.theme")),
            ("console", include_str!("../themes/console.theme")),
            ("synthwave", include_str!("../themes/synthwave.theme")),
            ("spaceship", include_str!("../themes/spaceship.theme")),
            ("abletown", include_str!("../themes/abletown.theme")),
            ("stage", include_str!("../themes/stage.theme")),
        ];
        for (name, text) in files {
            assert_eq!(
                Theme::parse(text).unwrap(),
                Theme::builtin(name).unwrap(),
                "themes/{name}.theme is out of date"
            );
        }
        let ex = Theme::parse(include_str!("../themes/example-sunrise.theme")).unwrap();
        assert_eq!(ex.name, "Sunrise");
        assert_eq!(ex.outline, Color::rgb(0xFF6C11).with_alpha(0xAA));
        assert_eq!(ex.backdrop_line, Color::rgb(0xFF6C11).with_alpha(0x66));
        assert_eq!(ex.qlink(0), ex.accent);
        assert!(ex.check().is_empty(), "{:?}", ex.check());
        // The other commented examples: a light one and a dark one, both
        // with nothing hard to read.
        for (text, name, light) in [
            (include_str!("../themes/example-paper.theme"), "Paper", true),
            (
                include_str!("../themes/example-midnight.theme"),
                "Midnight",
                false,
            ),
        ] {
            let ex = Theme::parse(text).unwrap();
            assert_eq!(ex.name, name);
            assert_eq!(ex.is_light(), light, "{name}");
            assert!(ex.check().is_empty(), "{name}: {:?}", ex.check());
        }
    }

    #[test]
    fn builtins_are_readable() {
        for name in BUILTIN {
            let t = Theme::builtin(name).unwrap();
            assert!(t.check().is_empty(), "{name}: {:?}", t.check());
        }
    }

    #[test]
    fn a_file_lists_only_what_it_changes() {
        let t = Theme::parse("# mine\n#no space\nbase = synthwave\nname = Midnight\naccent = #FF6C11  # orange\ncorners = chamfer\n")
            .unwrap();
        assert_eq!(t.name, "Midnight");
        assert_eq!(t.accent, Color::rgb(0xFF6C11));
        assert_eq!(t.corners, Corners::Chamfer);
        assert_eq!(t.accent2, Theme::synthwave().accent2);
        assert_eq!(
            Theme::parse("name = Mine\nbase = console").unwrap_err(),
            "theme line 2: base must come first"
        );
    }

    #[test]
    fn mistakes_name_the_line() {
        assert_eq!(
            Theme::parse("accent = blue").unwrap_err(),
            "theme line 1: accent: expected a colour (#RRGGBB, {name}, mix(), alpha() or light_dark()), got \"blue\""
        );
        assert_eq!(
            Theme::parse("\nfoo = 1").unwrap_err(),
            "theme line 2: unknown key \"foo\""
        );
        assert!(Theme::parse("base = vaporwave")
            .unwrap_err()
            .contains("no built-in theme"));
        assert_eq!(
            Theme::parse("surface = #11223380").unwrap().surface,
            Color::rgb(0x112233).with_alpha(0x80)
        );
    }

    #[test]
    fn stage_keeps_every_word_at_seven_to_one_and_its_edges_strong() {
        // Touch A9: the theme for strong or coloured light.
        let t = Theme::stage();
        assert!(t.check().is_empty(), "{:?}", t.check());
        let panels = [t.bg, t.panel(), t.raised];
        for (what, ink) in [
            ("text", t.text),
            ("text_dim", t.text_dim),
            ("text_faint", t.text_faint),
        ] {
            for p in panels {
                let r = contrast(ink, p);
                assert!(r >= 7.0, "{what} on {p:?}: {r:.2}");
            }
        }
        // Panels a big step apart, and the edge 7:1 on them.
        assert!(contrast(t.raised, t.panel()) >= 1.4);
        assert!(contrast(t.role(Role::ControlEdge), t.panel()) >= 7.0);
        assert!(contrast(t.on_accent, t.accent) >= 7.0);
    }

    #[test]
    fn high_contrast_puts_every_word_at_seven_to_one_in_every_theme() {
        // Touch A10: Prefs' High contrast over any built-in theme.
        for name in BUILTIN {
            let base = Theme::builtin(name).unwrap();
            let t = base.high_contrast();
            assert!(t.check().is_empty(), "{name}: {:?}", t.check());
            assert_eq!(t.words, HIGH_WORDS);
            let panel = t.panel();
            let raised = over(t.raised, panel);
            for (what, ink) in [
                ("text", t.text),
                ("text_dim", t.text_dim),
                ("text_faint", t.text_faint),
            ] {
                for p in [t.bg, panel, raised] {
                    let r = contrast(ink, p);
                    assert!(r >= HIGH_WORDS, "{name}: {what} on {p:?}: {r:.2}");
                }
            }
            let edge = over(t.role(Role::ControlEdge), panel);
            assert!(contrast(edge, panel) >= HIGH_EDGE, "{name}: edge");
            let accent = over(t.accent, panel);
            assert!(contrast(t.on_accent, accent) >= HIGH_WORDS, "{name}");
            assert!(
                contrast(t.on_picked(), over(t.picked(), panel)) >= HIGH_WORDS,
                "{name}"
            );
            // Words in a colour of their own on the theme's own fills.
            for c in t.track.iter().chain([&t.good, &t.warn, &t.bad]) {
                for p in [panel, raised] {
                    let r = contrast(t.readable(*c, p), p);
                    assert!(r >= HIGH_WORDS, "{name}: {c:?} on {p:?}: {r:.2}");
                }
            }
            // It still looks like itself: its colours its own, the accent
            // moved only where its words couldn't reach 7:1 on it.
            assert_eq!(t.track, base.track, "{name}");
            if contrast(base.on_accent, base.accent) >= HIGH_WORDS {
                assert_eq!(t.accent, base.accent, "{name}");
            }
            assert_eq!(t.name, base.name, "{name}");
            // And under it again, nothing moves.
            assert_eq!(t.high_contrast(), t, "{name}");
        }
        // Stage already meets it: its colours come back as they were.
        let stage = Theme::stage();
        let high = stage.high_contrast();
        assert_eq!(
            (high.bg, high.surface, high.raised, high.text, high.text_dim),
            (
                stage.bg,
                stage.surface,
                stage.raised,
                stage.text,
                stage.text_dim
            )
        );
        assert_eq!(high.text_faint, stage.text_faint);
        assert_eq!(high.role(Role::ControlEdge), stage.role(Role::ControlEdge));
    }

    #[test]
    fn low_contrast_is_reported() {
        let t = Theme::parse("text = #787878").unwrap();
        assert!(
            t.check().iter().any(|w| w.starts_with("text on surface")),
            "{:?}",
            t.check()
        );
    }

    #[test]
    fn every_built_in_theme_keeps_the_colours_its_screens_drew() {
        // Phase 0 of the theme plan changes no pixel: each role is the
        // colour the screens it replaces drew before. Light, Slate,
        // AbleTown and Stage came later, and Synthwave was redone on 22 Nov.
        for name in BUILTIN
            .into_iter()
            .filter(|&n| !matches!(n, "light" | "slate" | "synthwave" | "abletown" | "stage"))
        {
            let t = Theme::builtin(name).unwrap();
            assert_eq!(t.record(), Color::rgb(0xFF4D5E), "{name}");
            assert_eq!(
                (0..4).map(|i| t.qlink(i)).collect::<Vec<_>>(),
                [0x6EA8FE, 0x3DDC97, 0xFFC145, 0xD46CFF]
                    .map(Color::rgb)
                    .to_vec(),
                "{name}"
            );
            assert_eq!(t.role(Role::TextInverse), t.bg, "{name}");
            assert_eq!(t.role(Role::Highlight), Color::rgb(0xFFFFFF), "{name}");
            assert_eq!(t.role(Role::Shadow), Color::rgb(0), "{name}");
            let eq = [
                0x6EA8FE, 0x3DDC97, 0xFFC145, 0xD46CFF, 0xFF8A65, 0x4FC3C9, 0xF06292, 0xAED581,
            ];
            for (i, c) in eq.iter().enumerate() {
                assert_eq!(t.series(i), Color::rgb(*c), "{name} series {i}");
            }
        }
    }

    #[test]
    fn colours_can_follow_and_mix_others() {
        let t = Theme::parse(
            "base = default\n\
             accent = #FF6C11\n\
             accent2 = {accent}\n\
             outline = alpha({accent}, 40%)\n\
             raised = mix(surface, {text}, 10%)\n\
             track = {accent} mix({good}, #000000, 20%) #112233\n\
             track.8 = {bad}\n",
        )
        .unwrap();
        assert_eq!(t.accent2, Color::rgb(0xFF6C11));
        assert_eq!(t.outline, Color::rgb(0xFF6C11).with_alpha(102));
        assert_eq!(t.raised, t.surface.mix(t.text, 0.1));
        assert_eq!(t.track[0], t.accent);
        assert_eq!(t.track[1], t.good.mix(Color::rgb(0), 0.2));
        assert_eq!(t.track[2], Color::rgb(0x112233));
        assert_eq!(t.track[3], t.accent, "a short list repeats");
        assert_eq!(t.track[7], t.bad, "track.8 wins over the list");
        // A colour may follow one set further down the file.
        let t = Theme::parse("accent2 = {accent}\naccent = #00FF00\n").unwrap();
        assert_eq!(t.accent2, Color::rgb(0x00FF00));
    }

    #[test]
    fn roles_follow_their_rules_until_a_theme_sets_them() {
        // Default's Q-Links are its first four tracks, by rule: new track
        // colours move them too.
        let t = Theme::parse("track = #112233 #445566 #778899 #AABBCC").unwrap();
        assert_eq!(t.qlink(0), Color::rgb(0x112233));
        assert_eq!(t.qlink(3), Color::rgb(0xAABBCC));
        // Inverse text follows bg.
        let t = Theme::parse("bg = #202020").unwrap();
        assert_eq!(t.role(Role::TextInverse), Color::rgb(0x202020));
        // A role set in the file, to a colour or a rule.
        let t = Theme::parse("qlink.2 = #00FF00\nrecord = mix({bad}, {text}, 10%)").unwrap();
        assert_eq!(t.qlink(1), Color::rgb(0x00FF00));
        assert_eq!(t.record(), t.bad.mix(t.text, 0.1));
        // light_dark() follows the mode, worked out from bg and text.
        let light = "bg = #F0F0F0\nsurface = #FFFFFF\nraised = #E0E0E0\ntext = #101010\n\
                     text_dim = #404040\naccent = #2050C0\non_accent = #FFFFFF\n";
        let t = Theme::parse(light).unwrap();
        assert!(t.is_light());
        assert_eq!(
            t.role(Role::Shadow),
            Theme::dark().role(Role::Shadow),
            "kept from base"
        );
        let t = Theme::parse(&format!("{light}shadow = light_dark({{text}}, {{bg}})")).unwrap();
        assert_eq!(t.role(Role::Shadow), t.text);
        let t = Theme::parse(&format!(
            "{light}mode = dark\nshadow = light_dark({{text}}, {{bg}})"
        ))
        .unwrap();
        assert_eq!(t.role(Role::Shadow), t.bg);
    }

    #[test]
    fn a_circle_of_colours_is_a_mistake_that_names_its_lines() {
        let (t, problems) = Theme::load("accent = {accent2}\naccent2 = {accent}\ngood = #00FF00\n");
        let mistakes: Vec<String> = problems
            .iter()
            .filter(|p| p.kind == ProblemKind::Mistake)
            .map(|p| p.to_string())
            .collect();
        assert_eq!(mistakes.len(), 2, "{mistakes:?}");
        assert!(
            mistakes[0].starts_with("line 1: accent: goes round in a circle"),
            "{mistakes:?}"
        );
        assert!(
            mistakes[1].starts_with("line 2: accent2: goes round in a circle"),
            "{mistakes:?}"
        );
        // Both keep the base's colours; the rest of the file still counts.
        assert_eq!(
            (t.accent, t.accent2),
            (Theme::dark().accent, Theme::dark().accent2)
        );
        assert_eq!(t.good, Color::rgb(0x00FF00));
        // A role in a circle takes its usual rule.
        let (t, problems) = Theme::load("qlink.1 = {qlink.2}\nqlink.2 = {qlink.1}\n");
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert_eq!(t.qlink(0), t.track[0]);
        let mut t = Theme::dark();
        assert!(t
            .set("qlink.1", "{qlink.1}")
            .unwrap_err()
            .contains("circle"));
        assert_eq!(t, Theme::dark(), "a refused rule changes nothing");
    }

    #[test]
    fn load_keeps_going_past_mistakes_and_says_what_it_used() {
        let text = "base = synthwave\n\
                    name = Dusk\n\
                    accent = blue\n\
                    glow = lots\n\
                    sparkle = 3\n\
                    good = #00FF00\n\
                    base = console\n\
                    track = #112233 nope\n\
                    just some words\n";
        let (t, problems) = Theme::load(text);
        let lines: Vec<String> = problems.iter().map(|p| p.to_string()).collect();
        assert_eq!(t.name, "Dusk");
        assert_eq!(t.accent, Theme::synthwave().accent);
        assert_eq!(t.glow, Theme::synthwave().glow);
        assert_eq!(t.track, Theme::synthwave().track);
        assert_eq!(t.good, Color::rgb(0x00FF00));
        assert_eq!(
            lines,
            [
                "line 3: accent: expected a colour (#RRGGBB, {name}, mix(), alpha() or light_dark()), got \"blue\" (kept synthwave's #FF2E97)",
                "line 4: glow: expected 0 to 255, got \"lots\" (kept synthwave's value)",
                "line 5: unknown key \"sparkle\" (skipped the line)",
                "line 7: base must come first (kept synthwave as the base)",
                "line 8: track: expected a colour (#RRGGBB, {name}, mix(), alpha() or light_dark()), got \"nope\" (kept synthwave's track colours)",
                "line 9: expected key = value, got \"just some words\" (skipped the line)",
            ]
        );
        assert_eq!(problems[2].kind, ProblemKind::Unknown);
        // The strict reading stops at the first.
        assert!(Theme::parse(text)
            .unwrap_err()
            .starts_with("theme line 3: accent:"));
        // Hard-to-read colours are listed after, as warnings, and don't
        // stop the strict reading (text at 3.1:1 to 4.2:1: over the floor).
        let (_, problems) = Theme::load("text = #787878\nqlink.3 = #1A1F2A\n");
        assert!(problems
            .iter()
            .all(|p| p.kind == ProblemKind::HardToRead && p.line.is_none()));
        assert!(
            problems
                .iter()
                .any(|p| p.text.starts_with("text on surface")),
            "{problems:?}"
        );
        assert!(
            problems
                .iter()
                .any(|p| p.text.starts_with("qlink.3 on surface")),
            "{problems:?}"
        );
        assert!(Theme::parse("text = #787878\nqlink.3 = #1A1F2A\n").is_ok());
    }

    #[test]
    fn to_text_writes_roles_as_rules_and_reads_them_back() {
        let t = Theme::parse("accent = #FF6C11\nqlink.1 = mix({accent}, {text}, 25%)").unwrap();
        let text = t.to_text();
        assert!(
            text.contains("qlink.1       = mix({accent}, {text}, 25%)\n"),
            "{text}"
        );
        assert!(text.contains("qlink.2       = {track.2}\n"), "{text}");
        assert!(text.contains("mode          = auto\n"), "{text}");
        assert_eq!(Theme::parse(&text).unwrap(), t);
    }

    /// Text sizes, spacing and faces are the layout's (owner, 22 Nov): every
    /// theme has them, and a theme file that sets them, as files from before
    /// did, still loads with each line noted and ignored.
    #[test]
    fn every_built_in_theme_is_over_the_floor() {
        for name in BUILTIN {
            let t = Theme::builtin(name).unwrap();
            assert_eq!(t.unusable(), None, "{name}");
        }
    }

    #[test]
    fn a_theme_no_one_could_read_is_refused() {
        // Text the colour of the panels: Prefs > Appearance couldn't be
        // read to pick another theme.
        let text = "name = Fog\ntext = #151922\n";
        let (t, problems) = Theme::load(text);
        assert_eq!(t.name, "Fog");
        let p = problems
            .iter()
            .find(|p| p.kind == ProblemKind::Unusable)
            .expect("unusable");
        assert_eq!(p.line, None);
        assert!(
            p.text.contains("text on panels (surface) 1.0:1"),
            "{}",
            p.text
        );
        assert!(
            p.text.ends_with("under the 3:1 every theme must reach"),
            "{}",
            p.text
        );
        let e = Theme::parse(text).unwrap_err();
        assert!(
            e.starts_with("nothing could be read: text on the page (bg)"),
            "{e}"
        );
        // Dim text counts too, and so do see-through panels, measured as
        // they show over the page.
        assert!(Theme::parse("text_dim = #2A3040\n").is_err());
        assert!(Theme::parse("surface = #E9ECF2F0\n").is_err());
        // Hard to read but over the floor: it loads, with its warnings.
        let t = Theme::parse("text = #787878\n").unwrap();
        assert_eq!(t.unusable(), None);
        assert!(!t.check().is_empty());
    }

    #[test]
    fn sizes_spacing_and_faces_are_the_same_in_every_theme() {
        for name in BUILTIN {
            let t = Theme::builtin(name).unwrap();
            assert_eq!((t.gap, t.pad), (sizes::GAP, sizes::PAD), "{name}");
            assert_eq!(
                [
                    t.size_brand,
                    t.size_title,
                    t.size_body,
                    t.size_small,
                    t.size_mono
                ],
                [
                    sizes::SIZE_BRAND,
                    sizes::SIZE_TITLE,
                    sizes::SIZE_BODY,
                    sizes::SIZE_SMALL,
                    sizes::SIZE_MONO
                ],
                "{name}"
            );
            assert_eq!(
                (t.face_body, t.face_title),
                (sizes::FACE_BODY, sizes::FACE_TITLE)
            );
            for key in sizes::RETIRED_KEYS {
                assert!(
                    !t.to_text().contains(&format!("\n{key} ")),
                    "{name} writes {key}"
                );
            }
        }
        let old = "base = console\naccent = #FF6C11\ngap = 10\npad = 12\nsize_body = 16\n\
                   size_small = 13\nface_body = mono\n";
        let (t, problems) = Theme::load(old);
        assert_eq!(t.accent, Color::rgb(0xFF6C11));
        assert_eq!(
            (t.gap, t.pad, t.size_body, t.size_small),
            (12, 14, 17.0, 14.0)
        );
        assert_eq!(t.face_body, FontId::Sans);
        let ignored: Vec<usize> = problems
            .iter()
            .filter(|p| p.kind == ProblemKind::Ignored)
            .filter_map(|p| p.line)
            .collect();
        assert_eq!(ignored, vec![3, 4, 5, 6, 7], "{problems:?}");
        assert!(problems[0]
            .to_string()
            .contains("no theme can move a control"));
        assert_eq!(Theme::parse(old).unwrap(), t, "an old file still loads");
    }
}
