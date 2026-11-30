//! The Play page (layout spec, "A new Play page"; Jay 09:34Z to 10:16Z): the
//! home for finger drumming, live looping and making beats. The big pads
//! are gone, because the MPC has them; the screen shows what they can't.
//!
//! Each view is laid out exactly as Jay's approved mockups F to I
//! (/mnt/project-files/hello-mpc/play-mockups/source/src/main.rs, `views`):
//!
//! - the frame, the same in every view: the transport card (84 px), the
//!   view under it, and beside them, from under the top bar to the hint
//!   line, the master meter (52 px, its scale on the meter) and the four
//!   Q-Link cards (128 px) next to the MPC's Q-Link knobs, all 8 px apart
//!   and 8 px from the screen's edge (the touch design set, tab 3: the
//!   room goes to the steps, the throws and the XY pad);
//! - **All** (home, F): the loop row (every loop, [`crate::loop_row`]),
//!   the pattern (six rows of 44 px steps), and the throws beside the XY
//!   pad in a bottom row without titles;
//! - **Beats** (G), the Sequencer tab's Steps: the whole pattern, then
//!   (unless Play's options turn it off) the Your timing strip, then the
//!   throws.
//!
//! The Loop view (H) is gone since the looper redesign's step 5 (Jay, 17
//! Nov 22:51Z): the loop row shows every loop on All, and the Looper tab
//! is where a loop is shaped. So Play has one view, and its transport card
//! has the bar dots where the All | Loop switch was.
//!
//! The Drum view (I) is gone since 13 Nov: Jay folded its timing into
//! Beats as a strip after live test 3 ("Fold timing into Beats, drop
//! Drum").
//!
//! No view has a pads panel since 12 Nov (Jay's pick A, 15:45Z): the
//! pattern, the loop and your timing take its room, and the pads have
//! their own tab. The panels are in `play_widgets`. The arp's panel goes
//! into the same frame ([`framed`]) and takes the view. NOTE REPEAT's slim
//! strip takes the top of the view's first panel
//! ([`PlayView::quick_layout`]), so nothing else moves when it comes and
//! goes.

use crate::mixing::{self, PlayFx, PlayLevels, ThrowFx};
use crate::play_widgets::{
    BankHead, Lane, Marks, RecChip, RecState, StepGrid, Throw, Throws, TimedHit, TransportLook,
    XyPad, YourTiming,
};
use crate::time::{HitInfo, NoteValue, StepAction, StepsData, LINE, STEP_TICKS};
use mpfree_arp::scale::pads::PadLayout;
use mpfree_arp_ui::view as arp_view;
use mpfree_fx::ids::mixer as mixer_ids;
use mpfree_fx::StripId;
use mpfree_node::{Curve, ParamInfo};
use mpfree_play::mpfree_param::RelAddr;
use mpfree_sampler_ui::wave_tab::pad_label;
use mpfree_seq::steps::{Change, Step, PAGE};
use mpfree_seq::{Cond, Join};
use mpfree_time_ui::view::TransportInfo;
use mpfree_transport::time::{Tick, PPQ};
use mpfree_transport::State;
use mpfree_ui::draw;
use mpfree_ui::qlink::{QLinkCard, COLUMN_WIDTH, MASTER_WIDTH};
use mpfree_ui::sizes::SIZE_FLOOR;
use mpfree_ui::text::{Align, FontId};
use mpfree_ui::{Color, EventKind, PaintCx, Rect, Tone, Touch, Widget};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Widget names on the page. The loop row is [`crate::loop_row`]'s.
pub const TRANSPORT: &str = "play-transport";
pub const MASTER: &str = "master";
pub const QLINKS: &str = "qlinks";
pub const PADS: &str = "pads";
pub const STEPS: &str = "steps";
pub const THROWS: &str = "throws";
pub const XY: &str = "xy";
/// The page with the XY pad full screen, under the transport card and
/// beside the master bar and the Q-Links (SHIFT + NEXT SEQ, the button
/// combos Joshi approved on 19 Nov 2026, as the MPC's XYFX).
pub const XY_FULL_PAGE: &str = "Play · XY";
pub const TIMING: &str = "play-timing";
/// The step inspector under the pattern on Beats, in the throws' place
/// while a step is held or picked (sequencer mockup A).
pub const INSPECTOR: &str = "step-inspector";
/// The pads heading on the Synth tab, over its presets: always the synth.
pub const SYNTH_PADS_HEAD: &str = "synth-pads-head";
/// Its height: a fingertip's, since it is the Play on the pads button while
/// the selected track's instrument is a kit ([`PadsBar::play`]).
pub const SYNTH_PADS_HEAD_H: i32 = 48;

/// The Sequencer's switch: Steps (Beats' pages) and Notes (the note
/// editor).
pub const SEQ_SWITCH: [&str; 2] = ["Steps", "Notes"];
/// The Sequencer switch's Notes.
pub const SEQ_NOTES: usize = 1;
/// Beats with the Your timing strip (Play's options, Timing strip On).
pub const BEATS_TIMING_PAGE: &str = "Play · Beats · timing";
/// Beats with a step held or picked: the step inspector in the throws'
/// place, without and with the timing strip.
pub const BEATS_STEP_PAGE: &str = "Play · Beats · step";
pub const BEATS_TIMING_STEP_PAGE: &str = "Play · Beats · timing · step";
/// The Your timing strip's height in Beats.
pub const TIMING_STRIP_H: i32 = 72;
/// The transport card's height.
pub const TRANSPORT_H: i32 = 84;
/// The space between the frame's panels and around it (12 px, the theme's
/// gap, elsewhere).
pub const FRAME_GAP: i32 = 8;
/// All's bottom row: the throws and the XY pad, with the hint line kept
/// under it (the touch design set, tab 3, Persistent hints).
pub const BOTTOM_H: i32 = 78;
/// All's bottom row without the hint line (Prefs' Hints away from
/// Persistent): the line's 26 px and its gap go to the throws and the pad.
pub const BOTTOM_BARE_H: i32 = BOTTOM_H + 26 + FRAME_GAP;
/// The XY pad's width in All's bottom row, its chip's column included.
pub const XY_W: i32 = 340;

/// The views in Play's frame: Play's own (All) and the Sequencer tab's
/// Steps (Beats' pages).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayView {
    #[default]
    All,
    Beats,
}

impl PlayView {
    pub const ALL: [PlayView; 2] = [PlayView::All, PlayView::Beats];

    pub fn name(self) -> &'static str {
        match self {
            PlayView::All => "All",
            PlayView::Beats => "Steps",
        }
    }

    /// The view's page in the `Ui`. All, the home view, is "Play", as
    /// before.
    pub fn page(self) -> &'static str {
        match self {
            PlayView::All => "Play",
            PlayView::Beats => "Play · Beats",
        }
    }

    /// The page showing for this view: Beats has a second page with the
    /// Your timing strip, for when `timing` (Play's options) is on, and
    /// with `step` (a step held or picked) a page with the step inspector
    /// in the throws' place, so nothing else moves.
    pub fn page_with(self, timing: bool, step: bool) -> &'static str {
        match (self, timing, step) {
            (PlayView::Beats, true, true) => BEATS_TIMING_STEP_PAGE,
            (PlayView::Beats, false, true) => BEATS_STEP_PAGE,
            (PlayView::Beats, true, false) => BEATS_TIMING_PAGE,
            _ => self.page(),
        }
    }

    /// The view under the transport card, as the mockups lay it out. With
    /// `band`, NOTE REPEAT's strip takes the top of the first panel, so
    /// nothing else moves. Without the `line` (All only), the bottom row
    /// takes its room.
    fn body(self, band: bool, timing: bool, line: bool) -> String {
        let first = |slot: &str| {
            if band {
                format!("col({}:{}, {slot}:*):*", arp_view::MINI, arp_view::MINI_H)
            } else {
                format!("{slot}:*")
            }
        };
        let row = crate::loop_row::LOOP_ROW;
        match self {
            PlayView::All => format!(
                "{row}:150, {}, row({THROWS}:*, {XY}:{XY_W}):{}",
                first(STEPS),
                if line { BOTTOM_H } else { BOTTOM_BARE_H }
            ),
            PlayView::Beats if timing => {
                format!("{}, {TIMING}:{TIMING_STRIP_H}, {THROWS}:196", first(STEPS))
            }
            PlayView::Beats => format!("{}, {THROWS}:196", first(STEPS)),
        }
    }

    pub fn layout(self) -> String {
        self.layout_for(false)
    }

    /// The layout of [`PlayView::page_with`]`(timing, false)`.
    pub fn layout_for(self, timing: bool) -> String {
        frame(&self.body(false, timing, true))
    }

    /// The layout of Play's own view (All) with or without the hint
    /// `line` (Prefs' Hints: only Persistent keeps it on Play). Beats
    /// always keeps it.
    pub fn layout_lined(self, line: bool) -> String {
        let line = line || self != PlayView::All;
        frame_lined(&self.body(false, false, line), line)
    }

    /// Beats' layout with the step inspector in the throws' place (the
    /// same height), with or without the timing strip.
    pub fn step_layout(timing: bool) -> String {
        PlayView::Beats
            .layout_for(timing)
            .replace(&format!("{THROWS}:196"), &format!("{INSPECTOR}:196"))
    }

    /// Beats with Continue open (composing step 4): the bar strip in the
    /// timing strip's place and the Continue panel in the throws' (the
    /// step editor's), whether the timing strip is on or not.
    pub fn continue_layout() -> String {
        use crate::steps_continue::{BARS, BARS_H, PANEL, PANEL_H};
        frame(&format!("{STEPS}:*, {BARS}:{BARS_H}, {PANEL}:{PANEL_H}"))
    }

    /// The view while NOTE REPEAT is held or pads are latched.
    pub fn quick_layout(self) -> String {
        self.quick_layout_for(false, true)
    }

    /// [`PlayView::quick_layout`] with or without the timing strip, and
    /// on All with or without the hint `line`.
    pub fn quick_layout_for(self, timing: bool, line: bool) -> String {
        let line = line || self != PlayView::All;
        frame_lined(&self.body(true, timing, line), line)
    }
}

/// The Play frame around `body` (one or more panels, top to bottom): the
/// transport card over it, the master meter and the Q-Link cards beside,
/// [`FRAME_GAP`] apart.
pub fn frame(body: &str) -> String {
    frame_lined(body, true)
}

/// [`frame`] with or without the hint line at its foot. Without it, the
/// panels reach the frame's bottom edge, and what the line would say shows
/// over the bottom row (Prefs' Hints; `hints.rs`).
pub fn frame_lined(body: &str, line: bool) -> String {
    let foot = if line { ", hint:26" } else { "" };
    format!(
        "gap{FRAME_GAP}(col(header:60, row(col({TRANSPORT}:{TRANSPORT_H}, {body}):*, \
             {MASTER}:{MASTER_WIDTH}, {QLINKS}:{COLUMN_WIDTH}):*{foot}))"
    )
}

/// The layout of [`XY_FULL_PAGE`]: the XY pad takes the whole view, with
/// Hold, Let go and Setup under it (layout spec 4o).
pub fn xy_full_layout() -> String {
    use crate::xy_widgets::{XY_BAR, XY_BAR_H};
    frame(&format!("{XY}:*, {XY_BAR}:{XY_BAR_H}"))
}

/// The layout of Setup for a layout of yours: it takes the whole view
/// (layout spec 4o).
pub fn xy_setup_layout() -> String {
    frame(&format!("{}:*", crate::xy_setup::XY_SETUP))
}

/// A layout written for the old Play page, `col(header:60, BODY, hint:26)`,
/// in the frame: the arp's panel and band. When BODY is the pads beside a
/// column (`row(pads:*, col(...):W):*`), the column takes the whole view:
/// Play has no pads panel (Jay, 12 Nov 15:45Z). A layout already in the
/// frame comes back as it is.
pub fn framed(layout: &str) -> String {
    if layout.contains(TRANSPORT) {
        return layout.to_string();
    }
    let Some(body) = layout
        .strip_prefix("col(header:60, ")
        .and_then(|r| r.strip_suffix(", hint:26)"))
    else {
        return layout.to_string();
    };
    let side = body
        .strip_prefix("row(pads:*, ")
        .and_then(|r| r.strip_suffix("):*"))
        .and_then(|r| r.rsplit_once(':'));
    match side {
        Some((column, width)) if width.parse::<i32>().is_ok() => frame(&format!("{column}:*")),
        _ => frame(body),
    }
}

/// The Synth tab's layout with the pads heading, and its switch, over the
/// presets (Jay, 12:22Z: the switch on Play and on the Synth tab).
pub fn synth_with_pads(layout: &str) -> String {
    let (slot, presets) = (
        mpfree_synth_ui::view::PRESETS_SLOT,
        mpfree_synth_ui::view::PRESETS,
    );
    layout.replacen(
        slot,
        &format!("col({SYNTH_PADS_HEAD}:{SYNTH_PADS_HEAD_H}, {presets}:*):*"),
        1,
    )
}

// ---------------------------------------------------------------- pads bar

/// While the synth has the pads: the bank playing's layout, whether a
/// scale is picked (In key needs one), and the bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SynthPads {
    pub layout: PadLayout,
    pub scale: bool,
    pub bank: usize,
}

/// The pads panel's heading line: what the pads play, and while the synth
/// has them, the Chromatic | In key switch. A tap on a half gives `Tab(0)`
/// (Chromatic) or `Tab(1)` (In key).
///
/// On the Synth tab, while the selected track's instrument is a kit, the
/// bar is the **Play Poly on the pads** button instead ([`PadsBar::play`];
/// Jay's device notes, 20 Nov 2026; app/pads_focus.rs): a tap anywhere on
/// it gives `Tab(PLAY_TAP)`. While the synth is chosen for the pads it
/// reads "Follow track" ([`PadsBar::playing`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadsBar {
    /// "PADS · BANK A · BOOM BAP", "SYNTH · BANK B · C3 TO D#4".
    pub title: String,
    pub synth: Option<SynthPads>,
    /// "Play Poly on the pads", with its second line ("Track 1 keeps its
    /// kit"): the bar is that button.
    pub play: Option<(String, String)>,
    /// The synth is chosen for the pads: the button (Follow track) is
    /// raised and outlined, with a stop square, rather than the accent
    /// with a play triangle.
    pub playing: bool,
}

/// The event a tap on [`PadsBar::play`] gives.
pub const PLAY_TAP: usize = 2;

/// The switch's halves, in tap order.
pub const LAYOUT_SWITCH: [&str; 2] = ["Chromatic", "In key"];
const PILL_W: i32 = 184;

impl PadsBar {
    /// The switch's two halves in the bar's rectangle `r`.
    pub fn halves(r: Rect) -> [Rect; 2] {
        let pill = Rect::new(
            r.right() - PILL_W,
            r.y + 1,
            PILL_W.min(r.w),
            (r.h - 2).max(0),
        );
        let w = pill.w / 2;
        [
            Rect::new(pill.x, pill.y, w, pill.h),
            Rect::new(pill.x + w, pill.y, pill.w - w, pill.h),
        ]
    }
}

impl Widget for PadsBar {
    fn paint(&self, cx: &mut PaintCx, r: Rect) {
        let t = cx.theme.clone();
        cx.canvas.fill_rect(r, t.bg);
        if let Some((what, why)) = &self.play {
            // The button: the accent and a play triangle, or while the
            // synth is on the pads, raised with the accent's outline and a
            // stop square; two lines either way.
            let ink = if self.playing {
                cx.canvas.fill_round_rect(r, t.radius, t.raised);
                cx.canvas.stroke_round_rect(r, t.radius, 2, t.accent);
                t.text
            } else {
                cx.canvas.fill_round_rect(r, t.radius, t.accent);
                t.on_accent
            };
            let (tx, ty) = ((r.x + 18) as f32, (r.y + r.h / 2) as f32);
            if self.playing {
                cx.canvas.fill_round_rect(
                    Rect::new(r.x + 18, r.y + r.h / 2 - 6, 12, 12),
                    2,
                    t.accent,
                );
            } else {
                let mut tri = mpfree_ui::Shape::new(r);
                tri.polyline(
                    &[
                        (tx, ty - 7.0),
                        (tx + 11.0, ty),
                        (tx, ty + 7.0),
                        (tx, ty - 7.0),
                    ],
                    2.5,
                );
                tri.draw(cx.canvas, ink);
            }
            let words = Rect::new(r.x + 40, r.y + 4, r.w - 44, r.h - 8);
            let (top, bottom) = words.take_top(words.h * 11 / 20);
            cx.text(FontId::Bold, t.size_small, top, Align::Left, ink, what);
            cx.text(FontId::Sans, SIZE_FLOOR, bottom, Align::Left, ink, why);
            return;
        }
        let line = r.inset_xy(4, 0);
        let Some(s) = self.synth else {
            cx.text(
                FontId::Bold,
                t.size_small,
                line,
                Align::Left,
                t.text_dim,
                &self.title.to_uppercase(),
            );
            return;
        };
        let halves = PadsBar::halves(r);
        let title = Rect::new(line.x, line.y, (halves[0].x - 8 - line.x).max(0), line.h);
        // Over the Synth tab's narrow presets column the switch alone says it.
        if title.w >= 56 {
            cx.text(
                FontId::Bold,
                t.size_small,
                title,
                Align::Left,
                t.text_dim,
                &self.title.to_uppercase(),
            );
        }
        let pill = Rect::new(
            halves[0].x,
            halves[0].y,
            halves[0].w + halves[1].w,
            halves[0].h,
        );
        cx.canvas.fill_round_rect(pill, pill.h / 2, t.raised);
        let on = match s.layout {
            PadLayout::Chromatic => Some(0),
            PadLayout::InKey => Some(1),
            PadLayout::Chords => None,
        };
        for (i, (half, name)) in halves.iter().zip(LAYOUT_SWITCH).enumerate() {
            let lit = on == Some(i);
            if lit {
                cx.canvas
                    .fill_round_rect(half.inset(2), (half.h - 4) / 2, t.picked());
            }
            let ink = if lit {
                t.ink_on(t.picked())
            } else if i == 1 && !s.scale {
                t.text_faint
            } else {
                t.text_dim
            };
            cx.text(
                if lit { FontId::Bold } else { FontId::Sans },
                t.size_small,
                *half,
                Align::Center,
                ink,
                name,
            );
        }
    }

    fn targets(&self, r: Rect) -> Vec<mpfree_ui::Target> {
        if let Some((what, _)) = &self.play {
            return vec![mpfree_ui::Target::tap("play", PLAY_TAP, what.clone(), r)];
        }
        if self.synth.is_none() {
            return Vec::new();
        }
        PadsBar::halves(r)
            .iter()
            .enumerate()
            .map(|(i, h)| mpfree_ui::Target::tap("layout", i, ["Chromatic", "In key"][i], *h))
            .collect()
    }

    fn touch(&mut self, _f: u64, phase: Touch, x: i32, y: i32, r: Rect) -> Option<EventKind> {
        if phase != Touch::Down {
            return None;
        }
        if self.play.is_some() {
            return Some(EventKind::Tab(PLAY_TAP));
        }
        self.synth?;
        PadsBar::halves(r)
            .iter()
            .position(|h| h.contains(x, y))
            .map(EventKind::Tab)
    }
}

// ---------------------------------------------------------------- the page

/// What the Play page's Q-Links turn. The set depends on the view (and in
/// Beats, on a step being picked); [`PlayPage::knobs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Swing,
    /// The pad hit last: its tuning (the Sample tab's).
    Tune,
    DrumsFilter,
    DrumsSend,
    /// The step picked in Beats, or the step pads held (their Step bank).
    Velocity,
    Length,
    Nudge,
    Chance,
    /// The step pads held, after Q-LINK (their Trig bank): the trig
    /// condition, the ratchet and the nudge in ticks.
    Cond,
    Ratchet,
    NudgeTicks,
    /// A step of the synth's line (STEP SEQ on the synth): its notes move
    /// along the pads, the chord keeping its shape (`Change::Note`).
    Note,
    /// The Trig bank's fourth (S6): a ratchet's velocity ramp, its last
    /// hit's velocity less its first's.
    Ramp,
    /// No Q-Link of its own: the inspector's Tie / Slide chip (S6's
    /// `Note::join`), a tap steps it.
    Join,
    /// The step pads held, Q-LINK twice (their Sound bank): knob `k` of
    /// [`PlayPage::sound_bank`], a lock on the held steps.
    Sound(u8),
    /// 16 Levels' Transpose (sequencer S4): the armed track's live
    /// transpose, two octaves (or 24 notes of the key) either way, in
    /// Tune's place.
    Transpose,
}

impl Knob {
    /// The mixer value MIDI Learn takes for this knob (SHIFT + a touch on
    /// its Q-Link card), as the mixer's Faders look learns it: a send or a
    /// level of a strip. None for a knob that turns no strip value (swing,
    /// tune, transpose, the DJ filters, which are the Perform FX insert,
    /// and a step's values).
    pub fn learn_addr(self) -> Option<mpfree_play::mpfree_param::ParamAddr> {
        use mpfree_play::mpfree_param::{Owner, ParamAddr};
        let (strip, param) = match self {
            Knob::DrumsSend => (
                StripId::Track(mixing::DRUMS),
                mixer_ids::send(mixing::DELAY_RETURN),
            ),
            _ => return None,
        };
        Some(ParamAddr::new(
            Owner::Strip(crate::modmix::strip_of(strip)?),
            param,
        ))
    }
}

/// Which bank the Q-Links show while step pads are held: Q-LINK steps
/// Step, Trig, Sound and round. Held steps with no note have only Sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeldBank {
    #[default]
    Step,
    Trig,
    Sound,
}

impl HeldBank {
    pub fn name(self) -> &'static str {
        match self {
            HeldBank::Step => "Step",
            HeldBank::Trig => "Trig",
            HeldBank::Sound => "Sound",
        }
    }

    /// The bank Q-LINK steps to.
    pub fn next(self) -> HeldBank {
        match self {
            HeldBank::Step => HeldBank::Trig,
            HeldBank::Trig => HeldBank::Sound,
            HeldBank::Sound => HeldBank::Step,
        }
    }

    /// The bank before (SHIFT + Q-LINK).
    pub fn prev(self) -> HeldBank {
        match self {
            HeldBank::Step => HeldBank::Sound,
            HeldBank::Trig => HeldBank::Step,
            HeldBank::Sound => HeldBank::Trig,
        }
    }
}

/// How a Sound bank knob reads and turns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SoundKind {
    /// A kit pad's tune, in cents.
    Tune,
    /// A kit pad's decay, in ms: the sound decays to silence.
    Decay,
    /// A kit pad's filter cutoff, in Hz (a pad without a filter gets a
    /// low-pass).
    Cutoff,
    /// A kit pad's level, in dB.
    Level,
    /// A send's level, in dB, shown as a share of full as Play's Delay
    /// send card shows it.
    Send,
    /// The slice a sliced pad's hit plays (the sampler's R4), from 0, on
    /// a pad cut in this many; shown from 1.
    Slice(u8),
    /// A control the track sends its outside gear (`OnTrack::Midi`, this
    /// parameter): a controller or pressure, 0 to 127, or the pitch bend,
    /// -8192 to 8191 (`mpfree_param::midi`).
    Midi(u16),
    /// An instrument's parameter, as its node describes it.
    Param(ParamInfo),
}

/// One of the Sound bank's knobs: a setting of the held steps' sound, a
/// lock on them when turned.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundKnob {
    pub name: String,
    /// What it locks, on the clip's track.
    pub addr: RelAddr,
    pub kind: SoundKind,
    /// The sound's own value: what a step without a lock plays.
    pub own: f32,
}

/// The lock colour on a Sound card whose step has a lock, and a lock's
/// dot on a step's cell (the step pads' purple).
pub const LOCKED: Color = Color::rgb(0xA0_40_FF);

impl SoundKind {
    /// The value as the card writes it, where its ring is, and whether it
    /// is lit both ways.
    pub(crate) fn read(self, v: f32) -> (String, f32, bool) {
        match self {
            SoundKind::Tune => {
                let st = v / 100.0;
                let text = if (st - st.round()).abs() < 0.05 {
                    format!("{:+.0} st", st.round())
                } else {
                    format!("{st:+.1} st")
                };
                (
                    text.replace("+0 st", "0 st"),
                    ((st + 24.0) / 48.0).clamp(0.0, 1.0),
                    true,
                )
            }
            SoundKind::Decay if v >= DECAY_MAX_MS => ("open".to_string(), 1.0, false),
            SoundKind::Decay => (
                if v >= 1000.0 {
                    format!("{:.2} s", v / 1000.0)
                } else {
                    format!("{v:.0} ms")
                },
                ((v / 10.0).max(1.0).log2() / (DECAY_MAX_MS / 10.0).log2()).clamp(0.0, 1.0),
                false,
            ),
            SoundKind::Cutoff if v >= CUTOFF_OPEN_HZ => ("open".to_string(), 1.0, false),
            SoundKind::Cutoff => (
                if v >= 1000.0 {
                    format!("{:.1} kHz", v / 1000.0)
                } else {
                    format!("{v:.0} Hz")
                },
                ((v / 20.0).max(1.0).log2() / (CUTOFF_OPEN_HZ / 20.0).log2()).clamp(0.0, 1.0),
                false,
            ),
            SoundKind::Level => (db_text(v), ((v + 60.0) / 72.0).clamp(0.0, 1.0), false),
            SoundKind::Send => {
                let p = send_pos(v);
                (pct(p), p, false)
            }
            SoundKind::Slice(n) => {
                let last = f32::from(n.max(2) - 1);
                let v = v.round().clamp(0.0, last);
                (format!("{}", v as usize + 1), v / last, false)
            }
            SoundKind::Midi(id) => {
                let (lo, hi) = mpfree_play::mpfree_param::midi::range(id).unwrap_or((0, 127));
                let (lo, hi) = (f32::from(lo), f32::from(hi));
                let v = v.round().clamp(lo, hi);
                let text = if lo < 0.0 {
                    format!("{:+}", v as i32)
                } else {
                    format!("{}", v as i32)
                };
                (text, (v - lo) / (hi - lo), lo < 0.0)
            }
            SoundKind::Param(p) => (
                mpfree_synth_ui::format::value_line(&p, v),
                p.to_unit(v),
                p.min < 0.0 && p.max > 0.0,
            ),
        }
    }

    /// `v` turned by `ticks` detents (`fine`: SHIFT held).
    pub(crate) fn turn(self, v: f32, ticks: i32, fine: bool) -> f32 {
        let d = ticks as f32;
        match self {
            SoundKind::Tune => (v + d * if fine { 10.0 } else { 100.0 }).clamp(-2400.0, 2400.0),
            SoundKind::Decay => {
                let from = v.clamp(10.0, DECAY_MAX_MS);
                (from * (d / if fine { 32.0 } else { 8.0 }).exp2())
                    .round()
                    .clamp(10.0, DECAY_MAX_MS)
            }
            SoundKind::Cutoff => {
                let from = v.clamp(20.0, CUTOFF_OPEN_HZ);
                (from * (d / if fine { 48.0 } else { 12.0 }).exp2()).clamp(20.0, CUTOFF_OPEN_HZ)
            }
            SoundKind::Level => (v + d * if fine { 0.1 } else { 0.5 }).clamp(-60.0, 12.0),
            SoundKind::Send => {
                send_db((send_pos(v) + d * if fine { 0.005 } else { 0.02 }).clamp(0.0, 1.0))
            }
            // A slice a detent, fine or not.
            SoundKind::Slice(n) => (v.round() + d).clamp(0.0, f32::from(n.max(1) - 1)),
            // A controller 4 a detent (1 with SHIFT), so a drag sweeps it;
            // the bend 256 (16).
            SoundKind::Midi(id) => {
                let (lo, hi) = mpfree_play::mpfree_param::midi::range(id).unwrap_or((0, 127));
                let step = match (lo < 0, fine) {
                    (true, false) => 256.0,
                    (true, true) => 16.0,
                    (false, false) => 4.0,
                    (false, true) => 1.0,
                };
                (v.round() + d * step).clamp(f32::from(lo), f32::from(hi))
            }
            SoundKind::Param(p) => match p.curve {
                Curve::Stepped | Curve::Choice(_) | Curve::Toggle => p.clamp(v + d),
                _ => {
                    let per = mpfree_synth_ui::view::DETENTS * if fine { 10.0 } else { 1.0 };
                    p.from_unit(p.to_unit(v) + d / per)
                }
            },
        }
    }
}

/// A kit pad's cutoff that reads as an open filter.
pub const CUTOFF_OPEN_HZ: f32 = 20_000.0;

/// A Q-Link turn, for the engines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    Fx(PlayFx),
    Step(StepAction),
    /// The transport's swing, as a percentage (50 is straight).
    Swing(u8),
    /// The pad's tuning or decay, by this many detents (the Sample page
    /// edits the kit).
    Pad(Knob, i32),
    /// The armed track's live transpose, to this (sequencer S4).
    Transpose(i8),
}

/// What the Transpose Q-Link turns (16 Levels' Transpose on an armed
/// track that plays notes): the track, and where it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TransposeKnob {
    pub track: String,
    pub by: i8,
    pub in_key: bool,
}

/// One throw: its name, what it does, its colour and the performance
/// effect it holds (None: Drop drums, which mutes the drum pads).
pub struct ThrowDef {
    pub name: &'static str,
    pub sub: &'static str,
    pub color: Color,
    pub fx: Option<ThrowFx>,
}

/// The throws, in the mockups' order (6 show on the home view, 4 on Loop).
pub const THROW_LIST: [ThrowDef; 8] = [
    ThrowDef {
        name: "Delay throw",
        sub: "1/8 dotted",
        color: draw::BLUE,
        fx: Some(ThrowFx::Delay),
    },
    ThrowDef {
        name: "Reverb wash",
        sub: "long, dark",
        color: draw::PURPLE,
        fx: Some(ThrowFx::Reverb),
    },
    ThrowDef {
        name: "Stutter",
        sub: "1/16",
        color: draw::YELLOW,
        fx: Some(ThrowFx::Stutter),
    },
    ThrowDef {
        name: "Tape stop",
        sub: "1 beat",
        color: draw::KICK,
        fx: Some(ThrowFx::TapeStop),
    },
    ThrowDef {
        name: "Filter dip",
        sub: "sweep down",
        color: draw::GREEN,
        fx: Some(ThrowFx::FilterDip),
    },
    ThrowDef {
        name: "Beat repeat",
        sub: "last 1/4",
        color: draw::PERC,
        fx: Some(ThrowFx::BeatRepeat),
    },
    ThrowDef {
        name: "Drop drums",
        sub: "Kick, Snare, Hat",
        color: draw::SNARE,
        fx: None,
    },
    ThrowDef {
        name: "Vinyl brake",
        sub: "2 beats",
        color: draw::FX,
        fx: Some(ThrowFx::VinylBrake),
    },
];

/// A pad of the kit as the Play page shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadInfo {
    pub label: Option<String>,
    pub color: Option<Color>,
    /// The synth's pads: where the pad's note sits, for Beats' scale rows
    /// (None for a kit's sounds and the Drums engine's).
    pub pitch: Option<PadPitch>,
    /// Its type's tag under its lane's name ("LOOP", "SYNTH", "MIDI");
    /// None for a sample.
    pub tag: Option<&'static str>,
    /// It plays only sounds whose file went with the stick (sampler plan
    /// step 22c-3c): its row is faint until the stick is back.
    pub away: bool,
}

/// A synth pad's note (a chord pad's root) and whether it is the key's
/// root (with no scale, a C), as its light shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadPitch {
    pub note: u8,
    pub root: bool,
}

impl PadInfo {
    /// The pad's colour on the page: its kind of sound's, else its own.
    pub fn color(&self) -> Option<Color> {
        self.label
            .as_deref()
            .and_then(draw::sound_color)
            .or(self.color)
    }
}

/// Engine values shown on the Q-Links come back from the audio thread; a
/// knob turned this recently keeps the screen's own value.
const HOLD_TURNED: Duration = Duration::from_millis(400);
/// Step lengths a Q-Link steps through, in ticks (1/128 to 2 bars).
const LENGTHS: [Tick; 12] = [30, 60, 80, 120, 160, 240, 320, 480, 720, 960, 1920, 3840];
/// The timing window: two bars.
const TIMING_BARS: i64 = 2;
/// Velocity a tapped step gets.
pub const TAP_VELOCITY: u8 = 100;

/// The Play page's state: the view, the pattern, the pad hit last, the
/// throws and the XY pad, the timing, and the mixer's values the Q-Links
/// show. It fills the page's widgets ([`PlayPage::paint_into`]) and turns
/// their events and the Q-Links into actions for the engines. Nothing here
/// draws: the widgets in `play_widgets` do.
pub struct PlayPage {
    pub view: PlayView,
    /// The page shows on the Sequencer tab (its Steps view, Beats' pages):
    /// the transport's switch is Steps | Notes there.
    pub sequencer: bool,
    pub steps: StepsData,
    /// The page of steps shown (16 a page).
    pub page: usize,
    /// The step picked in Beats: (pad, step in the clip).
    pub selected: Option<(usize, usize)>,
    /// The pad hit last (Tune and Decay turn it).
    pub last_pad: usize,
    pub pads: Vec<PadInfo>,
    pub levels: PlayLevels,
    /// The pads muted on the track the steps show, a bit each by kit pad
    /// (`Track::pad_mutes`; the instrument redesign's step 10: a pad mute
    /// is the track's, on any kit and bank). Its lanes' speakers show
    /// them; a synth's pads have none.
    pub pad_mutes: u128,
    /// The kit's page on the pads (PAD BANK A = 0): its empty pads fill
    /// the lanes left after the sounds.
    pub pad_page: usize,
    turned_at: Option<Instant>,
    pub transport: TransportInfo,
    hits: VecDeque<HitInfo>,
    pub throws: [bool; 8],
    /// The XY pad's logic: the Perform FX pad (the DJ filter across, the
    /// echo up), gliding home when the finger lifts; or, with an effect
    /// picked from its chip, the XY FX's X and Y, staying where the finger
    /// lifts (the effect lets go and rings out).
    pub xy: mpfree_xy::Pad,
    /// What the XY pad plays: None, Filter + echo; `Some(k)`, the XY FX's
    /// effect `k` ([`XY_CHOICES`]; Prefs keeps it).
    pub xy_effect: Option<usize>,
    /// A layout of yours on the XY pad (`xy_song.rs`): it plays in the
    /// ready-made one's place.
    pub yours: Option<YoursPad>,
    /// A touch that moves the pad from where it is: where the dot was and
    /// where the finger landed, while it is down.
    xy_from: Option<((f32, f32), (f32, f32))>,
    /// A finger is on the XY pad.
    xy_down: bool,
    /// The pad's Hold is on (a layout of yours): the dot stays where the
    /// finger lifts until Hold goes off, as the sound does.
    xy_hold: bool,
    /// STEP SEQ: the sound whose steps the pads are, and their page.
    pub on_pads: Option<crate::app::StepPads>,
    /// STEP SEQ: the step pads held (their sound, and the steps, the first
    /// held first). The Q-Links set them.
    pub held: Option<(u8, Vec<usize>)>,
    /// Steps picked together on the Sequencer's Steps with SHIFT + a tap
    /// (refactor C4): their lane and two or more steps, in the order
    /// picked. The inspector and the Q-Links set them all, as steps held
    /// on the pads are. One step picked is [`PlayPage::selected`].
    pub picks: Option<(u8, Vec<usize>)>,
    /// Q-LINK while steps are held: the bank shown.
    pub bank: HeldBank,
    /// The held steps' sound's Sound bank (a kit pad's tune, decay,
    /// filter and level, or an instrument's first Q-Link set), as the
    /// screen fills it in while steps are held.
    pub sound_bank: [Option<SoundKnob>; 4],
    /// The inspector's Copy: the step (pad, step in the clip) whose copy
    /// the next step tapped on its lane takes.
    pub copy_from: Option<(usize, usize)>,
    /// A synth track's scale rows: Fold (only the notes used), and the
    /// window's lowest row as the octave's ‹ and › left it (None: from
    /// the root under the lowest note used).
    pub fold: bool,
    pub low: Option<usize>,
    /// 16 Levels' Transpose with an armed track that plays notes: the
    /// second Q-Link turns its transpose (the screen fills it in).
    pub transpose: Option<TransposeKnob>,
    /// Play's rows (the Play, Pads and Sequencer redesign): the track the
    /// pads play, as its head shows it (the screen fills it in).
    pub track: TrackLook,
    /// The first of the bank's rows Play shows (a swipe moves it; a new
    /// bank starts at its first pad).
    pub rows_top: usize,
    /// Play's page follows the playhead (its head's Follow).
    pub follow: bool,
    /// The settings lock lanes turn, with their own values (the screen
    /// fills them in): the sounds' of the lanes and the pad hit last, and
    /// the track's.
    pub lock_knobs: Vec<SoundKnob>,
    /// Lock lanes + Lane added, or whose last lock a tap took off, on
    /// (track, clip slot): they stay with no locks.
    added_lanes: Vec<(usize, usize, LockLane)>,
    /// Velocity and Chance lanes + Lane added under a sound (refactor
    /// D3), on (track, clip slot): (track, slot, the sound's row, which).
    value_lanes: Vec<(usize, usize, u8, NoteValue)>,
    /// The Sequencer's Steps with lock lanes: the first row shown.
    pub steps_top: usize,
    /// The outside gear the Sequencer's track plays on (its MIDI out
    /// profile's name, or its port and channel), for the Lanes list.
    pub gear: Option<String>,
    /// The tracks' MIDI out controls the mod matrix moves (an LFO on a
    /// gear lane): their lanes' pink ~.
    pub gear_moved: Vec<mpfree_play::mpfree_param::ParamAddr>,
    /// A gear lane's mod rows, open over the Steps (LFO to CC).
    pub lane_rows: Option<LaneRowsOpen>,
}

/// A gear lane's mod rows, open over the Sequencer's Steps (LFO to CC,
/// layout spec 4m): the control they're on, and what the mod matrix
/// last said of it.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneRowsOpen {
    pub target: mpfree_play::mpfree_param::ParamAddr,
    /// "Cutoff · CC 43".
    pub title: String,
    /// Each row's place in the matrix, its source's name and depth.
    pub rows: Vec<(usize, String, f32)>,
    /// + LFO has room.
    pub can_add: bool,
}

/// The track Play's rows are, for their head: its name, "Track 1" under
/// it, its colour, and whether the switch has another to go to.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackLook {
    pub name: String,
    pub sub: String,
    pub color: Color,
    pub switch: bool,
}

impl Default for TrackLook {
    fn default() -> TrackLook {
        TrackLook {
            name: "Track 1".to_string(),
            sub: String::new(),
            color: mpfree_time_ui::view::track_color(0),
            switch: false,
        }
    }
}

/// A lock lane on the Sequencer's Steps (the Play, Pads and Sequencer
/// redesign's board 3): one setting's locks, step by step, on a sound
/// (`row` its pad) or on the track (`row` [`LINE`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LockLane {
    pub row: u8,
    pub addr: RelAddr,
}

impl LockLane {
    /// The lane of a knob's setting: a pad's on its sound, anything else
    /// the track's.
    pub fn of(addr: RelAddr) -> LockLane {
        use mpfree_play::mpfree_param::OnTrack;
        let row = match addr.on {
            OnTrack::Pad(p) => p,
            _ => LINE,
        };
        LockLane { row, addr }
    }
}

/// What the step inspector shows (Beats, a step held or picked; the
/// sequencer design's mockup A).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inspect {
    /// "Step 7 · Kick · held".
    pub title: String,
    /// The bank the Q-Links show, and whether Sound can be picked (only
    /// while steps are held: a turn there locks them).
    pub bank: HeldBank,
    pub sound: bool,
    /// The step's settings, (name, value), in [`INSPECT_CHIPS`]' order;
    /// none for steps held with no note.
    pub chips: Vec<(String, String)>,
    /// Which chips the bank's Q-Links turn.
    pub turned: [bool; INSPECT_N],
    /// The step plays (on) or is switched off but kept; None with no
    /// note (the redesign's step 3b; `Note::on`).
    pub on: Option<bool>,
    /// The step's locks: (parameter, name, value).
    pub locks: Vec<(RelAddr, String, String)>,
    /// One step: Copy and Clear can be used.
    pub one: bool,
    /// Copy waits for the step that takes the copy.
    pub copying: bool,
    /// A ratchet's hits, first to last, each at its velocity after the
    /// ramp (`mpfree_seq::ramped`), drawn in the Ratchet chip (step
    /// sequencer refactor D4); empty for a step of one hit.
    pub hits: Vec<u8>,
}

/// How many chips the inspector shows.
pub const INSPECT_N: usize = 8;

/// The inspector's chips, in order: the mockup's six, then S6's ratchet
/// ramp and tie or slide.
pub const INSPECT_CHIPS: [Knob; INSPECT_N] = [
    Knob::Velocity,
    Knob::Length,
    Knob::Nudge,
    Knob::Chance,
    Knob::Cond,
    Knob::Ratchet,
    Knob::Ramp,
    Knob::Join,
];

/// Where the Tie / Slide chip is in [`INSPECT_CHIPS`]: a tap steps it.
pub const INSPECT_JOIN_CHIP: usize = 7;
/// Where the Ratchet chip is in [`INSPECT_CHIPS`]: it draws the hits.
pub const INSPECT_RATCHET_CHIP: usize = 5;

/// A tap on the step inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectTap {
    /// One of Q-LINK's banks.
    Bank(HeldBank),
    /// The × on lock `k` of the list: it comes off.
    Unlock(usize),
    /// Copy: the next step tapped on the lane takes a copy.
    Copy,
    /// Clear: the step comes out, locks too.
    Clear,
    /// × on a step picked: picked off, the step kept (the throws come
    /// back).
    Close,
    /// On or Off: the step plays, or is switched off and keeps all it
    /// holds (every step held takes it).
    On(bool),
    /// The Tie / Slide chip: off, tie, slide and round.
    Join,
}

impl Default for PlayPage {
    fn default() -> Self {
        PlayPage {
            view: PlayView::All,
            sequencer: false,
            steps: StepsData::default(),
            page: 0,
            selected: None,
            last_pad: 0,
            pads: vec![PadInfo::default(); 16],
            levels: PlayLevels {
                drums_send_db: mixing::SEND_OFF_DB,
                loop_send_db: mixing::SEND_OFF_DB,
                loop_db: 0.0,
                line_db: 0.0,
                drums_filter: 0.0,
                loop_filter: 0.0,
                fx_mix: 1.0,
            },
            pad_mutes: 0,
            pad_page: 0,
            turned_at: None,
            transport: TransportInfo::default(),
            hits: VecDeque::new(),
            throws: [false; 8],
            xy: crate::xy_layouts::pad(None),
            xy_effect: None,
            yours: None,
            xy_from: None,
            xy_down: false,
            xy_hold: false,
            on_pads: None,
            held: None,
            picks: None,
            bank: HeldBank::Step,
            sound_bank: Default::default(),
            copy_from: None,
            fold: false,
            low: None,
            transpose: None,
            track: TrackLook::default(),
            rows_top: 0,
            follow: false,
            lock_knobs: Vec::new(),
            added_lanes: Vec::new(),
            value_lanes: Vec::new(),
            steps_top: 0,
            gear: None,
            gear_moved: Vec::new(),
            lane_rows: None,
        }
    }
}

/// The marks of the page of `row` from step `from` (its locks counted in
/// `locks`): each step's condition, chance, ratchet, nudge and locks, a
/// note that lasts into the next step (a tie), the empty steps a note
/// lasts over, and a step switched off but kept. An off step's note
/// doesn't play, so it lasts over nothing.
fn marks(row: &[Option<Step>], locks: &[usize], from: usize, size: Tick) -> Vec<Marks> {
    // Where the last note so far ends, from the row's start.
    let mut reach: Tick = 0;
    let mut held = vec![false; row.len()];
    for (i, s) in row.iter().enumerate() {
        let line = i as Tick * size;
        if s.is_none() && line < reach {
            held[i] = true;
        }
        if let Some(s) = s.filter(|s| s.on) {
            reach = reach.max(line + s.nudge + s.len);
        }
    }
    (from..from + PAGE)
        .map(|i| {
            let n = locks.get(i).copied().unwrap_or(0).min(255) as u8;
            match row.get(i).copied().flatten() {
                Some(s) => Marks {
                    locks: n,
                    cond: s.cond,
                    chance: s.chance,
                    ratchet: s.ratchet,
                    nudge: s.nudge.signum() as i8,
                    tie: s.on && s.nudge + s.len > size,
                    held_over: false,
                    off: !s.on,
                },
                None => Marks {
                    locks: n,
                    held_over: held.get(i).copied().unwrap_or(false),
                    ..Marks::default()
                },
            }
        })
        .collect()
}

fn pct(v: f32) -> String {
    format!("{:.0} %", v * 100.0)
}

/// A send's level as the card shows it: off, or a share of full (0 dB).
fn send_pos(db: f32) -> f32 {
    if db <= mixing::SEND_OFF_DB {
        0.0
    } else {
        10f32.powf(db / 20.0).clamp(0.0, 1.0)
    }
}

/// A send's share of full (0 to 1) as its level in dB: off at the bottom.
pub fn send_db(pos: f32) -> f32 {
    if pos <= 0.005 {
        mixing::SEND_OFF_DB
    } else {
        (20.0 * pos.log10()).max(mixing::SEND_OFF_DB + 1.0)
    }
}

/// A DJ filter's position as the card writes it: "Off", "LP 8.2 kHz",
/// "HP 400 Hz" (the filter's own mapping, `mpfree_fx::DjFilter`).
/// What the XY pad can play, as its chip's list names them: the Perform
/// FX's DJ filter and echo (as it always has), then the XY FX's nine
/// effects in their order (Jay, 18 Nov 2026 07:34Z: "pick from a list
/// using the chip").
pub const XY_CHOICES: [&str; 10] = [
    "Filter + echo",
    "Filter",
    "Echo",
    "Dub echo",
    "Wash",
    "Crush",
    "Flanger",
    "Phaser",
    "Ring mod",
    "Gate",
];

/// A layout of yours as the XY pad shows it: its name on the chip, its
/// directions' names on the axes, and what it plays under the pad.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct YoursPad {
    pub name: String,
    pub across: String,
    pub up: String,
    pub line: String,
    /// A touch moves the pad from where it is (Setup's "Moves from here").
    pub from_here: bool,
}

/// What across and up do in XY choice `i` ([`XY_CHOICES`]).
pub fn xy_choice_detail(i: usize) -> String {
    match i.checked_sub(1) {
        None => "across: low-pass, off, high-pass · up: echo".to_string(),
        Some(k) => {
            let (x, y) = mpfree_fx::xyfx::axes(k);
            format!("across: {} · up: {}", x.name, y.name)
        }
    }
}

pub fn filter_text(pos: f32) -> String {
    let a = (pos.abs() / 100.0).clamp(0.0, 1.0);
    if a < 0.01 {
        return "Off".into();
    }
    let (kind, hz) = if pos < 0.0 {
        ("LP", 20_000.0 * (80.0f32 / 20_000.0).powf(a))
    } else {
        ("HP", 20.0 * (8_000.0f32 / 20.0).powf(a))
    };
    format!("{kind} {}", hz_text(hz))
}

pub fn hz_text(hz: f32) -> String {
    if hz >= 10_000.0 {
        format!("{:.0} kHz", hz / 1000.0)
    } else if hz >= 1000.0 {
        format!("{:.1} kHz", hz / 1000.0)
    } else {
        format!("{hz:.0} Hz")
    }
}

fn db_text(db: f32) -> String {
    if db <= -59.5 {
        "-inf dB".into()
    } else {
        format!("{db:+.1} dB").replace("+0.0", "0.0")
    }
}

/// A step's length as a note value where it is one ("1/32"), else ticks.
/// A step's joins in the order the Tie / Slide chip steps them.
pub const JOINS: [Join; 3] = [Join::Attack, Join::Tie, Join::Slide];

/// A step's join as the inspector says it: "off" (its own attack), "tie"
/// or "slide".
pub fn join_text(j: Join) -> &'static str {
    match j {
        Join::Attack => "off",
        Join::Tie => "tie",
        Join::Slide => "slide",
    }
}

/// A ratchet's velocity ramp as the inspector says it: "flat", or the last
/// hit's velocity less the first's ("+24", "−40").
pub fn ramp_text(r: i8) -> String {
    match r {
        0 => "flat".to_string(),
        r if r > 0 => format!("+{r}"),
        r => format!("\u{2212}{}", i16::from(r).abs()),
    }
}

pub fn length_text(t: Tick) -> String {
    match t {
        30 => "1/128".into(),
        60 => "1/64".into(),
        80 => "1/32T".into(),
        120 => "1/32".into(),
        160 => "1/16T".into(),
        240 => "1/16".into(),
        320 => "1/8T".into(),
        480 => "1/8".into(),
        720 => "1/8D".into(),
        960 => "1/4".into(),
        1920 => "1/2".into(),
        3840 => "1 bar".into(),
        t => format!("{t} ticks"),
    }
}

/// bar.beat.sixteenth, as the transport card shows it ("9.1.02").
pub fn position_text(t: &TransportInfo) -> String {
    let bar = t.meter.bar_ticks().max(1);
    let beat = t.meter.beat_ticks().max(1);
    let pos = t.position.max(0);
    let in_bar = pos % bar;
    format!(
        "{}.{}.{:02}",
        pos / bar + 1,
        in_bar / beat + 1,
        (in_bar % beat) / STEP_TICKS + 1
    )
}

impl PlayPage {
    /// A step of the pattern shown, in its clip's ticks: the clip's step
    /// size (refactor D1), a 1/16 before it has a clip.
    pub fn step_ticks(&self) -> Tick {
        self.steps.clip.as_ref().map_or(STEP_TICKS, |c| c.step)
    }

    /// The Q-Links' targets on the view shown: a held step pad's, on any
    /// view.
    pub fn knobs(&self) -> [Knob; 4] {
        if self.group().is_some() {
            return match self.held_bank() {
                HeldBank::Trig => [Knob::Cond, Knob::Ratchet, Knob::NudgeTicks, Knob::Ramp],
                HeldBank::Sound => [
                    Knob::Sound(0),
                    Knob::Sound(1),
                    Knob::Sound(2),
                    Knob::Sound(3),
                ],
                HeldBank::Step => self.step_bank(),
            };
        }
        match self.view {
            PlayView::Beats if self.selected_step().is_some() => match self.bank {
                // The inspector's Trig bank, or Q-LINK on a picked step.
                HeldBank::Trig => [Knob::Cond, Knob::Ratchet, Knob::NudgeTicks, Knob::Ramp],
                _ => self.step_bank(),
            },
            PlayView::All | PlayView::Beats => {
                // 16 Levels' Transpose takes Tune's place.
                let two = if self.transpose.is_some() {
                    Knob::Transpose
                } else {
                    Knob::Tune
                };
                [Knob::Swing, two, Knob::DrumsFilter, Knob::DrumsSend]
            }
        }
    }

    /// The Step bank: a sound's velocity, length, nudge and chance; on the
    /// synth's line the Note knob comes first and the nudge is on Trig (in
    /// ticks), as the design's synth tracks have it.
    fn step_bank(&self) -> [Knob; 4] {
        if self.on_line() {
            [Knob::Note, Knob::Velocity, Knob::Length, Knob::Chance]
        } else {
            [Knob::Velocity, Knob::Length, Knob::Nudge, Knob::Chance]
        }
    }

    /// The steps set together: the step pads held, else the steps picked
    /// together on the Sequencer's Steps (refactor C4).
    pub fn group(&self) -> Option<&(u8, Vec<usize>)> {
        self.held
            .as_ref()
            .or(self.picks.as_ref().filter(|_| self.view == PlayView::Beats))
    }

    /// The steps the Q-Links set are the synth's line's: held on the pads,
    /// or picked on its lane.
    pub fn on_line(&self) -> bool {
        match self.group() {
            Some((sound, _)) => *sound == LINE,
            None => self.selected.is_some_and(|(p, _)| p == usize::from(LINE)),
        }
    }

    /// The pads (lowest first) that step `i` of the line sounds.
    fn line_pads(&self, i: usize) -> Vec<u8> {
        let Some(clip) = self.steps.clip.as_ref() else {
            return Vec::new();
        };
        clip.rows
            .iter()
            .filter(|(p, row)| *p < 16 && row.get(i).copied().flatten().is_some())
            .map(|(p, _)| *p)
            .collect::<std::collections::BTreeSet<u8>>()
            .into_iter()
            .collect()
    }

    /// Step `i` of the line by its notes, as the pads name them: "C3", or
    /// a chord's "C3 + Eb3 + G3".
    pub fn line_notes(&self, i: usize) -> String {
        let names: Vec<String> = self
            .line_pads(i)
            .into_iter()
            .map(|p| self.pad_name(usize::from(p)))
            .collect();
        names.join(" + ")
    }

    /// How far the lowest note of the line's steps being set can go up the
    /// pads with every note of each staying on them: 15 less the widest
    /// chord's span.
    fn note_top(&self) -> u8 {
        let span = |i: usize| {
            self.steps
                .clip
                .as_ref()
                .and_then(|c| c.row(LINE).get(i).copied().flatten())
                .map_or(0, |s| s.high.saturating_sub(s.low))
        };
        let steps: Vec<usize> = match self.group() {
            Some((_, steps)) => steps.clone(),
            None => self.selected.map(|(_, i)| i).into_iter().collect(),
        };
        15u8.saturating_sub(steps.into_iter().map(span).max().unwrap_or(0))
    }

    /// The step the Q-Links set: the step pad held first that has a note
    /// (pad, step, what it is), else the step picked in Beats.
    pub fn target_step(&self) -> Option<(usize, usize, Step)> {
        if let Some((sound, steps)) = self.group() {
            let clip = self.steps.clip.as_ref()?;
            let row = clip.row(*sound);
            return steps
                .iter()
                .find_map(|&i| Some((usize::from(*sound), i, (*row.get(i)?)?)));
        }
        self.selected_step()
    }

    /// The bank the Q-Links show while steps are held: the one Q-LINK
    /// picked, or Sound when no held step has a note (SHIFT + an empty
    /// step: a lock with no note).
    pub fn held_bank(&self) -> HeldBank {
        if self.group().is_some() && self.held_bits().1 == 0 {
            HeldBank::Sound
        } else {
            self.bank
        }
    }

    /// Every step held, with a note or not, as a step action's bits.
    fn all_held_bits(&self) -> u128 {
        self.group().map_or(0, |(_, steps)| {
            steps
                .iter()
                .filter(|&&i| i < 128)
                .fold(0u128, |b, &i| b | (1u128 << i))
        })
    }

    /// Sound knob `k` and its value on the step held first: its lock
    /// there, else the sound's own (and whether it is a lock).
    fn sound_value(&self, k: usize) -> Option<(&SoundKnob, f32, bool)> {
        let sk = self.sound_bank.get(k)?.as_ref()?;
        let (sound, steps) = self.group()?;
        let lock = self
            .steps
            .clip
            .as_ref()
            .and_then(|c| c.lock_value(*sound, *steps.first()?, sk.addr));
        Some((sk, lock.unwrap_or(sk.own), lock.is_some()))
    }

    /// The steps held with a note, as a step action's bits (step 0 the
    /// lowest), and how many there are.
    fn held_bits(&self) -> (u128, u32) {
        let (Some((sound, steps)), Some(clip)) = (self.group(), self.steps.clip.as_ref()) else {
            return (0, 0);
        };
        let row = clip.row(*sound);
        let bits = steps
            .iter()
            .filter(|&&i| i < 128 && row.get(i).copied().flatten().is_some())
            .fold(0u128, |b, &i| b | (1u128 << i));
        (bits, bits.count_ones())
    }

    /// "Step 5", or "Steps 5, 9" when several are held.
    pub fn held_name(&self) -> Option<String> {
        let (_, steps) = self.group()?;
        let list: Vec<String> = steps.iter().map(|i| (i + 1).to_string()).collect();
        Some(if list.len() == 1 {
            format!("Step {}", list[0])
        } else {
            format!("Steps {}", list.join(", "))
        })
    }

    /// Whether the step inspector shows: Beats, with steps held or a
    /// step picked.
    pub fn inspecting(&self) -> bool {
        self.view == PlayView::Beats && (self.group().is_some() || self.selected_step().is_some())
    }

    /// The step the inspector shows: the step held first, or the step
    /// picked (pad, step in the clip), and whether it is held.
    fn inspected(&self) -> Option<(usize, usize, bool)> {
        if self.view != PlayView::Beats {
            return None;
        }
        if let Some((sound, steps)) = self.group() {
            return Some((usize::from(*sound), *steps.first()?, true));
        }
        self.selected_step().map(|(pad, i, _)| (pad, i, false))
    }

    /// What the step inspector shows, if it shows.
    pub fn inspect(&self) -> Option<Inspect> {
        let (pad, i, held) = self.inspected()?;
        let name = self.pad_name(pad);
        // A step of the line by its notes ("Step 5 · C3 + G3").
        let notes = if pad == usize::from(LINE) {
            self.line_notes(i)
        } else {
            String::new()
        };
        let name = if notes.is_empty() { name } else { notes };
        let target = self.target_step();
        let has_note = target.is_some();
        let on = target.map(|(_, _, s)| s.on);
        let title = match (held, self.held_name()) {
            (true, Some(steps)) if self.held.is_none() => format!("{steps} · {name} · picked"),
            (true, Some(steps)) => format!("{steps} · {name} · held"),
            _ => format!("Step {} · {name}", i + 1),
        };
        let title = if on == Some(false) {
            format!("{title} · off")
        } else {
            title
        };
        let chips = if has_note {
            INSPECT_CHIPS
                .iter()
                .map(|&k| {
                    let c = self.card(k, None);
                    (c.name, c.value)
                })
                .collect()
        } else {
            Vec::new()
        };
        let bank = if held { self.held_bank() } else { self.bank };
        let turned = match bank {
            // On the line, Note (in the title) takes the nudge's Q-Link.
            HeldBank::Step if pad == usize::from(LINE) => {
                [true, true, false, true, false, false, false, false]
            }
            HeldBank::Step => [true, true, true, true, false, false, false, false],
            HeldBank::Trig => [false, false, true, false, true, true, true, false],
            HeldBank::Sound => [false; INSPECT_N],
        };
        let locks = self
            .steps
            .clip
            .as_ref()
            .map(|c| {
                c.lock_values
                    .iter()
                    .filter(|l| (usize::from(l.0), l.1) == (pad, i))
                    .map(|&(_, _, addr, v)| {
                        let (n, text) = self.lock_text(addr, v);
                        (addr, n, text)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let one = self.group().is_none_or(|(_, steps)| steps.len() == 1);
        // The ratchet's hits as the player plays them, ramp and all.
        let hits = target
            .filter(|(_, _, s)| s.ratchet > 1)
            .map(|(_, _, s)| {
                (0..s.ratchet)
                    .map(|k| mpfree_seq::ramped(s.velocity, s.ramp, k, s.ratchet))
                    .collect()
            })
            .unwrap_or_default();
        Some(Inspect {
            title,
            bank,
            sound: held,
            chips,
            turned,
            locks,
            one: one && has_note,
            copying: self.copy_from == Some((pad, i)),
            on,
            hits,
        })
    }

    /// A lock's parameter and value as the inspector names them: a kit
    /// pad's by its field, an instrument's by the Sound bank's name when
    /// it is there.
    fn lock_text(&self, addr: RelAddr, v: f32) -> (String, String) {
        use mpfree_play::mpfree_param::OnTrack;
        use mpfree_sampler::engine::PadField;
        // Made for an instrument the track doesn't play now (F1): named
        // as made; the instrument's knob there now reads another control.
        if self.silent_lock(addr).is_some() {
            return (self.lock_name(addr), format!("{v:.2}"));
        }
        if let Some(sk) = self.sound_bank.iter().flatten().find(|k| k.addr == addr) {
            return (sk.name.clone(), sk.kind.read(v).0);
        }
        let named = |n: &str, kind: SoundKind| (n.to_string(), kind.read(v).0);
        match addr.on {
            OnTrack::Pad(_) => match addr.param {
                p if p == PadField::Tune as u16 => named("Tune", SoundKind::Tune),
                p if p == PadField::Decay as u16 => named("Decay", SoundKind::Decay),
                p if p == PadField::Cutoff as u16 => named("Filter", SoundKind::Cutoff),
                p if p == PadField::Level as u16 => named("Level", SoundKind::Level),
                p if p == PadField::Pan as u16 => ("Pan".to_string(), format!("{v:+.2}")),
                p if p == PadField::Resonance as u16 => {
                    ("Resonance".to_string(), format!("{:.0} %", v * 100.0))
                }
                p if p == PadField::Attack as u16 => ("Attack".to_string(), format!("{v:.0} ms")),
                p if p == PadField::Release as u16 => ("Release".to_string(), format!("{v:.0} ms")),
                p if p == PadField::LfoDepth as u16 => {
                    ("LFO depth".to_string(), format!("{:+.0} %", v * 100.0))
                }
                p if p == PadField::PitchEnv as u16 => {
                    ("Pitch env".to_string(), format!("{v:+.1} st"))
                }
                p if p == PadField::PitchDecay as u16 => {
                    ("Pitch decay".to_string(), format!("{v:.0} ms"))
                }
                p if p == PadField::Drive as u16 => ("Drive".to_string(), format!("{v:.1} dB")),
                p if p == PadField::EnvDepth as u16 => {
                    ("Env depth".to_string(), format!("{v:+.2} oct"))
                }
                // Slices count from 1 on the screen, from 0 in the engine.
                p if p == PadField::Slice as u16 => (
                    "Slice".to_string(),
                    format!("{}", v.round().max(0.0) as i64 + 1),
                ),
                p => (format!("Pad setting {p}"), format!("{v:.2}")),
            },
            OnTrack::Inst => (format!("Synth {}", addr.param), format!("{v:.2}")),
            OnTrack::Midi => (
                mpfree_play::mpfree_param::midi::name(addr.param)
                    .unwrap_or_else(|| format!("{addr}")),
                SoundKind::Midi(addr.param).read(v).0,
            ),
            _ => (format!("{addr}"), format!("{v:.2}")),
        }
    }

    /// A tap on the step inspector: a bank picked (Q-LINK's), a lock
    /// taken off the steps (every step held), Copy (the next step tapped
    /// on the lane takes a copy) or Clear. The step action, if any.
    pub fn inspector_tap(&mut self, tap: InspectTap) -> Option<StepAction> {
        let (pad, i, held) = self.inspected()?;
        let steps = if held {
            self.all_held_bits()
        } else {
            1u128.checked_shl(i as u32)?
        };
        match tap {
            InspectTap::Bank(HeldBank::Sound) if !held => None,
            InspectTap::Bank(b) => {
                self.bank = b;
                None
            }
            InspectTap::Unlock(k) => {
                let (addr, _, _) = self.inspect()?.locks.get(k).cloned()?;
                let a = StepAction::Lock {
                    pad: pad as u8,
                    steps,
                    addr,
                    value: None,
                };
                if let Some(c) = self.steps.clip.as_mut() {
                    c.lock_values.retain(|l| {
                        !(usize::from(l.0) == pad
                            && steps & (1u128 << l.1.min(127)) != 0
                            && l.2 == addr)
                    });
                }
                Some(a)
            }
            InspectTap::Copy if self.inspect()?.one => {
                self.copy_from = Some((pad, i));
                None
            }
            InspectTap::Clear if self.inspect()?.one => {
                self.copy_from = None;
                if !held {
                    self.selected = None;
                }
                Some(StepAction::ClearSteps {
                    pad: pad as u8,
                    from: i,
                    to: i + 1,
                })
            }
            InspectTap::Close if self.held.is_none() => {
                self.selected = None;
                self.picks = None;
                self.copy_from = None;
                self.bank = HeldBank::Step;
                None
            }
            InspectTap::Copy | InspectTap::Clear | InspectTap::Close => None,
            InspectTap::On(on) => {
                let (_, _, s) = self.target_step()?;
                if s.on == on && !held {
                    return None;
                }
                self.step_change(pad, i, held, steps, Change::On(on))
            }
            InspectTap::Join => {
                let (_, _, s) = self.target_step()?;
                let at = JOINS.iter().position(|&j| j == s.join).unwrap_or(0);
                let to = JOINS[(at + 1) % JOINS.len()];
                self.step_change(pad, i, held, steps, Change::Join(to))
            }
        }
    }

    /// `change` on the step inspected: the step picked, or every step
    /// held (as one undo), shown at once.
    fn step_change(
        &mut self,
        pad: usize,
        i: usize,
        held: bool,
        steps: u128,
        change: Change,
    ) -> Option<StepAction> {
        let a = if held && steps.count_ones() > 1 {
            StepAction::ChangeSteps {
                pad: pad as u8,
                steps,
                change,
            }
        } else {
            StepAction::Change {
                pad: pad as u8,
                step: i,
                change,
            }
        };
        self.apply_locally(a);
        Some(a)
    }

    /// The step picked, if it still holds notes.
    pub fn selected_step(&self) -> Option<(usize, usize, Step)> {
        let (pad, i) = self.selected?;
        let clip = self.steps.clip.as_ref()?;
        let s = (*clip.row(pad as u8).get(i)?)?;
        Some((pad, i, s))
    }

    pub fn pad_name(&self, pad: usize) -> String {
        if pad == usize::from(LINE) {
            // The synth's steps on the pads: the whole line.
            return "Line".to_string();
        }
        self.pads
            .get(pad)
            .and_then(|p| p.label.clone())
            .unwrap_or_else(|| format!("Pad {}", pad + 1))
    }

    /// "PAD 5 · HAT".
    fn pad_scope(&self, pad: usize) -> String {
        format!("Pad {} · {}", pad + 1, self.pad_name(pad))
    }

    fn ms_of_ticks(&self, ticks: f64) -> f32 {
        (ticks * 60_000.0 / (self.transport.bpm.max(1.0) * f64::from(PPQ))) as f32
    }

    /// The card for `knob`. `pad` is the pad's tuning (semitones) and
    /// decay (None: the sound plays out) from the Sample page, when the
    /// kit has the pad.
    pub fn card(&self, knob: Knob, pad: Option<(f32, Option<f32>)>) -> QLinkCard {
        let l = &self.levels;
        let mut c = match knob {
            Knob::Swing => {
                // As the transport bar says it: 50 % is straight, so "off".
                let a = self.transport.swing.amount;
                let text = if a == 50 {
                    "off".to_string()
                } else {
                    format!("{a} %")
                };
                QLinkCard::new(
                    "Swing",
                    "Transport",
                    &text,
                    f32::from(a.saturating_sub(50)) / 25.0,
                )
            }
            Knob::Tune => match pad {
                Some((st, _)) => {
                    let mut c = QLinkCard::new(
                        "Tune",
                        &self.pad_scope(self.last_pad),
                        &format!("{st:+.0} st").replace("+0 st", "0 st"),
                        ((st + 24.0) / 48.0).clamp(0.0, 1.0),
                    );
                    c.bipolar = true;
                    c
                }
                None => {
                    // No sound on the pad to tune: an empty ring.
                    let mut c = QLinkCard::new("Tune", &self.pad_scope(self.last_pad), "-", 0.5);
                    c.bipolar = true;
                    c
                }
            },
            Knob::Transpose => {
                let (scope, text, by) = match &self.transpose {
                    Some(t) => {
                        let text = mpfree_time_ui::view::transpose_text(mpfree_seq::Transpose {
                            by: t.by,
                            in_key: t.in_key,
                        });
                        (t.track.clone(), text, t.by)
                    }
                    None => (String::new(), "-".to_string(), 0),
                };
                let max = f32::from(mpfree_seq::MAX_TRANSPOSE);
                let mut c = QLinkCard::new(
                    "Transpose",
                    &scope,
                    &text,
                    ((f32::from(by) + max) / (2.0 * max)).clamp(0.0, 1.0),
                );
                c.bipolar = true;
                c
            }
            Knob::DrumsFilter => {
                let v = l.drums_filter;
                let mut c = QLinkCard::new("Filter", "Drums", &filter_text(v), (v + 100.0) / 200.0);
                c.bipolar = true;
                c
            }
            Knob::DrumsSend => {
                let p = send_pos(l.drums_send_db);
                QLinkCard::new("Delay send", "Drums", &pct(p), p)
            }
            Knob::Sound(k) => {
                let Some((sk, v, locked)) = self.sound_value(usize::from(k)) else {
                    return QLinkCard::default();
                };
                let (text, pos, bipolar) = sk.kind.read(v);
                let sound = self.group().map_or(0, |h| usize::from(h.0));
                let scope = format!(
                    "{} · {}",
                    self.held_name().unwrap_or_default(),
                    if locked {
                        "lock".to_string()
                    } else {
                        self.pad_name(sound)
                    }
                );
                let mut c = QLinkCard::new(&sk.name, &scope, &text, pos);
                c.bipolar = bipolar;
                if locked {
                    c.color = Some(LOCKED);
                }
                c
            }
            Knob::Velocity
            | Knob::Length
            | Knob::Nudge
            | Knob::Chance
            | Knob::Cond
            | Knob::Ratchet
            | Knob::NudgeTicks
            | Knob::Ramp
            | Knob::Join
            | Knob::Note => {
                let Some((pad, i, s)) = self.target_step() else {
                    return QLinkCard::default();
                };
                let scope = match self.held_name() {
                    Some(name) => format!("{name} · {}", self.pad_name(pad)),
                    None => format!("Step {} · {}", i + 1, self.pad_name(pad)),
                };
                match knob {
                    Knob::Note => {
                        // The lowest note; a chord says so in its name.
                        let name = if s.notes > 1 { "Chord" } else { "Note" };
                        QLinkCard::new(
                            name,
                            &scope,
                            &self.pad_name(usize::from(s.low)),
                            f32::from(s.low) / f32::from(self.note_top().max(1)),
                        )
                    }
                    Knob::Cond => {
                        let all = Cond::all();
                        let at = all.iter().position(|&c| c == s.cond).unwrap_or(0);
                        let text = if s.cond == Cond::Always {
                            "always".to_string()
                        } else {
                            s.cond.to_string()
                        };
                        QLinkCard::new(
                            "Condition",
                            &scope,
                            &text,
                            at as f32 / (all.len() - 1) as f32,
                        )
                    }
                    Knob::Ratchet => QLinkCard::new(
                        "Ratchet",
                        &scope,
                        &if s.ratchet <= 1 {
                            "off".to_string()
                        } else {
                            format!("{}×", s.ratchet)
                        },
                        f32::from(s.ratchet.saturating_sub(1))
                            / f32::from(mpfree_seq::MAX_RATCHET - 1),
                    ),
                    Knob::Ramp => {
                        let mut c = QLinkCard::new(
                            "Ramp",
                            &scope,
                            &ramp_text(s.ramp),
                            0.5 + f32::from(s.ramp) / f32::from(mpfree_seq::MAX_RAMP) / 2.0,
                        );
                        c.bipolar = true;
                        c
                    }
                    Knob::Join => {
                        let at = JOINS.iter().position(|&j| j == s.join).unwrap_or(0);
                        QLinkCard::new(
                            "Tie / Slide",
                            &scope,
                            join_text(s.join),
                            at as f32 / (JOINS.len() - 1) as f32,
                        )
                    }
                    Knob::NudgeTicks => {
                        let mut c = QLinkCard::new(
                            "Nudge",
                            &scope,
                            &format!("{:+} ticks", s.nudge).replace("+0 ticks", "0 ticks"),
                            (0.5 + s.nudge as f32 / self.step_ticks() as f32).clamp(0.0, 1.0),
                        );
                        c.bipolar = true;
                        c
                    }
                    Knob::Velocity => QLinkCard::new(
                        "Velocity",
                        &scope,
                        &s.velocity.to_string(),
                        f32::from(s.velocity) / 127.0,
                    ),
                    Knob::Length => {
                        let k = LENGTHS
                            .iter()
                            .position(|&x| x >= s.len)
                            .unwrap_or(LENGTHS.len() - 1);
                        QLinkCard::new(
                            "Length",
                            &scope,
                            &length_text(s.len),
                            k as f32 / (LENGTHS.len() - 1) as f32,
                        )
                    }
                    Knob::Nudge => {
                        let ms = self.ms_of_ticks(s.nudge as f64);
                        let mut c = QLinkCard::new(
                            "Nudge",
                            &scope,
                            &format!("{ms:+.0} ms").replace("+0 ms", "0 ms"),
                            (0.5 + s.nudge as f32 / self.step_ticks() as f32).clamp(0.0, 1.0),
                        );
                        c.bipolar = true;
                        c
                    }
                    _ => QLinkCard::new(
                        "Chance",
                        &scope,
                        &format!("{} %", s.chance),
                        f32::from(s.chance) / 100.0,
                    ),
                }
            }
        };
        c.scope = c.scope.to_uppercase();
        c
    }

    /// Q-Link `k` turned by `ticks` detents (`fine`: SHIFT held). The
    /// screen's values move at once; the engines hear the returned turn.
    pub fn turn(&mut self, k: usize, ticks: i32, fine: bool) -> Option<Turn> {
        let knob = *self.knobs().get(k)?;
        self.turn_knob(knob, ticks, fine)
    }

    /// Turn `knob` by `ticks` detents, whichever view shows (the Looper
    /// tab turns the line level with it).
    pub fn turn_knob(&mut self, knob: Knob, ticks: i32, fine: bool) -> Option<Turn> {
        if ticks == 0 {
            return None;
        }
        self.turned_at = Some(Instant::now());
        let d = ticks as f32;
        let l = &mut self.levels;
        Some(match knob {
            Knob::Swing => {
                let a = (i32::from(self.transport.swing.amount) + ticks).clamp(50, 75) as u8;
                self.transport.swing.amount = a;
                Turn::Swing(a)
            }
            Knob::Tune => Turn::Pad(knob, ticks),
            Knob::Transpose => {
                let t = self.transpose.as_mut()?;
                let max = i32::from(mpfree_seq::MAX_TRANSPOSE);
                let by = (i32::from(t.by) + ticks).clamp(-max, max) as i8;
                if by == t.by {
                    return None;
                }
                t.by = by;
                Turn::Transpose(by)
            }
            Knob::DrumsFilter => {
                let v = &mut l.drums_filter;
                *v = (*v + d * if fine { 0.5 } else { 2.0 }).clamp(-100.0, 100.0);
                Turn::Fx(PlayFx::Filter {
                    strip: StripId::Track(mixing::DRUMS),
                    position: *v,
                })
            }
            Knob::DrumsSend => {
                let db = &mut l.drums_send_db;
                let p = (send_pos(*db) + d * if fine { 0.005 } else { 0.02 }).clamp(0.0, 1.0);
                *db = send_db(p);
                Turn::Fx(PlayFx::Strip {
                    strip: StripId::Track(mixing::DRUMS),
                    id: mixer_ids::send(mixing::DELAY_RETURN),
                    value: *db,
                })
            }
            Knob::Sound(k) => {
                // Every step held takes the lock, with a note or not.
                let (sk, v, _) = self.sound_value(usize::from(k))?;
                let (addr, value) = (sk.addr, sk.kind.turn(v, ticks, fine));
                let pad = self.group()?.0;
                let a = StepAction::Lock {
                    pad,
                    steps: self.all_held_bits(),
                    addr,
                    value: Some(value),
                };
                self.apply_locally(a);
                Turn::Step(a)
            }
            Knob::Velocity
            | Knob::Length
            | Knob::Nudge
            | Knob::Chance
            | Knob::Cond
            | Knob::Ratchet
            | Knob::NudgeTicks
            | Knob::Ramp
            | Knob::Join
            | Knob::Note => {
                let (pad, i, s) = self.target_step()?;
                let change = match knob {
                    // A pad a detent, every note of every step set staying
                    // on the pads.
                    Knob::Note => {
                        let to = (i32::from(s.low) + ticks.signum())
                            .clamp(0, i32::from(self.note_top()))
                            as u8;
                        if to == s.low {
                            return None;
                        }
                        Change::Note(to)
                    }
                    Knob::Cond => Change::Cond(s.cond.step(ticks.signum())),
                    Knob::Ratchet => Change::Ratchet(
                        (i32::from(s.ratchet) + ticks.signum())
                            .clamp(1, i32::from(mpfree_seq::MAX_RATCHET))
                            as u8,
                    ),
                    Knob::NudgeTicks => {
                        Change::Nudge(s.nudge + Tick::from(ticks) * if fine { 1 } else { 2 })
                    }
                    Knob::Ramp => {
                        let max = i32::from(mpfree_seq::MAX_RAMP);
                        let to = (i32::from(s.ramp) + ticks * if fine { 1 } else { 6 })
                            .clamp(-max, max) as i8;
                        if to == s.ramp {
                            return None;
                        }
                        Change::Ramp(to)
                    }
                    Knob::Join => {
                        let at = JOINS.iter().position(|&j| j == s.join).unwrap_or(0) as i32;
                        let to = (at + ticks.signum()).clamp(0, JOINS.len() as i32 - 1) as usize;
                        if to as i32 == at {
                            return None;
                        }
                        Change::Join(JOINS[to])
                    }
                    Knob::Velocity => Change::Velocity(
                        (i32::from(s.velocity) + ticks * if fine { 1 } else { 2 }).clamp(1, 127)
                            as u8,
                    ),
                    Knob::Length => {
                        let k = LENGTHS
                            .iter()
                            .position(|&x| x >= s.len)
                            .unwrap_or(LENGTHS.len() - 1) as i32;
                        Change::Length(
                            LENGTHS
                                [(k + ticks.signum()).clamp(0, LENGTHS.len() as i32 - 1) as usize],
                        )
                    }
                    Knob::Nudge => {
                        Change::Nudge(s.nudge + Tick::from(ticks) * if fine { 2 } else { 10 })
                    }
                    _ => Change::Chance(
                        (i32::from(s.chance) + ticks * if fine { 1 } else { 5 }).clamp(1, 100)
                            as u8,
                    ),
                };
                // Several steps held: they all take it, as one undo.
                let (bits, n) = self.held_bits();
                let a = if n > 1 {
                    StepAction::ChangeSteps {
                        pad: pad as u8,
                        steps: bits,
                        change,
                    }
                } else {
                    StepAction::Change {
                        pad: pad as u8,
                        step: i,
                        change,
                    }
                };
                self.apply_locally(a);
                Turn::Step(a)
            }
        })
    }

    /// A step change shows at once; the engine's steps follow.
    fn apply_locally(&mut self, a: StepAction) {
        if let StepAction::Lock {
            pad,
            steps,
            addr,
            value: Some(v),
        } = a
        {
            if let Some(clip) = self.steps.clip.as_mut() {
                for step in (0..128).filter(|i| steps & (1u128 << i) != 0) {
                    match clip
                        .lock_values
                        .iter_mut()
                        .find(|l| (l.0, l.1, l.2) == (pad, step, addr))
                    {
                        Some(l) => l.3 = v,
                        None => clip.lock_values.push((pad, step, addr, v)),
                    }
                }
            }
            return;
        }
        let (pad, steps, change) = match a {
            StepAction::Change { pad, step, change } if step < 128 => (pad, 1u128 << step, change),
            StepAction::ChangeSteps { pad, steps, change } => (pad, steps, change),
            _ => return,
        };
        let Some(clip) = self.steps.clip.as_mut() else {
            return;
        };
        let size = clip.step;
        let Some((_, row)) = clip.rows.iter_mut().find(|(p, _)| *p == pad) else {
            return;
        };
        for step in (0..128).filter(|i| steps & (1u128 << i) != 0) {
            let Some(Some(s)) = row.get_mut(step) else {
                continue;
            };
            match change {
                Change::Velocity(v) => s.velocity = v,
                Change::Length(t) => s.len = t,
                Change::Nudge(n) => {
                    let half = size / 2;
                    s.nudge = n.clamp(-half, half - 1);
                }
                Change::Chance(c) => s.chance = c,
                Change::Cond(c) if c.ok() => s.cond = c,
                Change::Cond(_) => {}
                Change::Ratchet(r) => s.ratchet = r.clamp(1, mpfree_seq::MAX_RATCHET),
                Change::On(on) => s.on = on,
                Change::Ramp(r) => s.ramp = r.clamp(-mpfree_seq::MAX_RAMP, mpfree_seq::MAX_RAMP),
                Change::Join(j) => s.join = j,
                Change::Note(to) => {
                    s.high = to.saturating_add(s.high - s.low);
                    s.low = to;
                }
            }
        }
    }

    /// The engine's values for the Q-Links and the speakers.
    pub fn set_levels(&mut self, l: PlayLevels) {
        let fresh = self.turned_at.is_none_or(|t| t.elapsed() >= HOLD_TURNED);
        if fresh {
            self.levels = l;
        }
    }

    /// The transport: its swing too, unless a knob is turning it.
    pub fn set_transport(&mut self, t: TransportInfo) {
        let keep = self.turned_at.is_some_and(|at| at.elapsed() < HOLD_TURNED);
        let swing = self.transport.swing;
        self.transport = t;
        if keep {
            self.transport.swing = swing;
        }
        // Play's Follow: the page the playhead is on.
        if self.follow && self.on_play_rows() {
            if let Some((page, _)) = self.playhead().filter(|(p, _)| *p != self.page) {
                self.page = page;
                self.selected = None;
                self.picks = None;
            }
        }
        // Hits older than the window go.
        let window = (TIMING_BARS * t.meter.bar_ticks()) as f64;
        let now = t.position as f64;
        while self
            .hits
            .front()
            .is_some_and(|h| h.tick < now - window || h.tick > now + window)
        {
            self.hits.pop_front();
        }
    }

    pub fn set_steps(&mut self, s: StepsData) {
        let shown = |d: &StepsData| (d.track, d.clip.as_ref().map(|c| c.slot));
        let other = shown(&s) != shown(&self.steps);
        self.steps = s;
        if other {
            // Another track or clip (refactor C2's chip, a track picked):
            // the steps picked were the last one's.
            self.selected = None;
            self.picks = None;
        } else if let Some((pad, v)) = self.picks.clone() {
            // A step picked together that has no note now (UNDO took it)
            // leaves the steps picked.
            let row = self
                .steps
                .clip
                .as_ref()
                .map(|c| c.row(pad))
                .unwrap_or_default();
            let lit: Vec<usize> = v
                .iter()
                .copied()
                .filter(|&i| row.get(i).copied().flatten().is_some())
                .collect();
            if lit.len() != v.len() {
                self.set_picks(usize::from(pad), lit);
            }
        }
        let n = self.steps.clip.as_ref().map_or(16, |c| c.steps);
        let pages = n.div_ceil(PAGE).max(1);
        self.page = match self.on_pads {
            // A clip grown to reach the pads' page shows it.
            Some(p) => p.page.min(pages - 1),
            None => self.page.min(pages - 1),
        };
    }

    pub fn hit(&mut self, h: HitInfo) {
        if usize::from(h.pad) < 16 {
            // The pad hit last is the pad's own news (ToUi::PadDown).
            self.hits.push_back(h);
            while self.hits.len() > 256 {
                self.hits.pop_front();
            }
        }
    }

    /// The step playing on the page shown, and the page it is on.
    fn playhead(&self) -> Option<(usize, usize)> {
        let clip = self.steps.clip.as_ref()?;
        if !self.transport.state.rolling() {
            return None;
        }
        let s = clip.playing(self.transport.position)?;
        Some((s / PAGE, s % PAGE))
    }

    /// The synth's pads hold notes (not the Drums engine's sounds): Beats
    /// shows its pattern as scale rows.
    pub fn pitched(&self) -> bool {
        self.pads.iter().any(|p| p.pitch.is_some())
    }

    fn has_notes(&self, p: usize) -> bool {
        self.steps
            .clip
            .as_ref()
            .is_some_and(|c| c.row(p as u8).iter().any(Option::is_some))
    }

    fn note_of(&self, p: usize) -> Option<u8> {
        self.pads.get(p).and_then(|i| i.pitch).map(|x| x.note)
    }

    /// Scale rows: the pads in pitch order, lowest first (any with notes
    /// but no note of their own below them); with Fold, only those the
    /// clip uses, unless it uses none.
    pub fn note_rows(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..16)
            .filter(|&p| self.note_of(p).is_some() || self.has_notes(p))
            .collect();
        v.sort_by_key(|&p| (self.note_of(p).map_or(-1, i16::from), p));
        if self.fold && v.iter().any(|&p| self.has_notes(p)) {
            v.retain(|&p| self.has_notes(p));
        }
        v
    }

    /// Scale rows: the window's lowest row, as the octave's ‹ and › left
    /// it, else from the root at or under the lowest note used (within an
    /// octave), else the lowest root.
    pub fn low_row(&self, rows: &[usize]) -> usize {
        if let Some(low) = self.low {
            return low;
        }
        let note = |k: usize| self.note_of(rows[k]).map_or(0, i32::from);
        let root = |k: usize| {
            self.pads
                .get(rows[k])
                .and_then(|i| i.pitch)
                .is_some_and(|x| x.root)
        };
        match rows.iter().position(|&p| self.has_notes(p)) {
            Some(k) => (0..=k)
                .rev()
                .find(|&j| root(j) && note(j) + 12 > note(k))
                .unwrap_or(k),
            None => (0..rows.len()).find(|&j| root(j)).unwrap_or(0),
        }
    }

    /// The octave's ‹ (`up` false) or ›, with `n` note rows showing: the
    /// window moves to the row an octave down or up, stopping at the ends.
    /// False when it did not move.
    pub fn turn_octave(&mut self, up: bool, n: usize) -> bool {
        let rows = self.note_rows();
        let top = rows.len().saturating_sub(n.max(1));
        let low = self.low_row(&rows).min(top);
        let note = |k: usize| self.note_of(rows[k]).map_or(0, i32::from);
        let to = if up {
            (low + 1..=top)
                .find(|&j| note(j) >= note(low) + 12)
                .unwrap_or(top)
        } else {
            (0..low)
                .rev()
                .find(|&j| note(j) + 12 <= note(low))
                .unwrap_or(0)
        };
        self.low = Some(to);
        to != low
    }

    /// Fold on or off: the window starts again from the notes.
    pub fn toggle_fold(&mut self) {
        self.fold = !self.fold;
        self.low = None;
    }

    /// The pattern's lanes, most wanted first: the sounds with notes, the
    /// The pads of the pattern's lanes, most wanted first ([`Self::lanes`]).
    #[cfg(test)]
    pub fn lane_pads(&self) -> Vec<usize> {
        self.lanes().iter().map(|l| l.pad).collect()
    }

    /// pad hit last, then the kit's other sounds, then the rest. On a
    /// synth track, the line (STEP SEQ's) and then the scale rows, lowest
    /// first (the grid shows them high on top).
    fn lanes(&self) -> Vec<Lane> {
        let has_notes = |p: usize| self.has_notes(p);
        let has_sound = |p: usize| self.pads.get(p).is_some_and(|i| i.label.is_some());
        if self.on_play_rows() && !self.pitched() {
            // Play's rows: the bank's 16 pads in order, empty ones too.
            let from = self.pad_page * 16;
            return (from..from + 16)
                .map(|p| Lane {
                    label: Some(pad_label(p)),
                    empty: !has_sound(p),
                    ..self.lane(p)
                })
                .collect();
        }
        // The lane on the pads comes first, so it always shows.
        let on_pads = self.on_pads.map(|s| usize::from(s.sound));
        let mut wanted: Vec<usize> = on_pads.into_iter().collect();
        if self.pitched() {
            wanted.extend(self.note_rows());
            // The lock lanes go under the scale rows (board 4).
            return wanted
                .into_iter()
                .map(|p| self.lane(p))
                .chain(self.lock_lanes_shown())
                .chain(self.value_lanes_shown())
                .chain(self.sound_lanes_shown())
                .collect();
        }
        // Any of a kit's 128 pads (the synth's 16); the empty ones of the
        // page on the pads last.
        let all = 0..self.pads.len().max(16);
        let page =
            (self.pad_page * 16..self.pad_page * 16 + 16).filter(|&p| p < self.pads.len().max(16));
        wanted.extend(all.clone().filter(|&p| has_notes(p)));
        if has_sound(self.last_pad) {
            wanted.push(self.last_pad);
        }
        wanted.extend(all.filter(|&p| has_sound(p) && !has_notes(p) && p != self.last_pad));
        wanted.extend(page.filter(|&p| !has_sound(p) && !has_notes(p) && p != self.last_pad));
        let mut order: Vec<usize> = Vec::with_capacity(16);
        for p in wanted {
            if !order.contains(&p) {
                order.push(p);
            }
        }
        let mut lanes: Vec<Lane> = order.into_iter().map(|p| self.lane(p)).collect();
        // The Sequencer's lock lanes, after the sounds (the grid puts each
        // under its sound).
        lanes.extend(self.lock_lanes_shown());
        lanes.extend(self.value_lanes_shown());
        lanes.extend(self.sound_lanes_shown());
        lanes
    }

    /// Continue's lanes on the clip shown (composing tools S3, board B):
    /// read only, numbered on from the Velocity and Chance lanes.
    pub fn sound_lanes(&self) -> &[crate::time::SoundSteps] {
        match self.steps.clip.as_ref() {
            Some(c) if self.sequencer => &c.sound_lanes,
            _ => &[],
        }
    }

    /// Lane number `id` (as the grid numbers lock lanes) when it is one
    /// of Continue's.
    pub fn sound_lane_at(&self, id: usize) -> Option<&crate::time::SoundSteps> {
        let n = self.lock_lanes().len() + self.value_lanes().len();
        self.sound_lanes().get(id.checked_sub(n)?)
    }

    /// What a tap on Continue's lane `id` says: what it does and where it
    /// is changed. None for any other lane.
    pub fn sound_lane_says(&self, id: usize) -> Option<String> {
        let s = self.sound_lane_at(id)?;
        let name = self.lock_name(s.addr);
        Some(if s.on {
            format!(
                "steps: Continue moves {name} with the phrase, under your locks · \
                 turn it off or take it out in Notes (the lane chip)"
            )
        } else {
            format!("steps: Continue's {name} lane is off: your knob plays as it is set · turn it on in Notes")
        })
    }

    /// Continue's lanes as the Steps show them, after the Velocity and
    /// Chance lanes.
    fn sound_lanes_shown(&self) -> impl Iterator<Item = Lane> + '_ {
        let n = self.lock_lanes().len() + self.value_lanes().len();
        self.sound_lanes()
            .iter()
            .enumerate()
            .map(move |(j, s)| self.sound_lane(n + j, s))
    }

    /// Lane `id`: Continue's lane `s` on the page, a bar where it holds
    /// the knob, in green (board B), read only; faint with why while off.
    fn sound_lane(&self, id: usize, s: &crate::time::SoundSteps) -> Lane {
        let from = self.page * PAGE;
        let sub = if s.on {
            "Continue · under your locks".to_string()
        } else {
            "Continue · off".to_string()
        };
        Lane {
            pad: crate::play_widgets::LOCK_LANE + id,
            name: self.lock_name(s.addr),
            // A lock lane row's colour isn't drawn: the grid paints its
            // own inks, Continue's in the theme's good (`paint_lock_lane`).
            color: LOCKED,
            muted: false,
            steps: Vec::new(),
            marks: Vec::new(),
            note: None,
            root: false,
            label: None,
            empty: false,
            away: false,
            tag: None,
            lock: Some(crate::play_widgets::LockCells {
                sub,
                owner: None,
                cells: (from..from + PAGE)
                    .map(|i| {
                        let v = s.values.get(i).copied().flatten()?;
                        Some(self.lock_cell(s.addr, v))
                    })
                    .collect(),
                opens_rows: false,
                moved: false,
                values: None,
                silent: (!s.on)
                    .then(|| "off: your knob plays as it is set · On in Notes".to_string()),
                continues: true,
            }),
        }
    }

    /// The Velocity and Chance lanes on the clip shown (refactor D3), by
    /// sound. Their numbers among the lanes come after the lock lanes'.
    pub fn value_lanes(&self) -> Vec<(u8, NoteValue)> {
        if !self.sequencer {
            return Vec::new();
        }
        let Some(slot) = self.steps.clip.as_ref().map(|c| c.slot) else {
            return Vec::new();
        };
        let mut v: Vec<(u8, NoteValue)> = self
            .value_lanes
            .iter()
            .filter(|(t, s, ..)| (*t, *s) == (self.steps.track, slot))
            .map(|&(_, _, row, kind)| (row, kind))
            .collect();
        v.sort();
        v
    }

    /// Lane number `id` (as the grid numbers lock lanes) when it is a
    /// Velocity or Chance lane: its sound and which.
    pub fn value_lane_at(&self, id: usize) -> Option<(u8, NoteValue)> {
        let n = self.lock_lanes().len();
        self.value_lanes().get(id.checked_sub(n)?).copied()
    }

    /// The Velocity and Chance lanes as the Steps show them, numbered on
    /// from the lock lanes.
    fn value_lanes_shown(&self) -> impl Iterator<Item = Lane> + '_ {
        let n = self.lock_lanes().len();
        self.value_lanes()
            .into_iter()
            .enumerate()
            .map(move |(j, (row, kind))| self.value_lane(n + j, row, kind))
    }

    /// Lane `id`: sound `row`'s velocity or chance on the page, a bar a
    /// step, in the sound's colour (refactor D3).
    fn value_lane(&self, id: usize, row: u8, kind: NoteValue) -> Lane {
        let from = self.page * PAGE;
        let r = self.steps.clip.as_ref().map_or(&[][..], |c| c.row(row));
        let (min, max) = kind.range();
        let picked = self
            .group()
            .filter(|(sound, _)| *sound == row)
            .map(|(_, steps)| steps.clone())
            .into_iter()
            .flatten()
            .chain(
                self.selected
                    .filter(|(p, _)| *p == usize::from(row))
                    .map(|(_, i)| i),
            )
            .filter(|i| i / PAGE == self.page)
            .map(|i| i % PAGE)
            .collect();
        Lane {
            pad: crate::play_widgets::LOCK_LANE + id,
            name: kind.name().to_string(),
            color: self.lane(usize::from(row)).color,
            muted: false,
            steps: Vec::new(),
            marks: Vec::new(),
            note: None,
            root: false,
            label: None,
            empty: false,
            away: false,
            tag: None,
            lock: Some(crate::play_widgets::LockCells {
                sub: self.pad_name(usize::from(row)),
                owner: Some(usize::from(row)),
                cells: Vec::new(),
                opens_rows: false,
                moved: false,
                values: Some(crate::play_widgets::ValueCells {
                    min,
                    max,
                    cells: (from..from + PAGE)
                        .map(|i| r.get(i).copied().flatten().map(|s| (kind.of(&s), s.on)))
                        .collect(),
                    picked,
                    percent: kind == NoteValue::Chance,
                }),
                silent: None,
                continues: false,
            }),
        }
    }

    /// A Velocity or Chance lane picked on the Lanes list, under sound
    /// `row`: it shows on the clip's Steps. Its number among the lanes;
    /// None with no clip.
    pub fn add_value_lane(&mut self, row: u8, kind: NoteValue) -> Option<usize> {
        let slot = self.steps.clip.as_ref()?.slot;
        let at = (self.steps.track, slot, row, kind);
        if !self.value_lanes.contains(&at) {
            self.value_lanes.push(at);
        }
        let n = self.lock_lanes().len();
        self.value_lanes()
            .iter()
            .position(|l| *l == (row, kind))
            .map(|j| n + j)
    }

    /// A Velocity or Chance lane's ×: it goes (the steps keep their
    /// values). Its name and sound, for the hint line.
    pub fn clear_value_lane(&mut self, id: usize) -> Option<String> {
        let (row, kind) = self.value_lane_at(id)?;
        let slot = self.steps.clip.as_ref()?.slot;
        let track = self.steps.track;
        self.value_lanes.retain(|l| *l != (track, slot, row, kind));
        Some(format!(
            "steps: the {} lane under {} is off (the steps keep their values)",
            kind.name(),
            self.pad_name(usize::from(row))
        ))
    }

    /// A stroke on Velocity or Chance lane `id` lifted (refactor D3):
    /// each step on the page with its new value. The steps change on the
    /// screen at once, and the step action makes them one edit, so one
    /// UNDO. What to say, or why nothing.
    pub fn value_stroke(
        &mut self,
        id: usize,
        changed: &[(usize, u8)],
    ) -> Result<(StepAction, String), String> {
        let (row, kind) = self.value_lane_at(id).ok_or("steps: that lane is gone")?;
        let from = self.page * PAGE;
        let mut values = [0u8; 16];
        for &(col, v) in changed.iter().filter(|(c, _)| *c < PAGE) {
            values[col] = v;
        }
        let c = self
            .steps
            .clip
            .as_mut()
            .ok_or("steps: tap a step to start a pattern first")?;
        if let Some((_, r)) = c.rows.iter_mut().find(|(p, _)| *p == row) {
            for (col, &v) in values.iter().enumerate().filter(|(_, v)| **v > 0) {
                if let Some(Some(s)) = r.get_mut(from + col) {
                    match kind {
                        NoteValue::Velocity => s.velocity = v,
                        NoteValue::Chance => s.chance = v,
                    }
                }
            }
        }
        let n = values.iter().filter(|v| **v > 0).count();
        let line = format!(
            "steps: {} of {} on {n} step{} (UNDO takes it back)",
            kind.name(),
            self.pad_name(usize::from(row)),
            if n == 1 { "" } else { "s" }
        );
        Ok((
            StepAction::Values {
                pad: row,
                from,
                kind,
                values,
            },
            line,
        ))
    }

    /// The wheel on a Velocity or Chance lane's step (`cell` is the lane
    /// id × 16 + the step on the page): its value up or down five a
    /// detent, one with SHIFT, as one edit.
    pub fn turn_value(
        &mut self,
        cell: usize,
        delta: i32,
        fine: bool,
    ) -> Result<(StepAction, String), String> {
        let (id, col) = (cell / PAGE, cell % PAGE);
        let (row, kind) = self.value_lane_at(id).ok_or("steps: that lane is gone")?;
        let i = self.page * PAGE + col;
        let c = self
            .steps
            .clip
            .as_ref()
            .ok_or("steps: tap a step to start a pattern first")?;
        let s = c
            .rows
            .iter()
            .find(|(p, _)| *p == row)
            .and_then(|(_, r)| r.get(i).copied().flatten())
            .ok_or_else(|| format!("steps: no note on step {} to set", i + 1))?;
        let (min, max) = kind.range();
        let by = delta * if fine { 1 } else { 5 };
        let to = (i32::from(kind.of(&s)) + by).clamp(i32::from(min), i32::from(max));
        let to = u8::try_from(to).unwrap_or(max);
        let (a, _) = self.value_stroke(id, &[(col, to)])?;
        Ok((
            a,
            format!("steps: {} {} on step {}", kind.name(), kind.text(to), i + 1),
        ))
    }

    /// Sound `row`'s colour on the Steps (a Velocity or Chance lane's
    /// row on the Lanes list).
    pub fn sound_color(&self, row: u8) -> Color {
        self.lane(usize::from(row)).color
    }

    /// What + Lane offers before the locks: the pad hit last's Velocity
    /// and Chance (refactor D3), each with what it is on and whether its
    /// lane shows already. None on the track's line or a synth's rows.
    pub fn value_choices(&self) -> Vec<(u8, NoteValue, String, bool)> {
        let Ok(row) = u8::try_from(self.last_pad) else {
            return Vec::new();
        };
        // A kit's sounds (a synth's scale rows share their lanes).
        if row == LINE || self.steps.clip.is_none() || self.pitched() {
            return Vec::new();
        }
        let shown = self.value_lanes();
        let on = format!(
            "{} · the pad hit last · drawn with a finger",
            self.pad_name(self.last_pad)
        );
        NoteValue::ALL
            .into_iter()
            .map(|k| (row, k, on.clone(), shown.contains(&(row, k))))
            .collect()
    }

    /// The Sequencer's lock lanes as the Steps show them.
    fn lock_lanes_shown(&self) -> impl Iterator<Item = Lane> + '_ {
        self.lock_lanes()
            .into_iter()
            .enumerate()
            .map(|(id, l)| self.lock_lane(id, l))
    }

    /// The Sequencer's lock lanes, in order: every setting the clip
    /// locks, and the lanes added, by row and setting.
    pub fn lock_lanes(&self) -> Vec<LockLane> {
        if !self.sequencer {
            return Vec::new();
        }
        let Some(c) = self.steps.clip.as_ref() else {
            return Vec::new();
        };
        let mut v: Vec<LockLane> = c
            .lock_values
            .iter()
            .map(|&(row, _, addr, _)| LockLane { row, addr })
            .chain(
                self.added_lanes
                    .iter()
                    .filter(|(t, slot, _)| (*t, *slot) == (self.steps.track, c.slot))
                    .map(|(_, _, l)| *l),
            )
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// The knob a lock lane's setting turns, if the screen knows it.
    fn lock_knob(&self, addr: RelAddr) -> Option<&SoundKnob> {
        self.lock_knobs.iter().find(|k| k.addr == addr)
    }

    /// A lock lane's name, as its knob or the inspector names it.
    pub fn lock_name(&self, addr: RelAddr) -> String {
        // Made for an instrument the track doesn't play now (F1): its
        // name as it was made, not the name of that number now.
        if let Some(s) = self.silent_lock(addr) {
            return s
                .made_for
                .param_name(addr.param)
                .map_or_else(|| format!("Control {}", addr.param), str::to_string);
        }
        self.lock_knob(addr)
            .map_or_else(|| self.lock_text(addr, 0.0).0, |k| k.name.clone())
    }

    /// A lock's value as text and where its bar reaches.
    fn lock_cell(&self, addr: RelAddr, v: f32) -> (f32, String) {
        if self.silent_lock(addr).is_some() {
            return (0.5, format!("{v:.2}"));
        }
        match self.lock_knob(addr) {
            Some(k) => {
                let (text, pos, _) = k.kind.read(v);
                (pos, text)
            }
            None => (0.5, self.lock_text(addr, v).1),
        }
    }

    /// What of the track a track lock sets: its mix (volume and pan),
    /// its FX (a send or an insert), or the whole step.
    fn track_part(addr: RelAddr) -> String {
        use mpfree_play::mpfree_param::midi::{self, Midi};
        use mpfree_play::mpfree_param::OnTrack;
        match addr.on {
            OnTrack::Strip
                if addr.param == mpfree_fx::ids::mixer::VOLUME
                    || addr.param == mpfree_fx::ids::mixer::PAN =>
            {
                "track mix".to_string()
            }
            OnTrack::Strip | OnTrack::Insert(_) => "track FX".to_string(),
            OnTrack::Inst => "the synth".to_string(),
            // Outside gear's controls (the MIDI out lanes, board 4).
            OnTrack::Midi => match midi::of(addr.param) {
                Some(Midi::Cc(n)) => format!("CC {n}"),
                Some(Midi::Bend) => "pitch bend".to_string(),
                Some(Midi::Pressure) => "pressure".to_string(),
                None => "MIDI out".to_string(),
            },
            _ => "whole step".to_string(),
        }
    }

    /// Lock lane `id` on the page shown.
    fn lock_lane(&self, id: usize, l: LockLane) -> Lane {
        let clip = self.steps.clip.as_ref();
        let from = self.page * PAGE;
        // Short: the Steps' names column is narrow (the hook shows the
        // sound it hangs under).
        let sub = if l.row != LINE {
            format!("lock · {}", self.pad_name(usize::from(l.row)))
        } else if l.addr.on == mpfree_play::mpfree_param::OnTrack::Midi {
            // A gear's control says what it sends (board 4: "CC 43").
            Self::track_part(l.addr)
        } else {
            format!("lock · {}", Self::track_part(l.addr))
        };
        let gear = l.row == LINE && l.addr.on == mpfree_play::mpfree_param::OnTrack::Midi;
        let moved = gear && self.gear_moved.contains(&self.lane_target(l));
        // Locks made for an instrument the track doesn't play now (F1):
        // named as they were made, and said why they don't play.
        let silent = self.silent_lock(l.addr);
        let sub = silent.map_or(sub, |s| format!("lock · {}", s.made_for.name));
        Lane {
            pad: crate::play_widgets::LOCK_LANE + id,
            name: self.lock_name(l.addr),
            color: LOCKED,
            muted: false,
            steps: Vec::new(),
            marks: Vec::new(),
            note: None,
            root: false,
            label: None,
            empty: false,
            away: false,
            tag: None,
            lock: Some(crate::play_widgets::LockCells {
                sub,
                owner: (l.row != LINE).then_some(usize::from(l.row)),
                cells: (from..from + PAGE)
                    .map(|i| {
                        let v = clip?.lock_value(l.row, i, l.addr)?;
                        Some(self.lock_cell(l.addr, v))
                    })
                    .collect(),
                opens_rows: gear,
                moved,
                values: None,
                silent: silent.map(|s| s.line(l.addr.param)),
                continues: false,
            }),
        }
    }

    /// What the Steps say of the clip's locks on instrument control
    /// `addr`, when they were made for an instrument the track doesn't
    /// play now (step sequencer refactor F1).
    pub fn silent_lock(&self, addr: RelAddr) -> Option<&crate::time::SilentLocks> {
        if addr.on != mpfree_play::mpfree_param::OnTrack::Inst {
            return None;
        }
        let s = self.steps.clip.as_ref()?.silent.as_ref()?;
        s.params.contains(&addr.param).then_some(s)
    }

    /// The setting lock lane `l` locks, on the Sequencer's track.
    fn lane_target(&self, l: LockLane) -> mpfree_play::mpfree_param::ParamAddr {
        l.addr.on(u8::try_from(self.steps.track).unwrap_or(u8::MAX))
    }

    /// Gear lane `id`'s name tapped (LFO to CC): its mod rows, empty
    /// until the matrix says what moves it. None for a lane that isn't a
    /// gear's control.
    pub fn lane_rows_for(&self, id: usize) -> Option<LaneRowsOpen> {
        let l = *self.lock_lanes().get(id)?;
        if l.row != LINE || l.addr.on != mpfree_play::mpfree_param::OnTrack::Midi {
            return None;
        }
        Some(LaneRowsOpen {
            target: self.lane_target(l),
            title: format!("{} · {}", self.lock_name(l.addr), Self::track_part(l.addr)),
            rows: Vec::new(),
            can_add: true,
        })
    }

    /// A lock lane's step `col` of the page tapped: a step with a lock
    /// loses it, one without takes the setting's own value (a drag or the
    /// wheel then sets it). The step action and what to say, or why not.
    pub fn tap_lock(&mut self, id: usize, col: usize) -> Result<(StepAction, String), String> {
        let l = *self
            .lock_lanes()
            .get(id)
            .ok_or("steps: that lane is gone")?;
        let i = self.page * PAGE + col;
        let c = self
            .steps
            .clip
            .as_ref()
            .ok_or("steps: tap a step to start a pattern first")?;
        if i >= c.steps.min(128) {
            return Err("steps: past the clip's end".to_string());
        }
        let name = self.lock_name(l.addr);
        let steps = 1u128 << i;
        if c.lock_value(l.row, i, l.addr).is_some() {
            // Off; the lane stays though its last lock goes.
            self.keep_lane(l);
            if let Some(c) = self.steps.clip.as_mut() {
                c.lock_values
                    .retain(|v| !((v.0, v.1, v.2) == (l.row, i, l.addr)));
            }
            let a = StepAction::Lock {
                pad: l.row,
                steps,
                addr: l.addr,
                value: None,
            };
            return Ok((a, format!("steps: {name} unlocked on step {}", i + 1)));
        }
        if let Some(s) = self.silent_lock(l.addr) {
            return Err(format!("steps: {}: × takes them off", s.line(l.addr.param)));
        }
        let own = self
            .lock_knob(l.addr)
            .map(|k| k.own)
            .ok_or_else(|| format!("steps: {name} can't be locked from here yet"))?;
        let a = StepAction::Lock {
            pad: l.row,
            steps,
            addr: l.addr,
            value: Some(own),
        };
        // A sound's lock plays with its hit: say so on a step without one.
        let hit = l.row == LINE || c.row(l.row).get(i).copied().flatten().is_some();
        self.apply_locally(a);
        let text = self.lock_cell(l.addr, own).1;
        let then = if hit {
            "drag it, or hold it and turn the wheel".to_string()
        } else {
            format!(
                "it plays once {} hits there",
                self.pad_name(usize::from(l.row))
            )
        };
        Ok((
            a,
            format!("steps: {name} locked on step {} at {text} ({then})", i + 1),
        ))
    }

    /// A lock lane's cell (its number times 16 plus the step on the page)
    /// turned `delta` detents (`fine`: SHIFT held), from its lock or, on
    /// a step without one, from the setting's own value.
    pub fn turn_lock(
        &mut self,
        cell: usize,
        delta: i32,
        fine: bool,
    ) -> Result<(StepAction, String), String> {
        let (id, col) = (cell / PAGE, cell % PAGE);
        let l = *self
            .lock_lanes()
            .get(id)
            .ok_or("steps: that lane is gone")?;
        let i = self.page * PAGE + col;
        let c = self
            .steps
            .clip
            .as_ref()
            .ok_or("steps: tap a step to start a pattern first")?;
        if i >= c.steps.min(128) {
            return Err("steps: past the clip's end".to_string());
        }
        let name = self.lock_name(l.addr);
        let k = self
            .lock_knob(l.addr)
            .cloned()
            .ok_or_else(|| format!("steps: {name} can't be set from here yet"))?;
        let from = c.lock_value(l.row, i, l.addr).unwrap_or(k.own);
        let to = k.kind.turn(from, delta, fine);
        let a = StepAction::Lock {
            pad: l.row,
            steps: 1u128 << i,
            addr: l.addr,
            value: Some(to),
        };
        self.apply_locally(a);
        let text = self.lock_cell(l.addr, to).1;
        Ok((a, format!("steps: {name} {text} on step {}", i + 1)))
    }

    /// A lock lane's ×: it goes, its locks too. The step action, if it
    /// had locks.
    pub fn clear_lock_lane(&mut self, id: usize) -> Option<StepAction> {
        let l = *self.lock_lanes().get(id)?;
        self.added_lanes.retain(|(_, _, a)| *a != l);
        let c = self.steps.clip.as_mut()?;
        let mut steps = 0u128;
        for v in c
            .lock_values
            .iter()
            .filter(|v| (v.0, v.2) == (l.row, l.addr))
        {
            if v.1 < 128 {
                steps |= 1u128 << v.1;
            }
        }
        c.lock_values.retain(|v| (v.0, v.2) != (l.row, l.addr));
        (steps != 0).then_some(StepAction::Lock {
            pad: l.row,
            steps,
            addr: l.addr,
            value: None,
        })
    }

    /// ERASE held on a lock lane's step `col`: its lock comes off (the
    /// lane stays). None when that step has no lock.
    pub fn erase_lock(&mut self, id: usize, col: usize) -> Option<StepAction> {
        let l = *self.lock_lanes().get(id)?;
        let i = self.page * PAGE + col;
        self.steps.clip.as_ref()?.lock_value(l.row, i, l.addr)?;
        self.tap_lock(id, col).ok().map(|(a, _)| a)
    }

    /// A swipe on the Sequencer's Steps with lock lanes: `delta` rows on
    /// (the rows below show), up to `last`.
    pub fn scroll_steps(&mut self, delta: i32, last: usize) {
        self.steps_top = (self.steps_top as i32 + delta).clamp(0, last as i32) as usize;
    }

    /// A setting picked on the Lanes list (+ Lane): its lock lane shows,
    /// with no locks yet.
    /// Its number among the lock lanes; None with no clip.
    pub fn add_lock_lane(&mut self, l: LockLane) -> Option<usize> {
        self.keep_lane(l);
        self.lock_lanes().iter().position(|x| *x == l)
    }

    /// Lane `l` stays on the clip's Steps with no locks.
    fn keep_lane(&mut self, l: LockLane) {
        let Some(slot) = self.steps.clip.as_ref().map(|c| c.slot) else {
            return;
        };
        let at = (self.steps.track, slot, l);
        if !self.added_lanes.contains(&at) {
            self.added_lanes.push(at);
        }
    }

    /// What + Lane offers: the settings of the pad hit last, then the
    /// track's, each with its name, what it is on, and whether its lane
    /// shows already.
    pub fn lane_choices(&self) -> Vec<(LockLane, String, String, bool)> {
        let shown = self.lock_lanes();
        let pad = self.last_pad;
        let track = if self.steps.track_name.is_empty() {
            format!("Track {}", self.steps.track + 1)
        } else {
            self.steps.track_name.clone()
        };
        let mut v: Vec<(LockLane, String, String, bool)> = Vec::new();
        for k in &self.lock_knobs {
            let l = LockLane::of(k.addr);
            let on = if k.addr.on == mpfree_play::mpfree_param::OnTrack::Midi {
                // The gear the track plays on, and what goes to it.
                let gear = self.gear.as_deref().unwrap_or("MIDI out");
                format!("{gear} · {}", Self::track_part(k.addr))
            } else if l.row == LINE {
                format!("{track} · {}", Self::track_part(k.addr))
            } else if usize::from(l.row) == pad {
                format!("{} · the pad hit last", self.pad_name(pad))
            } else {
                continue;
            };
            v.push((l, k.name.clone(), on, shown.contains(&l)));
        }
        // The pad's first, then the track's.
        v.sort_by_key(|(l, ..)| l.row == LINE);
        v
    }

    /// Pad `p`'s lane on the page shown.
    fn lane(&self, p: usize) -> Lane {
        let clip = self.steps.clip.as_ref();
        let from = self.page * PAGE;
        let row = clip.map_or(&[][..], |c| c.row(p as u8));
        let locks = clip.map_or(&[][..], |c| c.locks(p as u8));
        let pitch = self.pads.get(p).and_then(|i| i.pitch);
        Lane {
            pad: p,
            name: self.pad_name(p),
            // The line (the synth's steps) takes its pen's colour.
            color: self
                .pads
                .get(p)
                .or_else(|| {
                    let pen = self.on_pads.filter(|_| p == usize::from(LINE))?.pen;
                    self.pads.get(usize::from(*pen.pads().first()?))
                })
                .and_then(PadInfo::color)
                .unwrap_or(draw::FX),
            // A synth's pads have no mutes (they play notes); a kit's
            // are the track's, on any bank (step 10).
            muted: !self.pitched() && p < 128 && self.pad_mutes >> p & 1 == 1,
            steps: (from..from + PAGE)
                .map(|i| row.get(i).copied().flatten().map_or(0, |s| s.velocity))
                .collect(),
            marks: marks(row, locks, from, self.step_ticks()),
            note: pitch.map(|x| x.note),
            root: pitch.is_some_and(|x| x.root),
            label: None,
            empty: false,
            away: self.pads.get(p).is_some_and(|i| i.away),
            tag: self.pads.get(p).and_then(|i| i.tag),
            lock: None,
        }
    }

    /// Play shows its rows: the armed track's pads, a bank at a time,
    /// under the head with the track switch (the Play, Pads and Sequencer
    /// redesign, Jay 18 Nov). The Sequencer's Steps keep the pattern's
    /// lanes, most wanted first.
    pub fn on_play_rows(&self) -> bool {
        self.view == PlayView::All && !self.sequencer
    }

    /// A swipe on Play's rows: `delta` rows on (the rows below show). On
    /// a synth's scale rows, high on top, the window goes down as far.
    /// `n` is how many note rows show.
    pub fn scroll_rows(&mut self, delta: i32, n: usize) {
        if self.pitched() {
            let rows = self.note_rows();
            let top = rows.len().saturating_sub(n.max(1));
            let low = self.low_row(&rows).min(top) as i32;
            self.low = Some((low - delta).clamp(0, top as i32) as usize);
            return;
        }
        self.rows_top = (self.rows_top as i32 + delta).clamp(0, 15) as usize;
    }

    /// Fill the pattern panel.
    pub fn fill_steps(&self, g: &mut StepGrid) {
        // On the Sequencer's Steps a finger held on a step picks it.
        g.hold_picks = self.view == PlayView::Beats;
        let clip = self.steps.clip.as_ref();
        let first = clip.map_or("Pattern", |c| c.name.as_str());
        // The Sequencer's Steps: the clip's name is a chip that lists the
        // track's clips to edit (refactor C2), once there is a clip.
        let chip = (self.sequencer && self.view == PlayView::Beats)
            .then_some(clip)
            .flatten()
            .map(|c| c.name.clone());
        let title = if chip.is_some() {
            self.steps.track_name.clone()
        } else if self.steps.track_name.is_empty() {
            first.to_string()
        } else {
            format!("{first} · {}", self.steps.track_name)
        };
        // The step size chip (refactor D1): the clip's step size, on the
        // Sequencer's Steps once there is a clip.
        let size_name = clip.and_then(|c| mpfree_seq::steps::size_name(c.step));
        let size = chip.as_ref().and(size_name).map(str::to_string);
        // Bars of the meter, from the clip's length (its steps of its own
        // size, the last one perhaps short).
        let bar = self.transport.meter.bar_ticks().max(1);
        let bars = clip.map_or(1, |c| {
            let length = (c.song_length * c.step as f64 / c.song_step.max(1e-9)).round() as Tick;
            (length.max(1) + bar - 1) / bar
        });
        let pages = clip.map_or(1, |c| c.steps.div_ceil(PAGE).max(1));
        let bars_text = format!("{bars} bar{}", if bars == 1 { "" } else { "s" });
        let mut right = match (&size, size_name) {
            (Some(_), _) => bars_text,
            (None, Some(n)) => format!("{n} · {bars_text}"),
            (None, None) => format!("1/16 · {bars_text}"),
        };
        if let Some(s) = self.on_pads {
            // STEP SEQ: which page the pads are, and its PAD BANK.
            let letter = (b'A' + (s.page % 4) as u8) as char;
            right.push_str(&format!(" · pads: page {} · BANK {letter}", s.page + 1));
        } else if clip.is_none() {
            right.push_str(" · tap a step to start one");
        } else if let Some(other) = self.steps.playing.as_ref().filter(|_| chip.is_some()) {
            // A clip picked to edit while another plays: which one is heard.
            right.push_str(&format!(" · {other} plays"));
        } else if self.view == PlayView::Beats {
            right.push_str(" · hold a step to edit it");
        }
        let steps = clip.map_or(PAGE, |c| c.steps.saturating_sub(self.page * PAGE).min(PAGE));
        let play = self
            .playhead()
            .filter(|(p, _)| *p == self.page)
            .map(|(_, s)| s);
        let selected = match self.view {
            PlayView::Beats => self
                .selected
                .filter(|(_, i)| i / PAGE == self.page)
                .map(|(p, i)| (p, i % PAGE)),
            _ => None,
        };
        let lanes = self.lanes();
        if g.title != title {
            g.title = title;
        }
        if g.chip != chip {
            g.chip = chip;
        }
        if g.size != size {
            g.size = size;
        }
        if g.right != right {
            g.right = right;
        }
        if g.lanes != lanes {
            g.lanes = lanes;
        }
        if g.steps != steps {
            g.steps = steps;
        }
        if g.play != play {
            g.play = play;
        }
        if g.selected != selected {
            g.selected = selected;
        }
        // The step pads held, on the page shown: outlined too.
        let held: Vec<(usize, usize)> = self
            .group()
            .map(|(sound, steps)| {
                steps
                    .iter()
                    .filter(|i| *i / PAGE == self.page)
                    .map(|i| (usize::from(*sound), i % PAGE))
                    .collect()
            })
            .unwrap_or_default();
        if g.held != held {
            g.held = held;
        }
        let length = clip.map_or(0, |c| c.steps);
        if (g.page, g.pages, g.length) != (self.page, pages, length) {
            (g.page, g.pages, g.length) = (self.page, pages, length);
        }
        let on_pads = self.on_pads.map(|s| usize::from(s.sound));
        if g.on_pads != on_pads {
            g.on_pads = on_pads;
        }
        let pitched = self.pitched().then(|| crate::play_widgets::Pitched {
            fold: self.fold,
            low: self.low_row(&self.note_rows()),
        });
        if g.pitched != pitched {
            g.pitched = pitched;
        }
        if g.top != self.steps_top {
            g.top = self.steps_top;
        }
        let add_lane = self.sequencer;
        if g.add_lane != add_lane {
            g.add_lane = add_lane;
        }
        let bank = self.on_play_rows().then(|| BankHead {
            track: self.track.name.clone(),
            sub: self.track.sub.clone(),
            color: self.track.color,
            switch: self.track.switch,
            bank: (!self.pitched()).then_some(self.pad_page),
            follow: self.follow,
            top: self.rows_top,
        });
        if g.bank != bank {
            g.bank = bank;
        }
        // A gear lane's mod rows, while the Sequencer's Steps show.
        let rows_open = self
            .lane_rows
            .as_ref()
            .filter(|_| self.sequencer && self.view == PlayView::Beats)
            .map(|o| crate::play_widgets::LaneRows {
                title: o.title.clone(),
                rows: o.rows.iter().map(|(_, s, d)| (s.clone(), *d)).collect(),
                can_add: o.can_add,
            });
        if g.rows_open != rows_open {
            g.rows_open = rows_open;
        }
    }

    /// STEP SEQ turned on or off, or its sound or page changed: Beats
    /// shows the page the pads are, as far as the clip goes. True when
    /// the page shown moved.
    pub fn set_on_pads(&mut self, s: Option<crate::app::StepPads>) -> bool {
        self.on_pads = s;
        let Some(s) = s else { return false };
        let n = self.steps.clip.as_ref().map_or(PAGE, |c| c.steps);
        let to = s.page.min(n.div_ceil(PAGE).max(1) - 1);
        let moved = to != self.page;
        if moved {
            self.page = to;
            self.selected = None;
            self.picks = None;
        }
        moved
    }

    /// The pattern head's ‹ or › (`delta` -1 or 1): the page before or
    /// after, stopping at the ends. False when it did not move.
    pub fn turn_page(&mut self, delta: i32) -> bool {
        let n = self.steps.clip.as_ref().map_or(PAGE, |c| c.steps);
        let last = n.div_ceil(PAGE).max(1) - 1;
        let to = (self.page as i64 + delta as i64).clamp(0, last as i64) as usize;
        let moved = to != self.page;
        self.page = to;
        if moved {
            // The step picked was on the page left.
            self.selected = None;
            self.picks = None;
        }
        moved
    }

    /// The pattern head's - or + (`longer`): half or twice the steps, from
    /// 16 to 128 (Jay after live test 3). Twice repeats the steps there are
    /// over the new ones, so the beat plays on as it was; half takes the
    /// notes on the steps that go (UNDO brings them back). The error says
    /// why nothing changes.
    pub fn length_action(&self, longer: bool) -> Result<StepAction, String> {
        use crate::play_widgets::{MAX_STEPS, MIN_STEPS};
        let Some(c) = self.steps.clip.as_ref() else {
            return Err("steps: tap a step to start a pattern first".into());
        };
        let n = c.steps;
        if longer {
            if n >= MAX_STEPS {
                return Err(format!("steps: {MAX_STEPS} steps is the most"));
            }
            Ok(StepAction::Length {
                steps: (n * 2).min(MAX_STEPS),
                copy: true,
            })
        } else {
            if n <= MIN_STEPS {
                return Err(format!(
                    "steps: – halves down to {MIN_STEPS} steps; this pattern has {n}"
                ));
            }
            Ok(StepAction::Length {
                steps: (n / 2).max(MIN_STEPS),
                copy: false,
            })
        }
    }

    /// A tap on step `col` of the page shown, on `pad`'s lane: it puts a
    /// step in or takes it out, as a hit on a step pad does (Jay's device
    /// run, 20 Nov 2026: a tap that switched a step "off" instead of
    /// taking it out, and a first tap that only picked it, were unclear).
    /// An empty step gets a note; a lit step comes out with its locks, one
    /// take (UNDO brings it back); a step switched off (by the inspector's
    /// Off) comes back on as it was. Holding a step picks it for the
    /// inspector and the Q-Links instead ([`Self::pick_step`]). ERASE + a
    /// tap, or the inspector's Clear, also takes a step out
    /// ([`Self::erase_step`]).
    pub fn tap_step(&mut self, pad: usize, col: usize) -> Option<StepAction> {
        let i = self.page * PAGE + col;
        if pad == usize::from(LINE) {
            return self.tap_line(i);
        }
        // The inspector's Copy: a step on the lane takes the copy; any
        // other tap lets it go.
        if let Some((from_pad, from)) = self.copy_from.take() {
            if from_pad == pad && from != i {
                return Some(StepAction::CopySteps {
                    pad: pad as u8,
                    from,
                    to: i,
                    count: 1,
                });
            }
            return None;
        }
        let step = self
            .steps
            .clip
            .as_ref()
            .and_then(|c| c.row(pad as u8).get(i).copied().flatten());
        match step {
            Some(s) if !s.on => self.switch_on(pad, i),
            Some(_) => {
                self.let_go_of(pad, i);
                Some(StepAction::Tap {
                    pad: pad as u8,
                    step: i,
                    velocity: TAP_VELOCITY,
                })
            }
            None => Some(StepAction::Tap {
                pad: pad as u8,
                step: i,
                velocity: TAP_VELOCITY,
            }),
        }
    }

    /// A finger held on step `col` of the page shown, on `pad`'s lane (the
    /// Sequencer's Steps): a step with notes is picked for the inspector
    /// and the Q-Links, as holding a step pad does. True when it was; an
    /// empty step, or a lock lane's, is not picked (the finger's tap then
    /// puts a note there as usual).
    pub fn pick_step(&mut self, pad: usize, col: usize) -> bool {
        if pad >= crate::play_widgets::LOCK_LANE {
            return false;
        }
        let i = self.page * PAGE + col;
        let lit = self
            .steps
            .clip
            .as_ref()
            .is_some_and(|c| c.row(pad as u8).get(i).copied().flatten().is_some());
        if !lit {
            return false;
        }
        self.copy_from = None;
        self.picks = None;
        self.selected = Some((pad, i));
        if self.held.is_none() {
            self.bank = HeldBank::Step;
        }
        true
    }

    /// SHIFT + a tap on step `col` of the page shown, on `pad`'s lane (the
    /// Sequencer's Steps, refactor C4): a step with notes is picked at
    /// once, or joins the steps picked on its lane, or (picked already)
    /// leaves them. The inspector and the Q-Links then set every step
    /// picked, as one undo, as they set steps held on the pads. False on
    /// an empty step or a lock lane's: the tap then does what a tap does.
    /// A line saying what is picked, when something changed.
    pub fn shift_pick(&mut self, pad: usize, col: usize) -> Option<String> {
        if pad >= crate::play_widgets::LOCK_LANE || pad > usize::from(u8::MAX) {
            return None;
        }
        let i = self.page * PAGE + col;
        let lit = self
            .steps
            .clip
            .as_ref()
            .is_some_and(|c| c.row(pad as u8).get(i).copied().flatten().is_some());
        if !lit {
            return None;
        }
        self.copy_from = None;
        // The steps picked on this lane so far (none on another lane).
        let mut steps: Vec<usize> = match (&self.picks, self.selected) {
            (Some((p, v)), _) if usize::from(*p) == pad => v.clone(),
            (None, Some((p, j))) if p == pad => vec![j],
            _ => Vec::new(),
        };
        match steps.iter().position(|&s| s == i) {
            Some(k) => {
                steps.remove(k);
            }
            None => steps.push(i),
        }
        self.set_picks(pad, steps);
        if self.held.is_none() {
            self.bank = HeldBank::Step;
        }
        let name = self.pad_name(pad);
        Some(match self.picks.as_ref().map(|(_, v)| v.len()) {
            Some(n) => format!(
                "steps: {n} steps of {name} picked: the Q-Links and the inspector set them all"
            ),
            None if self.selected.is_some() => format!("steps: step {} of {name} picked", i + 1),
            None => "steps: nothing picked".to_string(),
        })
    }

    /// The steps picked on `pad`'s lane: none, one (the step picked) or
    /// several (picked together).
    fn set_picks(&mut self, pad: usize, steps: Vec<usize>) {
        match steps.len() {
            0 => {
                self.selected = None;
                self.picks = None;
            }
            1 => {
                self.selected = Some((pad, steps[0]));
                self.picks = None;
            }
            _ => {
                self.selected = None;
                self.picks = Some((pad as u8, steps));
            }
        }
    }

    /// Step `i` of `pad`'s lane comes out: the inspector lets it go.
    fn let_go_of(&mut self, pad: usize, i: usize) {
        if self.selected == Some((pad, i)) {
            self.selected = None;
            self.copy_from = None;
        }
        // A step taken out leaves the steps picked together.
        if let Some((p, v)) = self.picks.clone().filter(|(p, _)| usize::from(*p) == pad) {
            if v.contains(&i) {
                let rest = v.into_iter().filter(|&s| s != i).collect();
                self.set_picks(usize::from(p), rest);
            }
        }
    }

    /// A tap on step `i` of the line's lane (STEP SEQ on the synth): on
    /// an empty step the pen goes on; a step with notes comes out whole
    /// (one switched off comes back on), as on a sound's lane.
    fn tap_line(&mut self, i: usize) -> Option<StepAction> {
        let line = usize::from(LINE);
        if let Some((from_pad, from)) = self.copy_from.take() {
            return (from_pad == line && from != i).then_some(StepAction::CopySteps {
                pad: LINE,
                from,
                to: i,
                count: 1,
            });
        }
        let step = self
            .steps
            .clip
            .as_ref()
            .and_then(|c| c.row(LINE).get(i).copied().flatten());
        if let Some(s) = step {
            if !s.on {
                return self.switch_on(line, i);
            }
            self.let_go_of(line, i);
            return Some(StepAction::ClearSteps {
                pad: LINE,
                from: i,
                to: i + 1,
            });
        }
        let pen = self.on_pads.filter(|s| s.line())?.pen;
        let (keys, n) = pen.keys(TAP_VELOCITY);
        (n > 0).then_some(StepAction::Enter { step: i, keys, n })
    }

    /// A tap on step `i` of `pad`'s lane, switched off by the inspector's
    /// Off: it comes back on with all it holds (`Change::On`), and shows
    /// so at once.
    fn switch_on(&mut self, pad: usize, i: usize) -> Option<StepAction> {
        let a = StepAction::Change {
            pad: pad as u8,
            step: i,
            change: Change::On(true),
        };
        self.apply_locally(a);
        Some(a)
    }

    /// ERASE held + a tap on step `col` of the page shown, on `pad`'s lane:
    /// the step comes out, its locks too, as one take (UNDO brings it
    /// back). Nothing on an empty step without locks.
    pub fn erase_step(&mut self, pad: usize, col: usize) -> Option<StepAction> {
        let i = self.page * PAGE + col;
        let clip = self.steps.clip.as_ref()?;
        let note = clip.row(pad as u8).get(i).copied().flatten().is_some();
        let locked = clip.locks(pad as u8).get(i).copied().unwrap_or(0) > 0;
        if !note && !locked {
            return None;
        }
        if note {
            self.let_go_of(pad, i);
        }
        Some(StepAction::ClearSteps {
            pad: pad as u8,
            from: i,
            to: i + 1,
        })
    }

    /// The throws' panel: the list, lit while held.
    pub fn fill_throws(&self, t: &mut Throws) {
        let items: Vec<Throw> = THROW_LIST
            .iter()
            .zip(self.throws)
            .map(|(d, on)| Throw {
                name: d.name.into(),
                sub: d.sub.into(),
                color: d.color,
                on,
            })
            .collect();
        if t.items != items {
            t.items = items;
        }
        if t.right != "hold to play" {
            t.right = "hold to play".into();
        }
    }

    /// The drum pads Drop drums mutes: the kicks, snares and hats.
    pub fn drum_pads(&self) -> u16 {
        let mut mask = 0u16;
        for (p, info) in self.pads.iter().enumerate().take(16) {
            let c = info.label.as_deref().and_then(draw::sound_color);
            if matches!(c, Some(c) if c == draw::KICK || c == draw::SNARE || c == draw::HAT) {
                mask |= 1 << p;
            }
        }
        mask
    }

    /// Throw `i` held or let go.
    pub fn throw(&mut self, i: usize, down: bool) -> Option<PlayFx> {
        let def = THROW_LIST.get(i)?;
        if self.throws[i] == down {
            return None;
        }
        self.throws[i] = down;
        Some(match def.fx {
            Some(fx) => PlayFx::Throw {
                fx,
                down,
                how: None,
            },
            None => PlayFx::Drop(if down { self.drum_pads() } else { 0 }),
        })
    }

    /// Whether a touch moves the XY pad from where it is (a layout of
    /// yours set to "Moves from here"), so the page, not the finger, puts
    /// the dot.
    pub fn xy_from_here(&self) -> bool {
        self.yours.as_ref().is_some_and(|m| m.from_here)
    }

    /// The XY pad moved, or let go (it then glides home: [`PlayPage::tick_xy`]).
    /// On a layout of yours whose touch moves the pad from where it is,
    /// the dot moves from where it was by as much as the finger does, and
    /// the sound loop, which works the same place out for itself
    /// (`xy_play.rs`), gets the finger.
    pub fn xy(&mut self, x: f32, y: f32, down: bool) -> PlayFx {
        let from_here = self.xy_from_here();
        self.xy_down = down;
        if !down {
            self.xy_from = None;
            if !self.xy_hold {
                self.xy.release();
            }
            let (x, y) = self.xy.position();
            return PlayFx::Xy { x, y, down };
        }
        let finger = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        if !from_here {
            self.xy.touch(x, y);
            let (x, y) = self.xy.position();
            return PlayFx::Xy { x, y, down };
        }
        // Where the sound loop has the pad: where the last finger left it
        // with Stay or while Hold holds it, else where it rests (it goes
        // back at the lift, though the dot glides).
        let was = if self.xy.stays() || self.xy.touched() {
            self.xy.position()
        } else {
            self.xy.rest()
        };
        let (here, landed) = *self.xy_from.get_or_insert((was, finger));
        let (px, py) = mpfree_xy::Start::FromHere.place(here, landed, finger);
        self.xy.touch(px, py);
        PlayFx::Xy {
            x: finger.0,
            y: finger.1,
            down,
        }
    }

    /// The pad's Hold, on or off (a layout of yours; `gui.rs` from the
    /// sound loop's view). While it is on the dot stays where the finger
    /// lifts; turned off with no finger down, it lets go as the layout
    /// says (it glides home with Go back).
    pub fn set_xy_hold(&mut self, on: bool) {
        if self.xy_hold == on {
            return;
        }
        self.xy_hold = on;
        if !on && !self.xy_down {
            self.xy.release();
        }
    }

    /// The XY pad's glide home, `ms` on: where it is now, while it moves.
    pub fn tick_xy(&mut self, ms: f32) -> Option<PlayFx> {
        self.xy.tick(ms).then(|| {
            let (x, y) = self.xy.position();
            PlayFx::Xy { x, y, down: false }
        })
    }

    /// Picks what the XY pad plays (its chip's list): the pad's logic
    /// follows, and it starts from where it rests.
    pub fn set_xy_effect(&mut self, pick: Option<usize>) {
        let pick = pick.filter(|&k| k < mpfree_fx::xyfx::EFFECTS.len());
        self.xy_effect = pick;
        self.yours = None;
        self.xy = crate::xy_layouts::pad(pick);
    }

    /// A layout of yours plays on the XY pad (None: the ready-made one
    /// picked again). The pad's dot rests where the layout rests and
    /// glides back over its glide (Go back) or stays.
    pub fn set_yours(&mut self, m: Option<&crate::xy_song::MineView>) {
        match m {
            Some(m) => {
                // The dot lands within a hundredth in about five of the
                // pad's time constants: over the layout's glide.
                let lift = if m.stay {
                    mpfree_xy::Lift::Stay
                } else {
                    mpfree_xy::Lift::GoBack {
                        snap_ms: m.glide_ms / 5.0,
                    }
                };
                if self.yours.is_none() || self.xy.rest() != m.rest {
                    self.xy = mpfree_xy::Pad::new(m.rest, lift);
                } else {
                    self.xy.set_lift(lift);
                }
                self.yours = Some(YoursPad {
                    name: m.name.clone(),
                    across: m.across.clone(),
                    up: m.up.clone(),
                    line: m.line.clone(),
                    from_here: m.from_here,
                });
            }
            None => {
                if self.yours.take().is_some() {
                    self.xy = crate::xy_layouts::pad(self.xy_effect);
                }
            }
        }
    }

    /// The XY pad's label ("LP 1.2 kHz · echo 40 %", "Decay 2.4 s ·
    /// Amount 40 %"), its chip, its axes and, with no finger on it, where
    /// its dot is.
    pub fn fill_xy(&self, p: &mut XyPad) {
        let (chip, x_axis, y_axis, label) = match (&self.yours, self.xy_effect) {
            (Some(y), _) => (
                y.name.clone(),
                format!("{}  →", y.across),
                format!("↑ {}", y.up),
                y.line.clone(),
            ),
            (None, None) => {
                let (x, y) = self.xy.position();
                let (dj, echo) = crate::xy_layouts::filter_echo(x, y);
                (
                    "Filter + echo".to_string(),
                    "LP  ←  off  →  HP".to_string(),
                    "↑ echo".to_string(),
                    format!("{} · echo {echo:.0} %", filter_text(dj)),
                )
            }
            (None, Some(k)) => {
                let (ax, ay) = mpfree_fx::xyfx::axes(k);
                let (x, y) = self.xy.position();
                let text = |a, pos| {
                    let (v, unit) = mpfree_fx_ui::xyfx::axis_text(a, pos);
                    if unit.is_empty() {
                        v
                    } else {
                        format!("{v} {unit}")
                    }
                };
                (
                    XY_CHOICES[k + 1].to_string(),
                    format!("{}  →", ax.name),
                    format!("↑ {}", ay.name),
                    format!("{} {} · {} {}", ax.name, text(ax, x), ay.name, text(ay, y)),
                )
            }
        };
        if p.chip != chip {
            p.chip = chip;
        }
        if p.x_axis != x_axis {
            p.x_axis = x_axis;
        }
        if p.y_axis != y_axis {
            p.y_axis = y_axis;
        }
        if p.label != label {
            p.label = label;
        }
        // No finger on it (Hold may still keep it where the finger
        // lifted), or one that moves it from where it is.
        let held = self.xy_hold && !self.xy_down;
        if !self.xy.touched() || held || self.xy_from_here() {
            (p.x, p.y) = self.xy.position();
        }
    }

    /// Your timing: the last two bars of hits against the 1/16 grid.
    pub fn fill_timing(&self, t: &mut YourTiming) {
        let tr = &self.transport;
        let bar = tr.meter.bar_ticks().max(1);
        let window = (TIMING_BARS * bar) as f64;
        let step = STEP_TICKS as f64;
        let now = tr.position as f64;
        let mut by_pad: Vec<(usize, Vec<TimedHit>)> = Vec::new();
        let (mut offs, mut vels) = (Vec::new(), Vec::new());
        let mut histogram = [0u32; 15];
        let round_start = (now / window).floor() * window;
        for h in &self.hits {
            if h.tick < now - window || h.tick > now + step {
                continue;
            }
            let grid = (h.tick / step).round() * step;
            let off_ticks = h.tick - grid;
            let off_ms = (off_ticks * 60_000.0 / (h.bpm.max(1.0) * f64::from(PPQ))) as f32;
            // From the nearest sixteenth's place, so an early hit on the
            // window's first step sits just left of it (not at the end).
            let at = ((grid.rem_euclid(window) + off_ticks) / step) as f32;
            let hit = TimedHit {
                pad: usize::from(h.pad),
                at,
                off: (off_ticks / step) as f32,
                off_ms,
                velocity: h.velocity,
                old: h.tick < round_start - step / 2.0,
            };
            match by_pad.iter_mut().find(|(p, _)| *p == hit.pad) {
                Some((_, v)) => v.push(hit),
                None => by_pad.push((hit.pad, vec![hit])),
            }
            offs.push(off_ms);
            vels.push(f32::from(h.velocity));
            let b = ((off_ms + 30.0) / 4.0).floor().clamp(0.0, 14.0) as usize;
            histogram[b] += 1;
        }
        // The four sounds hit most, in pad order.
        by_pad.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
        by_pad.truncate(4);
        by_pad.sort_by_key(|(p, _)| *p);
        let lanes: Vec<(usize, String, Color, Vec<TimedHit>)> = by_pad
            .into_iter()
            .map(|(p, v)| {
                let c = self
                    .pads
                    .get(p)
                    .and_then(PadInfo::color)
                    .unwrap_or(draw::FX);
                (p, self.pad_name(p), c, v)
            })
            .collect();
        let n = offs.len() as f32;
        let mean = (n > 0.0).then(|| offs.iter().sum::<f32>() / n);
        let spread = mean.map(|m| (offs.iter().map(|o| (o - m) * (o - m)).sum::<f32>() / n).sqrt());
        let velocity = (n > 0.0).then(|| vels.iter().sum::<f32>() / n);
        let now_at = tr
            .state
            .rolling()
            .then(|| (now.rem_euclid(window) / step) as f32);
        t.lanes = lanes;
        t.now = now_at;
        t.steps = (TIMING_BARS * bar / STEP_TICKS) as usize;
        t.average_ms = mean;
        t.spread_ms = spread;
        t.velocity = velocity;
        t.histogram = histogram;
        t.right = format!(
            "last {TIMING_BARS} bars · grid 1/16 · offsets ×{:.0}",
            t.magnify
        );
        t.note = if tr.state.rolling() {
            "Play the pads: your hits show here against the grid".into()
        } else {
            "Press PLAY and play the pads: your hits show here against the grid".into()
        };
    }

    /// The transport card.
    /// The REC chip with the notes armed: the clip they record into (the
    /// one the pattern shows, or a new one when the track has none), and
    /// whether the take is ready or records.
    pub fn notes_rec_chip(&self, ready: Option<crate::rec_arm::Take>) -> RecChip {
        let t = &self.transport;
        let recording = matches!(t.state, State::Recording | State::CountIn);
        let track = if self.steps.track_name.is_empty() {
            "Track 1"
        } else {
            self.steps.track_name.as_str()
        };
        let clip = self
            .steps
            .clip
            .as_ref()
            .map_or("new clip", |c| c.name.as_str());
        RecChip {
            alert: crate::play_widgets::RecAlert::None,
            state: if recording {
                RecState::Recording
            } else if ready.is_some() {
                RecState::Ready
            } else {
                RecState::Armed
            },
            what: format!("{track} · {clip}"),
            add: if recording {
                t.overdub
            } else {
                ready == Some(crate::rec_arm::Take::Add)
            },
            pinned: false,
        }
    }

    pub fn transport_look(&self) -> TransportLook {
        let t = &self.transport;
        let (state, tone) = match t.state {
            State::Stopped => ("STOPPED", Tone::Dim),
            State::CountIn => ("COUNT-IN", Tone::Warn),
            State::Recording if t.overdub => ("OVERDUB", Tone::Warn),
            State::Recording => ("RECORDING", Tone::Bad),
            State::Playing => ("PLAYING", Tone::Good),
        };
        let bar_ticks = t.meter.bar_ticks().max(1);
        let (start, bars) = match t.playing_loop() {
            Some((a, b)) if b > a => (a, ((b - a) / bar_ticks).clamp(1, 8) as usize),
            _ => (0, 4),
        };
        let pos = t.position.max(0);
        let rolling = t.state.rolling();
        TransportLook {
            state: state.into(),
            tone,
            pos: position_text(t),
            bpm: format!("{:.1}", t.bpm),
            step: rolling.then(|| ((pos % bar_ticks) / STEP_TICKS).clamp(0, 15) as usize),
            bar: (((pos - start).max(0) / bar_ticks) as usize) % bars,
            bars,
            // Play has one view since the Loop view went: no switch, the
            // bar dots in its place.
            views: if self.sequencer { &SEQ_SWITCH } else { &[] },
            view: 0,
            rec: None,
            pads: None,
            keys: None,
        }
    }
}

/// The decay's longest time on the card: past it the sound plays out (the
/// Q-Link's top, [`mpfree_sampler_ui::command::DECAY_OPEN_MS`]).
pub const DECAY_MAX_MS: f32 = mpfree_sampler_ui::command::DECAY_OPEN_MS;

#[cfg(test)]
mod tests {
    use super::*;
    use mpfree_ui::layout;

    /// A layout of yours whose touch moves the pad from where it is: the
    /// dot moves from where the sound loop has the pad by as much as the
    /// finger does (it doesn't jump to the finger), and the sound loop gets
    /// the finger, working the same place out for itself.
    #[test]
    fn a_touch_that_moves_from_here_moves_the_dot_by_the_finger() {
        let mut p = PlayPage::default();
        let mut m = crate::xy_song::MineView {
            name: "Squelch".into(),
            stay: true,
            glide_ms: 100.0,
            from_here: true,
            rest: (0.5, 0.25),
            ..Default::default()
        };
        p.set_yours(Some(&m));
        let mut w = XyPad::default();
        let at = |p: &mut PlayPage, w: &mut XyPad| {
            p.fill_xy(w);
            ((w.x * 100.0).round() / 100.0, (w.y * 100.0).round() / 100.0)
        };
        assert_eq!(at(&mut p, &mut w), (0.5, 0.25));
        // Lands far away: the dot stays put; the sound loop gets the finger.
        assert_eq!(
            p.xy(0.9, 0.9, true),
            PlayFx::Xy {
                x: 0.9,
                y: 0.9,
                down: true
            }
        );
        assert_eq!(at(&mut p, &mut w), (0.5, 0.25));
        p.xy(0.8, 1.0, true);
        assert_eq!(at(&mut p, &mut w), (0.4, 0.35), "by as much as the finger");
        // Stay: the next touch moves it on from there.
        p.xy(0.8, 1.0, false);
        p.xy(0.1, 0.1, true);
        p.xy(0.2, 0.1, true);
        assert_eq!(at(&mut p, &mut w), (0.5, 0.35));
        p.xy(0.2, 0.1, false);
        // Go back: from where it rests, as the sound loop has it, though
        // the dot is still gliding.
        m.stay = false;
        p.set_yours(Some(&m));
        p.xy(0.5, 0.5, true);
        p.xy(0.5, 0.5, false);
        p.xy(0.3, 0.3, true);
        p.xy(0.4, 0.3, true);
        assert_eq!(at(&mut p, &mut w), (0.6, 0.25));
        p.xy(0.4, 0.3, false);
        // A layout whose touch jumps: the pad goes to the finger (the
        // widget puts the dot there itself).
        m.from_here = false;
        p.set_yours(Some(&m));
        assert!(!p.xy_from_here());
        p.xy(0.9, 0.8, true);
        assert_eq!(p.xy.position(), (0.9, 0.8));
    }

    /// Hold on a layout of yours: the dot stays where the finger lifts,
    /// as the sound does, and lets go as the layout says once Hold goes
    /// off (it glides home with Go back).
    #[test]
    fn hold_keeps_the_dot_where_the_finger_lifts() {
        let mut p = PlayPage::default();
        let mut m = crate::xy_song::MineView {
            name: "Squelch".into(),
            glide_ms: 100.0,
            rest: (0.5, 0.25),
            ..Default::default()
        };
        p.set_yours(Some(&m));
        p.set_xy_hold(true);
        let mut w = XyPad::default();
        let at = |p: &PlayPage, w: &mut XyPad| {
            p.fill_xy(w);
            ((w.x * 100.0).round() / 100.0, (w.y * 100.0).round() / 100.0)
        };
        p.xy(0.9, 0.8, true);
        p.xy(0.9, 0.8, false);
        assert_eq!(p.tick_xy(16.0), None, "Hold keeps it");
        assert_eq!(at(&p, &mut w), (0.9, 0.8));
        // Hold off with a finger down: it lets go at the lift.
        p.xy(0.7, 0.6, true);
        p.set_xy_hold(false);
        assert_eq!(p.tick_xy(16.0), None, "the finger keeps it");
        p.xy(0.7, 0.6, false);
        assert!(p.tick_xy(16.0).is_some(), "it glides home");
        for _ in 0..100 {
            p.tick_xy(16.0);
        }
        assert_eq!(at(&p, &mut w), (0.5, 0.25));
        // Moves from here under Hold: the next touch moves it on from
        // where Hold keeps it.
        m.from_here = true;
        p.set_yours(Some(&m));
        p.set_xy_hold(true);
        p.xy(0.2, 0.2, true);
        p.xy(0.3, 0.3, true);
        p.xy(0.3, 0.3, false);
        assert_eq!(at(&p, &mut w), (0.6, 0.35));
        p.xy(0.9, 0.9, true);
        p.xy(0.8, 0.9, true);
        assert_eq!(at(&p, &mut w), (0.5, 0.35));
        p.xy(0.8, 0.9, false);
        // Hold off with no finger down: it lets go at once.
        p.set_xy_hold(false);
        assert!(p.tick_xy(16.0).is_some());
    }

    #[test]
    fn the_xy_pad_plays_the_dj_filter_and_echo_and_glides_home() {
        let mut p = PlayPage::default();
        let mut w = XyPad::default();
        p.fill_xy(&mut w);
        assert_eq!((w.label.as_str(), w.x, w.y), ("Off · echo 0 %", 0.5, 0.0));
        assert_eq!(
            p.xy(0.0, 1.0, true),
            PlayFx::Xy {
                x: 0.0,
                y: 1.0,
                down: true
            }
        );
        p.fill_xy(&mut w);
        assert_eq!(w.label, "LP 80 Hz · echo 100 %");
        assert_eq!(p.tick_xy(16.0), None, "a finger holds it");
        p.xy(0.0, 1.0, false);
        let mut moves = 0;
        while let Some(fx) = p.tick_xy(16.0) {
            assert!(matches!(fx, PlayFx::Xy { down: false, .. }), "{fx:?}");
            moves += 1;
            assert!(moves < 100, "it lands");
        }
        assert!(moves > 3, "it glides");
        assert_eq!(p.xy.position(), (0.5, 0.0));
        p.fill_xy(&mut w);
        assert_eq!((w.label.as_str(), w.x, w.y), ("Off · echo 0 %", 0.5, 0.0));
    }

    /// The synth's pads in A minor, In key from A3 (the roots on pads 1,
    /// 8 and 15), and a clip with notes on `notes` (pad, step).
    fn synth_page(notes: &[(u8, usize)]) -> PlayPage {
        let mut p = PlayPage::default();
        let scale = [0u8, 2, 3, 5, 7, 8, 10];
        p.pads = (0..16)
            .map(|k| {
                let note = 57 + 12 * (k / 7) as u8 + scale[k % 7];
                PadInfo {
                    label: Some(crate::synth::note_name(note)),
                    color: None,
                    pitch: Some(PadPitch {
                        note,
                        root: k % 7 == 0,
                    }),
                    tag: None,
                    away: false,
                }
            })
            .collect();
        let mut rows: Vec<(u8, Vec<Option<Step>>)> = (0..16).map(|p| (p, vec![None; 16])).collect();
        for &(pad, i) in notes {
            rows[usize::from(pad)].1[i] = Some(Step {
                velocity: 100,
                len: STEP_TICKS,
                nudge: 0,
                chance: 100,
                cond: Default::default(),
                ratchet: 1,
                on: true,
                ramp: 0,
                join: mpfree_seq::Join::Attack,
                notes: 1,
                low: pad,
                high: pad,
            });
        }
        p.steps.clip = Some(crate::time::StepClip {
            slot: 0,
            name: "Pattern 1".into(),
            steps: 16,
            step: STEP_TICKS,
            song_length: 3840.0,
            song_step: 240.0,
            origin: None,
            order: None,
            rows,
            locks: Vec::new(),
            lock_values: Vec::new(),
            silent: None,
            new_from: None,
            sound_lanes: Vec::new(),
        });
        p
    }

    /// Continue's lanes on Steps (composing tools S3, board B): after the
    /// lock lanes and numbered on from them, green and read only, a bar
    /// on each step where it holds the knob, valued as the knob's lock
    /// lane would be; off, faint with why; a tap says where it changes.
    #[test]
    fn continues_lanes_show_after_the_lock_lanes_read_only() {
        use crate::play_widgets::LOCK_LANE;
        use crate::time::SoundSteps;
        use mpfree_play::mpfree_param::OnTrack;
        let mut p = synth_page(&[(0, 0), (0, 4)]);
        p.sequencer = true;
        let send = RelAddr::new(OnTrack::Strip, mpfree_fx::ids::mixer::send(0));
        let cutoff = RelAddr::new(OnTrack::Inst, 7);
        p.lock_knobs = vec![SoundKnob {
            name: "Delay send".into(),
            addr: send,
            kind: SoundKind::Send,
            own: -12.0,
        }];
        let c = p.steps.clip.as_mut().unwrap();
        // A lock lane of yours on the synth's control 7.
        c.lock_values.push((LINE, 2, cutoff, 0.5));
        let mut held = vec![None; 16];
        held[..4].fill(Some(-6.0));
        c.sound_lanes = vec![
            SoundSteps {
                addr: send,
                on: true,
                values: held,
            },
            SoundSteps {
                addr: cutoff,
                on: false,
                values: vec![Some(0.7); 16],
            },
        ];
        assert_eq!(p.lock_lanes().len(), 1);
        assert_eq!(p.sound_lane_at(0), None, "yours");
        assert_eq!(p.sound_lane_at(1).map(|s| s.addr), Some(send));
        let lanes = p.lanes();
        let ids: Vec<usize> = lanes
            .iter()
            .filter(|l| l.pad >= LOCK_LANE)
            .map(|l| l.pad - LOCK_LANE)
            .collect();
        assert_eq!(ids, [0, 1, 2], "after your lock lane");
        let lane = |id: usize| {
            let l = lanes.iter().find(|l| l.pad == LOCK_LANE + id).unwrap();
            (l.name.as_str(), l.lock.clone().unwrap())
        };
        let (name, yours) = lane(0);
        assert_eq!(name, "Synth 7");
        assert!(!yours.continues);
        let (name, space) = lane(1);
        assert!(space.continues && space.silent.is_none() && space.owner.is_none());
        assert_eq!(
            (name, space.sub.as_str()),
            ("Delay send", "Continue · under your locks")
        );
        let text = SoundKind::Send.read(-6.0).0;
        assert!(space.cells[..4]
            .iter()
            .all(|c| c.as_ref().is_some_and(|c| c.1 == text)));
        assert!(space.cells[4..].iter().all(Option::is_none));
        let (name, off) = lane(2);
        assert_eq!((name, off.sub.as_str()), ("Synth 7", "Continue · off"));
        assert!(off.continues && off.silent.is_some());
        // A tap says what it does and where it changes; none on yours.
        let said = p.sound_lane_says(1).unwrap();
        assert!(
            said.contains("Delay send") && said.contains("Notes"),
            "{said}"
        );
        assert!(p.sound_lane_says(2).unwrap().contains("is off"));
        assert_eq!(p.sound_lane_says(0), None);
        // Off the Sequencer's Steps (Play's rows), none.
        p.sequencer = false;
        assert!(p.sound_lanes().is_empty());
    }

    /// The Sequencer's lock lanes (the redesign's step 5, board 3): + Lane
    /// offers the pad hit last's settings then the track's; a lane added
    /// shows with no locks; a tap locks a step at the sound's own value
    /// (saying when its sound doesn't hit there) or unlocks it, the lane
    /// staying; a turn sets it; ERASE takes one lock; × the lane and its
    /// locks; a send's lane is the track's; a lock recorded elsewhere has
    /// its lane by itself.
    #[test]
    fn lock_lanes_lock_turn_and_come_off() {
        use mpfree_play::mpfree_param::OnTrack;
        use mpfree_sampler::engine::PadField;
        let mut p = synth_page(&[(0, 0), (0, 4)]);
        for (k, i) in p.pads.iter_mut().enumerate() {
            i.pitch = None;
            i.label = Some(if k == 0 { "Kick" } else { "Snare" }.to_string());
        }
        p.sequencer = true;
        let decay = RelAddr::new(OnTrack::Pad(0), PadField::Decay as u16);
        let send = RelAddr::new(OnTrack::Strip, mpfree_fx::ids::mixer::send(0));
        p.lock_knobs = vec![
            SoundKnob {
                name: "Decay".into(),
                addr: decay,
                kind: SoundKind::Decay,
                own: 400.0,
            },
            SoundKnob {
                name: "Delay send".into(),
                addr: send,
                kind: SoundKind::Send,
                own: 0.0,
            },
        ];
        assert!(p.lock_lanes().is_empty());
        let ch = p.lane_choices();
        let names: Vec<(&str, &str, bool)> = ch
            .iter()
            .map(|c| (c.1.as_str(), c.2.as_str(), c.3))
            .collect();
        assert_eq!(
            names,
            [
                ("Decay", "Kick · the pad hit last", false),
                ("Delay send", "Track 1 · track FX", false)
            ]
        );
        // Decay's lane: under Kick, no locks yet.
        assert_eq!(p.add_lock_lane(ch[0].0), Some(0));
        let lane = |p: &PlayPage, id: usize| {
            p.lanes()
                .into_iter()
                .find(|l| l.pad == crate::play_widgets::LOCK_LANE + id)
                .expect("the lane")
        };
        let l = lane(&p, 0);
        let lk = l.lock.as_ref().unwrap();
        assert_eq!((l.name.as_str(), lk.sub.as_str()), ("Decay", "lock · Kick"));
        assert_eq!(lk.owner, Some(0));
        assert!(lk.cells.iter().all(Option::is_none));
        // A tap on step 5 (Kick hits there): the sound's own value.
        let (a, said) = p.tap_lock(0, 4).unwrap();
        assert_eq!(
            a,
            StepAction::Lock {
                pad: 0,
                steps: 1 << 4,
                addr: decay,
                value: Some(400.0)
            }
        );
        assert!(
            said.starts_with("steps: Decay locked on step 5 at 400 ms (drag"),
            "{said}"
        );
        assert_eq!(
            lane(&p, 0).lock.unwrap().cells[4],
            Some((p.lock_cell(decay, 400.0).0, "400 ms".to_string()))
        );
        // Step 3 has no hit: the lock waits for one.
        let (_, said) = p.tap_lock(0, 2).unwrap();
        assert!(said.ends_with("(it plays once Kick hits there)"), "{said}");
        // A turn: two detents up from the lock.
        let (a, said) = p.turn_lock(4, 2, false).unwrap();
        let StepAction::Lock { value: Some(v), .. } = a else {
            panic!("{a:?}");
        };
        assert!((v - 476.0).abs() < 1.0, "{v}");
        assert_eq!(said, "steps: Decay 476 ms on step 5");
        // A tap again: unlocked, the lane stays.
        let (a, _) = p.tap_lock(0, 4).unwrap();
        assert!(matches!(a, StepAction::Lock { value: None, .. }));
        assert_eq!(p.lock_lanes().len(), 1);
        // ERASE: step 3's lock comes off; again, nothing to take.
        assert!(matches!(
            p.erase_lock(0, 2),
            Some(StepAction::Lock {
                steps: 4,
                value: None,
                ..
            })
        ));
        assert_eq!(p.erase_lock(0, 2), None);
        // The send's lane is the track's, after the sounds'.
        assert_eq!(p.add_lock_lane(ch[1].0), Some(1));
        assert_eq!(lane(&p, 1).lock.unwrap().sub, "lock · track FX");
        assert_eq!(lane(&p, 1).lock.unwrap().owner, None);
        let (a, _) = p.tap_lock(1, 0).unwrap();
        assert_eq!(
            a,
            StepAction::Lock {
                pad: LINE,
                steps: 1,
                addr: send,
                value: Some(0.0)
            }
        );
        assert!(p.lane_choices()[1].3, "it shows already");
        // ×: the lane and its lock; on a lane with none, only the lane.
        assert_eq!(
            p.clear_lock_lane(1),
            Some(StepAction::Lock {
                pad: LINE,
                steps: 1,
                addr: send,
                value: None
            })
        );
        assert_eq!(p.clear_lock_lane(0), None);
        assert!(p.lock_lanes().is_empty());
        // A lock recorded live (or in the inspector) has its lane.
        p.steps
            .clip
            .as_mut()
            .unwrap()
            .lock_values
            .push((0, 0, decay, 90.0));
        assert_eq!(
            p.lock_lanes(),
            [LockLane {
                row: 0,
                addr: decay
            }]
        );
        // Not on Play's rows.
        p.sequencer = false;
        assert!(p.lock_lanes().is_empty());
    }

    /// A sliced pad's Slice lane (the sampler's R4): slices count from 1
    /// on the screen, a detent a slice, within the pad's.
    #[test]
    fn a_slice_lock_reads_from_one_and_turns_a_slice_a_detent() {
        let k = SoundKind::Slice(8);
        assert_eq!(k.read(2.0), ("3".to_string(), 2.0 / 7.0, false));
        assert_eq!(k.turn(2.0, 1, false), 3.0);
        assert_eq!(k.turn(2.0, 1, true), 3.0);
        assert_eq!(k.turn(6.0, 5, false), 7.0);
        assert_eq!(k.turn(1.0, -4, false), 0.0);
    }

    /// Step 5b: a gear's controller reads 0 to 127 and turns 4 a detent
    /// (1 with SHIFT); the bend reads with its sign, lit both ways, and
    /// turns 256 (16); both stop at their ends.
    #[test]
    fn a_gear_lock_reads_its_midi_value_and_turns_a_detent() {
        use mpfree_play::mpfree_param::midi;
        let cc = SoundKind::Midi(74);
        assert_eq!(cc.read(64.0), ("64".to_string(), 64.0 / 127.0, false));
        assert_eq!(cc.turn(64.0, 2, false), 72.0);
        assert_eq!(cc.turn(64.0, 2, true), 66.0);
        assert_eq!(cc.turn(126.0, 3, false), 127.0);
        let bend = SoundKind::Midi(midi::BEND);
        assert_eq!(bend.read(-4096.0).0, "-4096");
        assert_eq!(bend.read(512.0).0, "+512");
        assert!(bend.read(0.0).2, "lit both ways from the middle");
        assert_eq!(bend.turn(0.0, -1, false), -256.0);
        assert_eq!(bend.turn(0.0, 1, true), 16.0);
        assert_eq!(bend.turn(8000.0, 4, false), 8191.0);
        let pressure = SoundKind::Midi(midi::PRESSURE);
        assert_eq!(pressure.turn(0.0, -1, false), 0.0);
    }

    /// Jay's device run (20 Nov 2026): a tap puts a step in or takes it
    /// out, on Play and on the Sequencer's Steps alike, never showing
    /// "off". Holding a step picks it for the inspector; the inspector's
    /// Off switches it off, kept, and a tap brings it back on; ERASE + a
    /// tap takes a step out.
    #[test]
    fn a_tap_puts_a_step_in_or_takes_it_out_and_a_hold_picks_it() {
        let mut p = synth_page(&[(0, 0), (0, 4)]);
        p.pads.iter_mut().for_each(|i| i.pitch = None);
        let on = |p: &PlayPage, i: usize| p.steps.clip.as_ref().unwrap().row(0)[i].map(|s| s.on);
        assert!(p.on_play_rows());
        // Play: a lit step comes out (the time engine's Tap), an empty one
        // gets a note.
        assert_eq!(
            p.tap_step(0, 0),
            Some(StepAction::Tap {
                pad: 0,
                step: 0,
                velocity: TAP_VELOCITY
            })
        );
        assert!(matches!(
            p.tap_step(0, 1),
            Some(StepAction::Tap {
                pad: 0,
                step: 1,
                ..
            })
        ));

        // The Sequencer's Steps: the first tap on a lit step takes it out
        // too, no pick first.
        p.view = PlayView::Beats;
        p.sequencer = true;
        assert_eq!(
            p.tap_step(0, 4),
            Some(StepAction::Tap {
                pad: 0,
                step: 4,
                velocity: TAP_VELOCITY
            })
        );
        assert_eq!(p.selected, None);
        // A hold picks a lit step; an empty one isn't picked.
        assert!(!p.pick_step(0, 9));
        assert_eq!(p.selected, None);
        assert!(p.pick_step(0, 4));
        assert_eq!(p.selected, Some((0, 4)));
        assert_eq!(p.inspect().unwrap().on, Some(true));
        // The inspector's Off: kept, the title says so.
        assert!(matches!(
            p.inspector_tap(InspectTap::On(false)),
            Some(StepAction::Change {
                change: Change::On(false),
                ..
            })
        ));
        assert_eq!(on(&p, 4), Some(false), "shown at once");
        let i = p.inspect().unwrap();
        assert!(i.title.ends_with("· off") && i.on == Some(false), "{i:?}");
        let m = &marks(p.steps.clip.as_ref().unwrap().row(0), &[], 0, STEP_TICKS)[4];
        assert!(m.off && !m.tie);
        assert!(matches!(
            p.inspector_tap(InspectTap::Join),
            Some(StepAction::Change {
                change: Change::Join(Join::Tie),
                ..
            })
        ));
        // A step switched off comes back on with one tap, still picked.
        assert!(matches!(
            p.tap_step(0, 4),
            Some(StepAction::Change {
                change: Change::On(true),
                ..
            })
        ));
        assert_eq!(on(&p, 4), Some(true));
        assert_eq!(p.selected, Some((0, 4)));
        // A tap on the step picked takes it out and lets the pick go.
        assert!(matches!(
            p.tap_step(0, 4),
            Some(StepAction::Tap { step: 4, .. })
        ));
        assert_eq!(p.selected, None);

        // ERASE + a tap: the step out; nothing on an empty one.
        p.selected = Some((0, 4));
        assert_eq!(
            p.erase_step(0, 4),
            Some(StepAction::ClearSteps {
                pad: 0,
                from: 4,
                to: 5
            })
        );
        assert_eq!(p.selected, None);
        assert_eq!(p.erase_step(0, 9), None);
    }

    /// The ramp and Tie / Slide as the inspector writes them.
    #[test]
    fn ramp_and_join_read_as_words() {
        assert_eq!(ramp_text(0), "flat");
        assert_eq!(ramp_text(24), "+24");
        assert_eq!(ramp_text(-40), "\u{2212}40");
        assert_eq!(join_text(Join::Attack), "off");
        assert_eq!(join_text(Join::Slide), "slide");
    }

    /// Beats on a synth track (the sequencer design's mockup B): its
    /// rows are the pads' notes in pitch order from the root under the
    /// lowest note used; Fold keeps the notes used; the octave's ‹ and ›
    /// move the window an octave; a kit's lanes are as they were.
    #[test]
    fn a_synth_tracks_rows_follow_the_scale_fold_and_the_octave() {
        // C4, E4 and C5 used.
        let mut p = synth_page(&[(2, 0), (4, 4), (9, 8)]);
        assert!(p.pitched());
        assert_eq!(p.note_rows(), (0..16).collect::<Vec<_>>());
        // From A3, the root under C4.
        assert_eq!(p.low_row(&p.note_rows()), 0);
        let mut g = StepGrid::default();
        p.fill_steps(&mut g);
        assert_eq!(
            g.pitched,
            Some(crate::play_widgets::Pitched {
                fold: false,
                low: 0
            })
        );
        let first: Vec<(usize, Option<u8>, bool)> = g
            .lanes
            .iter()
            .take(3)
            .map(|l| (l.pad, l.note, l.root))
            .collect();
        assert_eq!(
            first,
            [
                (0, Some(57), true),
                (1, Some(59), false),
                (2, Some(60), false)
            ]
        );
        // The synth's pads have no mutes: the kit's are the drums'.
        p.pad_mutes = 0b11;
        p.fill_steps(&mut g);
        assert!(g.lanes.iter().all(|l| !l.muted));
        // An octave up: A4 (pad 8) at the bottom; then as high as it
        // goes with eight rows; then no further.
        assert!(p.turn_octave(true, 8));
        assert_eq!(p.low, Some(7));
        assert!(p.turn_octave(true, 8));
        assert_eq!(p.low, Some(8));
        assert!(!p.turn_octave(true, 8));
        // Down: an octave under B4 is B3, then the bottom.
        assert!(p.turn_octave(false, 8));
        assert_eq!(p.low, Some(1));
        assert!(p.turn_octave(false, 8));
        assert!(!p.turn_octave(false, 8));
        assert_eq!(p.low, Some(0));
        // Fold: only C4, E4 and C5, from the lowest.
        p.toggle_fold();
        assert_eq!((p.fold, p.low), (true, None));
        assert_eq!(p.note_rows(), vec![2, 4, 9]);
        assert_eq!(p.low_row(&p.note_rows()), 0);
        p.fill_steps(&mut g);
        assert_eq!(g.lanes.iter().map(|l| l.pad).collect::<Vec<_>>(), [2, 4, 9]);
        // Fold with no notes shows them all.
        let mut empty = synth_page(&[]);
        empty.toggle_fold();
        assert_eq!(empty.note_rows().len(), 16);
        // With no notes, from the lowest root; a note far above it, from
        // the note itself.
        assert_eq!(empty.low_row(&empty.note_rows()), 0);
        let high = synth_page(&[(10, 0)]);
        assert_eq!(high.low_row(&high.note_rows()), 7, "A4, the root under D5");
        let higher = synth_page(&[(13, 0)]);
        assert_eq!(higher.low_row(&higher.note_rows()), 7, "A4 under G5");
        // A kit: no scale rows.
        let mut kit = synth_page(&[(2, 0)]);
        for pad in &mut kit.pads {
            pad.pitch = None;
        }
        kit.fill_steps(&mut g);
        assert_eq!(g.pitched, None);
    }

    #[test]
    fn the_swing_card_says_off_when_straight_as_the_transport_bar_does() {
        let mut p = PlayPage::default();
        p.transport.swing.amount = 50;
        assert_eq!(p.card(Knob::Swing, None).value, "off");
        p.turn_knob(Knob::Swing, 8, false);
        assert_eq!(p.card(Knob::Swing, None).value, "58 %");
    }

    /// The page's slots as the `Ui` places them: its own margin and gap
    /// (the frame's 8 px), else the theme's 12.
    fn slots(spec: &str) -> Vec<(String, Rect)> {
        let node = layout::parse(spec).unwrap();
        let g = layout::page_gap(&node, 12);
        layout::solve(&node, Rect::new(0, 0, 1280, 800).inset(g), g)
    }

    fn rect(spec: &str, name: &str) -> Rect {
        slots(spec)
            .into_iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("{name} in {spec}"))
            .1
    }

    #[test]
    fn every_view_keeps_the_frame() {
        for v in PlayView::ALL {
            let timing = [v.layout_for(true), v.quick_layout_for(true, true)];
            for spec in [v.layout(), v.quick_layout()].into_iter().chain(timing) {
                assert_eq!(
                    rect(&spec, TRANSPORT),
                    Rect::new(8, 76, 1068, TRANSPORT_H),
                    "{spec}"
                );
                assert_eq!(
                    rect(&spec, MASTER),
                    Rect::new(1084, 76, MASTER_WIDTH, 682),
                    "{spec}"
                );
                assert_eq!(
                    rect(&spec, QLINKS),
                    Rect::new(1144, 76, COLUMN_WIDTH, 682),
                    "{spec}"
                );
                assert_eq!(rect(&spec, "hint").y, 766, "{spec}");
            }
        }
    }

    /// The panels sit where mockups F to I put them.
    #[test]
    fn the_views_are_laid_out_as_the_mockups() {
        let all = PlayView::All.layout();
        // The loop row, in the room the looper strip had (step 5).
        let row = crate::loop_row::LOOP_ROW;
        assert_eq!(rect(&all, row), Rect::new(8, 168, 1068, 150));
        // The pattern fills the room the mini pads had (Jay, 12 Nov 15:45Z),
        // and since the touch design set's tab 3 the room the 8 px gaps
        // and the throws' title gave: six rows of 44 px steps.
        assert_eq!(rect(&all, STEPS), Rect::new(8, 326, 1068, 346));
        assert_eq!(rect(&all, THROWS), Rect::new(8, 680, 720, BOTTOM_H));
        assert_eq!(rect(&all, XY), Rect::new(736, 680, XY_W, BOTTOM_H));
        let beats = PlayView::Beats.layout();
        assert_eq!(rect(&beats, STEPS), Rect::new(8, 168, 1068, 386));
        assert_eq!(rect(&beats, THROWS), Rect::new(8, 562, 1068, 196));
        // Beats with the timing strip (Jay 13 Nov: the Drum view's
        // timing folded into Beats): the pattern keeps six lanes, as All's.
        let timed = PlayView::Beats.layout_for(true);
        assert_eq!(rect(&timed, STEPS), Rect::new(8, 168, 1068, 306));
        assert_eq!(
            rect(&timed, TIMING),
            Rect::new(8, 482, 1068, TIMING_STRIP_H)
        );
        assert_eq!(rect(&timed, THROWS), rect(&beats, THROWS));
        const { assert!(TIMING_STRIP_H < crate::play_widgets::YourTiming::FULL_H) };
        assert_eq!(PlayView::Beats.page_with(true, false), BEATS_TIMING_PAGE);
        assert_eq!(PlayView::All.page_with(true, true), PlayView::All.page());
        // No view has a pads panel.
        for v in PlayView::ALL {
            for spec in [v.layout(), v.quick_layout()] {
                assert!(!slots(&spec).iter().any(|(n, _)| n == PADS), "{spec}");
            }
        }
    }

    #[test]
    fn the_band_never_moves_the_panels_below_it() {
        for v in PlayView::ALL {
            for timing in [false, true] {
                let (plain, band) = (v.layout_for(timing), v.quick_layout_for(timing, true));
                assert_eq!(rect(&plain, THROWS), rect(&band, THROWS), "{v:?}");
                assert_eq!(rect(&band, arp_view::MINI).h, arp_view::MINI_H, "{v:?}");
            }
        }
    }

    #[test]
    fn the_arp_panel_takes_the_view() {
        let spec = framed(arp_view::ARP_LAYOUT);
        assert!(!slots(&spec).iter().any(|(n, _)| n == PADS), "{spec}");
        let list = rect(&spec, arp_view::LIST);
        assert_eq!((list.x, list.right()), (8, 1076), "{list:?}");
        assert_eq!(rect(&spec, QLINKS), Rect::new(1144, 76, COLUMN_WIDTH, 682));
        assert_eq!(framed(&spec), spec, "framing twice changes nothing");
        // Any other page body still gets the frame.
        let other = framed("col(header:60, log:*, hint:26)");
        assert!(rect(&other, "log").w > 900);
    }

    #[test]
    fn the_synth_tab_gets_the_pads_heading_over_its_presets() {
        use mpfree_synth_ui::view::{INST, LAYOUT, PRESETS};
        let spec = synth_with_pads(LAYOUT);
        let (head, presets) = (rect(&spec, SYNTH_PADS_HEAD), rect(&spec, PRESETS));
        assert_eq!(
            (head.x, head.w, head.h),
            (presets.x, 220, SYNTH_PADS_HEAD_H),
            "{spec}"
        );
        assert_eq!(
            head.y,
            rect(&spec, INST).bottom() + 12,
            "under the instrument"
        );
        assert_eq!(presets.y, head.bottom() + 12);
    }

    #[test]
    fn the_switch_halves_tap_chromatic_or_in_key() {
        let r = Rect::new(570, 140, 440, 30);
        let mut bar = PadsBar {
            title: "Synth · Bank A".into(),
            synth: None,
            play: None,
            playing: false,
        };
        let [chromatic, in_key] = PadsBar::halves(r);
        assert_eq!(
            bar.touch(1, Touch::Down, in_key.x + 5, in_key.y + 5, r),
            None,
            "no switch for a kit"
        );
        bar.synth = Some(SynthPads {
            layout: PadLayout::Chromatic,
            scale: true,
            bank: 0,
        });
        assert_eq!(
            bar.touch(1, Touch::Down, in_key.x + 5, in_key.y + 5, r),
            Some(EventKind::Tab(1))
        );
        assert_eq!(
            bar.touch(1, Touch::Down, chromatic.x + 5, chromatic.y + 5, r),
            Some(EventKind::Tab(0))
        );
        assert_eq!(
            bar.touch(1, Touch::Down, r.x + 5, r.y + 5, r),
            None,
            "the title is not the switch"
        );
        assert_eq!(in_key.right(), r.right());
    }
}
