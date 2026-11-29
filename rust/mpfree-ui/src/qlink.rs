//! The Q-Link column and the master bar: the right edge of the Play page
//! (layout spec, "A new Play page"), beside the MPC's four Q-Link knobs.
//!
//! [`QLinkColumn`] shows what each knob does on the page shown: four cards,
//! knob 1 at the top, each with its number and the target's name centred
//! over a ring of dots lit as far as the value goes, and the value in the
//! ring ([`card_head`]). A card whose knob is touched is outlined. Where the
//! target lives ("DRUMS", "PAD 1 · KICK") is not drawn, so the column stays
//! narrow and the page beside it wide (Jay, 17 Nov: the same on every page). The card shape is the one the mixer (`mpfree_mixer_ui::qlinks`)
//! and the mod thread's bindings (`mpfree_mod`) fill in, so every page draws
//! its knobs the same way.
//!
//! A finger dragged up or down a card turns that knob, a detent per
//! [`DRAG_DETENT`] pixels, as [`EventKind::Step`] with the card's index: the
//! app treats it exactly as a turn of the hardware knob.
//!
//! [`MasterBar`] is the thin master strip: a stereo meter (dB below full
//! scale), the level's handle, the level as text, and the limiter's gain
//! reduction when it works. A drag on it sets the level (0 to 1, as
//! [`EventKind::Value`]).

use crate::color::Color;
use crate::draw;
use crate::geom::Rect;
use crate::sizes::{TextRole, SIZE_FLOOR};
use crate::text::{Align, FontId};
use crate::theme::Theme;
use crate::touch::{Class, Fingers};
use crate::ui::{EventKind, PaintCx, Target, Touch, Widget};

/// The column's width on every page that has it, in pixels (168 until
/// Jay's 17 Nov ask to give the page beside it the room).
pub const COLUMN_WIDTH: i32 = 128;
/// The master bar's width on the Play page, in pixels: 66 until the touch
/// design set's tab 3 (25 Nov 2026) put its scale on the meter. Under 48
/// its level would fall below the Secondary class.
pub const MASTER_WIDTH: i32 = 52;
/// A bar narrower than this draws its scale over the meter, not beside it.
const SCALE_BESIDE_W: i32 = 64;
/// Pixels of drag per detent of a card's knob.
pub const DRAG_DETENT: i32 = 8;

/// One knob's card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QLinkCard {
    /// The target's name: "Swing", "Tune", "Wash". Empty when the knob has
    /// nothing to move on this page.
    pub name: String,
    /// Where the target lives: "DRUMS", "PAD 1 · KICK", "LOOPER",
    /// "MACRO 2". Not drawn on the card (the number and the name are, over
    /// the knob); kept for the pages' logs and tests.
    pub scope: String,
    /// The value as the target writes it: "56 %", "-2 st", "8.2 kHz".
    pub value: String,
    /// How far round the ring is lit, 0 to 1.
    pub pos: f32,
    /// Lit from the top of the ring both ways (pan, tune, a nudge).
    pub bipolar: bool,
    /// The target's own colour (a macro's); `None` takes the knob's.
    pub color: Option<Color>,
}

impl QLinkCard {
    pub fn new(name: &str, scope: &str, value: &str, pos: f32) -> QLinkCard {
        QLinkCard {
            name: name.to_string(),
            scope: scope.to_string(),
            value: value.to_string(),
            pos,
            ..Default::default()
        }
    }

    /// The knob moves nothing here.
    pub fn is_free(&self) -> bool {
        self.name.is_empty()
    }
}

/// The four Q-Link cards, knob 1 at the top.
pub struct QLinkColumn {
    pub cards: [QLinkCard; 4],
    /// The knobs a finger rests on (the MPC's Q-Links sense touch).
    pub touched: [bool; 4],
    /// The bank shown ("Play", "Mixer", "Arp"): not drawn (the cards fill
    /// the column, as in the mockups), kept for the log and tests.
    pub title: String,
    /// A header over the cards, its two lines and its colour, for a bank
    /// that must never pass for another: the note inspector's "Note edit"
    /// over "3 notes" (piano roll plan 1C.1), so a turn is known to move
    /// notes and not a sound. None: the cards fill the column.
    pub header: Option<(String, String, Color)>,
    drag: Option<(usize, i32)>,
}

impl Default for QLinkColumn {
    fn default() -> Self {
        QLinkColumn::new()
    }
}

/// Space between the cards.
const CARD_GAP: i32 = 10;
/// The header's height, when there is one.
pub const HEADER_H: i32 = 44;

/// The space inside a card around its number, name and ring.
pub fn card_inner(card: Rect) -> Rect {
    card.inset_xy(10, 10)
}

/// A card's head, centred over its knob: the knob's number ("Q1") in
/// `number`'s colour, then the target's name under it in `ink` (a size
/// smaller when it is long, then cut with "…"). Returns the room left for
/// the ring. The Sample tabs' knob cards draw the same head.
pub fn card_head(
    cx: &mut PaintCx,
    inner: Rect,
    knob: usize,
    name: &str,
    number: Color,
    ink: Color,
) -> Rect {
    let big = cx.theme.text_size.bigger();
    let (top, rest) = inner.take_top(if big { 20 } else { 18 });
    let number_px = cx.theme.sized(TextRole::Annotation, SIZE_FLOOR);
    cx.text(
        FontId::Bold,
        number_px,
        top,
        Align::Center,
        number,
        &format!("Q{}", knob + 1),
    );
    let (line, rest) = rest.take_top(if big { 28 } else { 24 });
    let px = fitting_as(cx, TextRole::Name, name, line.w);
    cx.text(FontId::Bold, px, line, Align::Center, ink, name);
    rest
}

/// The size for a card's name or value in `w` pixels: 16 px, or the
/// size floor (14) when it would not fit ("Loop start", "12 of 15").
pub fn fitting(cx: &mut PaintCx, s: &str, w: i32) -> f32 {
    if cx.measure(FontId::Bold, 16.0, s) > w {
        SIZE_FLOOR
    } else {
        16.0
    }
}

/// [`fitting`] for a `role`: at a bigger Text size the role's size, else
/// 2 px smaller steps down to its Annotation size ("Loop start" at 20 px
/// is wider than a card), where it is cut with "…" as before.
pub fn fitting_as(cx: &mut PaintCx, role: TextRole, s: &str, w: i32) -> f32 {
    let t = cx.theme.clone();
    let Some(most) = t.text_size.px(role) else {
        return fitting(cx, s, w);
    };
    let least = t.sized(TextRole::Annotation, SIZE_FLOOR);
    let mut px = most;
    while px > least && cx.measure(FontId::Bold, px, s) > w {
        px -= 2.0;
    }
    px.max(least)
}

impl QLinkColumn {
    pub fn new() -> QLinkColumn {
        QLinkColumn {
            cards: Default::default(),
            touched: [false; 4],
            title: "Q-LINKS".to_string(),
            header: None,
            drag: None,
        }
    }

    /// The four cards, filling the column top to bottom.
    pub fn card_rects(r: Rect) -> [Rect; 4] {
        let h = ((r.h - 3 * CARD_GAP) / 4).max(0);
        std::array::from_fn(|i| Rect::new(r.x, r.y + i as i32 * (h + CARD_GAP), r.w, h))
    }

    /// The header's place in the column `r`, and the room left for the
    /// cards under it.
    pub fn header_rects(r: Rect) -> (Rect, Rect) {
        let (head, rest) = r.take_top(HEADER_H);
        (head, rest.take_top(CARD_GAP).1)
    }

    /// The four cards in the column `r` as it is drawn now: under the
    /// header when there is one.
    pub fn rects(&self, r: Rect) -> [Rect; 4] {
        match self.header {
            Some(_) => QLinkColumn::card_rects(QLinkColumn::header_rects(r).1),
            None => QLinkColumn::card_rects(r),
        }
    }

    /// The card under (x, y), if any.
    pub fn card_at(r: Rect, x: i32, y: i32) -> Option<usize> {
        QLinkColumn::card_rects(r)
            .iter()
            .position(|c| c.contains(x, y))
    }

    /// The colour knob `k`'s card draws in on `t`: its target's own, or
    /// the theme's colour for the knob.
    pub fn colour(&self, t: &Theme, k: usize) -> Color {
        self.cards[k].color.unwrap_or_else(|| t.qlink(k))
    }
}

impl Widget for QLinkColumn {
    fn paint(&self, cx: &mut PaintCx, r: Rect) {
        let t = cx.theme.clone();
        cx.canvas.fill_rect(r, t.bg);
        if let Some((top, under, col)) = &self.header {
            let (hr, _) = QLinkColumn::header_rects(r);
            cx.canvas.fill_round_rect(hr, t.radius, *col);
            let ink = t.ink_on(*col);
            let (a, b) = hr.inset_xy(6, 4).take_top(20);
            cx.text(FontId::Bold, 14.0, a, Align::Center, ink, top);
            let px = fitting(cx, under, b.w).min(SIZE_FLOOR);
            cx.text(FontId::Sans, px, b, Align::Center, ink, under);
        }
        for (k, cr) in self.rects(r).into_iter().enumerate() {
            let card = &self.cards[k];
            let col = self.colour(&t, k);
            let on = self.touched[k];
            cx.canvas
                .fill_round_rect(cr, t.radius, if on { t.raised } else { t.surface });
            if on {
                cx.canvas.stroke_round_rect(cr, t.radius, 2, col);
            }
            let inner = card_inner(cr);
            if card.is_free() {
                let (top, rest) = inner.take_top(18);
                cx.text(
                    FontId::Bold,
                    SIZE_FLOOR,
                    top,
                    Align::Center,
                    t.text_faint,
                    &format!("Q{}", k + 1),
                );
                cx.text(
                    FontId::Sans,
                    SIZE_FLOOR,
                    rest,
                    Align::Center,
                    t.text_faint,
                    "free",
                );
                continue;
            }
            cx.canvas
                .fill_round_rect(Rect::new(cr.x, cr.y + 14, 4, (cr.h - 28).max(0)), 2, col);
            // The number in the knob's colour, kept readable on the card
            // (a light theme darkens a pastel).
            let number = t.readable(col, if on { t.raised } else { t.surface });
            let rest = card_head(cx, inner, k, &card.name, number, t.text);
            // The knob: 270 degrees of dots, open at the bottom.
            let d = rest.h.min(rest.w - 10).max(20);
            let (ox, oy) = (rest.x + rest.w / 2, rest.y + rest.h / 2 + 2);
            let rad = d as f32 / 2.0 - 5.0;
            draw::ring(cx, ox, oy, rad, card.pos, card.bipolar, col);
            let vr = Rect::new(ox - rad as i32, oy - 12, 2 * rad as i32, 24);
            // At a bigger Text size kept inside the ring's dots.
            let room = vr.w - if t.text_size.bigger() { 18 } else { 6 };
            let px = fitting_as(cx, TextRole::Value, &card.value, room);
            cx.text(FontId::Bold, px, vr, Align::Center, t.text, &card.value);
        }
    }

    fn targets(&self, r: Rect) -> Vec<Target> {
        self.rects(r)
            .iter()
            .enumerate()
            // A card with nothing to move on this page is drawn blank.
            .map(|(k, c)| {
                let name = self.cards[k].name.clone();
                let blank = name.is_empty();
                Target::drag("knob-card", k, name, *c).disabled_if(blank)
            })
            .collect()
    }

    fn steps(&self, t: &Target) -> bool {
        t.id == "knob-card"
    }

    /// As the knob turned: a drag's detents, by the wheel's.
    fn step(&mut self, t: &Target, delta: i32, _r: Rect) -> Option<EventKind> {
        (delta != 0).then_some(EventKind::Step {
            index: t.index,
            delta,
        })
    }

    fn touch(&mut self, _f: u64, phase: Touch, x: i32, y: i32, r: Rect) -> Option<EventKind> {
        match phase {
            Touch::Down => {
                self.drag = self
                    .rects(r)
                    .iter()
                    .position(|c| c.contains(x, y))
                    .map(|k| (k, y));
                None
            }
            Touch::Move => {
                let (k, from) = self.drag?;
                let detents = (from - y) / DRAG_DETENT;
                if detents == 0 {
                    return None;
                }
                self.drag = Some((k, from - detents * DRAG_DETENT));
                Some(EventKind::Step {
                    index: k,
                    delta: detents,
                })
            }
            _ => {
                self.drag = None;
                None
            }
        }
    }
}

/// The master strip, as the mockups' wide meter: "MASTER", a dB scale, the
/// two sides' meters in segments with their peaks, the safety limiter's
/// gain reduction beside them, the fader's handle across them, then the
/// level and "LIM" under. Levels sit on the meter's scale
/// ([`draw::meter_frac`]: -48 dB at the bottom to +6 dB at the top), the
/// handle too, so a drag on the bar gives the fader's place on that scale
/// as [`EventKind::Value`] (turn it into dB with [`draw::meter_db`]). The
/// fader follows the finger from where it lands (layout spec 1a): landing
/// moves nothing, and a drag moves it as far as the finger goes.
pub struct MasterBar {
    /// Each side's level now, dBFS (-120 for silence).
    pub peak_db: [f32; 2],
    /// Each side's held peak, dBFS.
    pub hold_db: [f32; 2],
    /// The master fader, dB.
    pub fader_db: f32,
    /// The level as text: "-1.5".
    pub text: String,
    /// The safety limiter's gain reduction, dB (0 when it rests).
    pub limit_db: f32,
    /// Each finger on the bar: where it landed (y) and the fader's place
    /// then.
    drag: Fingers<(i32, f32)>,
}

impl Default for MasterBar {
    fn default() -> Self {
        MasterBar::new()
    }
}

/// How far the held peaks fall at each [`MasterBar::feed`], dB.
const HOLD_FALL_DB: f32 = 0.6;
/// The limiter's scale: this many dB of gain reduction fill its bar.
const LIMIT_SCALE_DB: f32 = 12.0;
/// The master fader's step per detent of the data wheel, dB.
const MASTER_STEP_DB: f32 = 0.5;

impl MasterBar {
    pub fn new() -> MasterBar {
        MasterBar {
            peak_db: [-120.0; 2],
            hold_db: [-120.0; 2],
            fader_db: 0.0,
            text: String::new(),
            limit_db: 0.0,
            drag: Fingers::new(),
        }
    }

    /// New levels: the held peaks follow them up at once and fall slowly.
    /// True when anything drawn changed.
    pub fn feed(&mut self, db: [f32; 2]) -> bool {
        let before = (self.peak_db, self.hold_db);
        for ch in 0..2 {
            self.peak_db[ch] = db[ch];
            self.hold_db[ch] = db[ch].max(self.hold_db[ch] - HOLD_FALL_DB);
        }
        let seen = |x: f32| (x.max(-48.0) * 2.0).round();
        (0..2).any(|ch| {
            seen(before.0[ch]) != seen(self.peak_db[ch])
                || seen(before.1[ch]) != seen(self.hold_db[ch])
        })
    }

    /// The meters' track inside the bar `r`.
    pub fn track(r: Rect) -> Rect {
        let inner = r.inset_xy(8, 12);
        let (_, rest) = inner.take_top(18);
        let (_, rest) = rest.take_bottom(46);
        rest.inset_xy(0, 8)
    }

    /// Where `db` sits on the track (+6 dB at the top, -48 dB at the bottom).
    pub fn y_of(track: Rect, db: f32) -> i32 {
        track.bottom() - (draw::meter_frac(db) * track.h as f32) as i32
    }
}

impl Widget for MasterBar {
    fn paint(&self, cx: &mut PaintCx, r: Rect) {
        let t = cx.theme.clone();
        cx.canvas.fill_rect(r, t.bg);
        cx.panel(r);
        let inner = r.inset_xy(8, 12);
        let (top, _) = inner.take_top(18);
        // Across the whole bar: a slim one's inside is narrower than the
        // word.
        let top = Rect::new(r.x, top.y, r.w, top.h);
        // In capitals it is wider than the slim bar at the size floor;
        // at a bigger Text size as big as fits across the bar.
        let mut px = t.sized(TextRole::Annotation, SIZE_FLOOR);
        while px > SIZE_FLOOR && cx.measure(FontId::Bold, px, "Master") > r.w - 2 {
            px -= 1.0;
        }
        cx.text(FontId::Bold, px, top, Align::Center, t.text_dim, "Master");
        let (bottom, _) = inner.take_bottom(46);
        let bars = MasterBar::track(r);
        let beside = r.w >= SCALE_BESIDE_W;
        // The scale on the left, two bars, then the limiter's reduction;
        // in a slim bar the two bars and the limiter in the middle, and
        // the scale over them.
        let bw = 9;
        let scale = Rect::new(bars.x, bars.y, 20, bars.h);
        let bx = if beside {
            scale.right() + 4
        } else {
            bars.x + (bars.w - (2 * bw + 2 + 6 + 5)) / 2
        };
        let marks = [0.0f32, -6.0, -12.0, -24.0, -36.0];
        if beside {
            for db in marks {
                let y = MasterBar::y_of(bars, db);
                let txt = format!("{}", db.abs() as i32);
                cx.text(
                    FontId::Sans,
                    t.sized(TextRole::Annotation, SIZE_FLOOR),
                    Rect::new(scale.x, y - 7, scale.w, 14),
                    Align::Right,
                    t.text_faint,
                    &txt,
                );
            }
        }
        for side in 0..2 {
            let br = Rect::new(bx + side as i32 * (bw + 2), bars.y, bw, bars.h);
            draw::meter_bar(cx, br, self.peak_db[side], self.hold_db[side], true);
        }
        let gx = bx + 2 * bw + 6;
        cx.canvas
            .fill_rect(Rect::new(gx, bars.y, 5, bars.h), t.raised);
        if self.limit_db > 0.05 {
            let gh = (self.limit_db / LIMIT_SCALE_DB * bars.h as f32) as i32;
            cx.canvas
                .fill_rect(Rect::new(gx, bars.y, 5, gh.clamp(3, bars.h.max(3))), t.warn);
        }
        if !beside {
            // The scale on the meter: a tick at the left and the number on
            // a dark backing, so it reads over the bars at any level.
            for db in marks {
                let y = MasterBar::y_of(bars, db);
                let txt = format!("{}", db.abs() as i32);
                let px = t.sized(TextRole::Annotation, SIZE_FLOOR);
                let w = cx.measure(FontId::Bold, px, &txt) + 6;
                cx.canvas
                    .fill_rect(Rect::new(bars.x - 2, y, 5, 1), t.text_dim);
                let bh = if t.text_size.bigger() { 20 } else { 16 };
                let back = Rect::new(bars.right() - w + 2, y - bh / 2, w, bh);
                cx.canvas.fill_round_rect(back, 3, t.bg.with_alpha(210));
                cx.text(FontId::Bold, px, back, Align::Center, t.text, &txt);
            }
        }
        let fy = MasterBar::y_of(bars, self.fader_db);
        cx.canvas
            .fill_round_rect(Rect::new(bx - 3, fy - 3, 2 * bw + 8, 6), 3, t.text);
        let (b1, b2) = bottom.take_top(22);
        // The level: a value's size where it fits across the bar.
        let mut px = t.sized(TextRole::Value, 14.0);
        while px > 14.0 && cx.measure(FontId::Bold, px, &self.text) > r.w - 4 {
            px -= 1.0;
        }
        let b1 = if t.text_size.bigger() {
            Rect::new(r.x, b1.y, r.w, b1.h)
        } else {
            b1
        };
        cx.text(FontId::Bold, px, b1, Align::Center, t.text, &self.text);
        if self.limit_db > 0.05 {
            // Across the whole bar, as its name: the inside is narrower
            // than the words.
            let lim = format!("LIM {:.1}", self.limit_db);
            let mut px = t.sized(TextRole::Annotation, SIZE_FLOOR);
            while px > SIZE_FLOOR && cx.measure(FontId::Sans, px, &lim) > r.w - 2 {
                px -= 1.0;
            }
            cx.text(
                FontId::Sans,
                px,
                Rect::new(r.x, b2.y, r.w, b2.h),
                Align::Center,
                t.warn,
                &lim,
            );
        }
    }

    fn targets(&self, r: Rect) -> Vec<Target> {
        let tr = MasterBar::track(r);
        if tr.h <= 0 {
            return Vec::new();
        }
        // Secondary: the master level is a setting the wheel also steps,
        // and the touch design set's tab 3 sized the bar for it (52 px).
        vec![Target::drag("level", 0, self.text.clone(), r).class(Class::Secondary)]
    }

    fn steps(&self, _t: &Target) -> bool {
        true
    }

    /// SHIFT + the wheel's push: the master back to 0 dB.
    fn reset(&mut self, _t: &Target, _r: Rect) -> Option<EventKind> {
        (self.fader_db != 0.0).then(|| {
            self.fader_db = 0.0;
            EventKind::Value(draw::meter_frac(0.0))
        })
    }

    /// Half a dB per detent, on the meter's scale as a drag gives it.
    fn step(&mut self, _t: &Target, delta: i32, _r: Rect) -> Option<EventKind> {
        let db = (self.fader_db + delta as f32 * MASTER_STEP_DB).clamp(-48.0, 6.0);
        (db != self.fader_db).then(|| {
            self.fader_db = db;
            EventKind::Value(draw::meter_frac(db))
        })
    }

    fn touch(&mut self, finger: u64, phase: Touch, _x: i32, y: i32, r: Rect) -> Option<EventKind> {
        let tr = MasterBar::track(r);
        match phase {
            Touch::Down => {
                if tr.h > 0 {
                    self.drag.put(finger, (y, draw::meter_frac(self.fader_db)));
                }
                None
            }
            Touch::Move => {
                let &(from, start) = self.drag.get(finger)?;
                let f = (start + (from - y) as f32 / tr.h.max(1) as f32).clamp(0.0, 1.0);
                (f != start || from != y).then_some(EventKind::Value(f))
            }
            Touch::Up | Touch::Cancel => {
                self.drag.take(finger);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column() -> Rect {
        Rect::new(1280 - 12 - COLUMN_WIDTH, 84, COLUMN_WIDTH, 666)
    }

    #[test]
    fn the_data_wheel_turns_a_card_or_the_master_level() {
        let mut q = QLinkColumn::new();
        let t = &q.targets(column())[2];
        assert!(q.steps(t));
        assert_eq!(
            q.step(t, -2, column()),
            Some(EventKind::Step {
                index: 2,
                delta: -2
            }),
            "as a drag of two detents down"
        );
        let mut m = MasterBar::new();
        let r = Rect::new(0, 0, 90, 600);
        let t = &m.targets(r)[0];
        assert!(m.steps(t));
        assert_eq!(
            m.step(t, 2, r),
            Some(EventKind::Value(draw::meter_frac(1.0)))
        );
        assert_eq!(m.fader_db, 1.0);
        m.fader_db = 6.0;
        assert_eq!(m.step(t, 1, r), None, "at the top");
        // SHIFT + the wheel's push: back to 0 dB; a card has no default.
        assert_eq!(m.reset(t, r), Some(EventKind::Value(draw::meter_frac(0.0))));
        assert_eq!(m.reset(t, r), None);
        let t = &q.targets(column())[2];
        assert_eq!(q.reset(t, column()), None);
    }

    #[test]
    fn four_cards_fill_the_column_in_order() {
        let cards = QLinkColumn::card_rects(column());
        assert!(
            cards.windows(2).all(|w| w[0].bottom() < w[1].y),
            "{cards:?}"
        );
        assert!(cards[3].bottom() <= column().bottom());
        assert!(
            cards.iter().all(|c| c.h > 140 && c.w == COLUMN_WIDTH),
            "{cards:?}"
        );
        let mid = cards[2];
        assert_eq!(
            QLinkColumn::card_at(column(), mid.x + 10, mid.y + 10),
            Some(2)
        );
        assert_eq!(
            QLinkColumn::card_at(column(), mid.x + 10, cards[1].bottom() + 4),
            None,
            "the gap is not a card"
        );
    }

    #[test]
    fn a_drag_up_a_card_turns_its_knob_by_detents() {
        let mut q = QLinkColumn::new();
        let r = column();
        let c = QLinkColumn::card_rects(r)[1];
        let y = c.y + c.h / 2;
        assert_eq!(q.touch(1, Touch::Down, c.x + 20, y, r), None);
        assert_eq!(
            q.touch(1, Touch::Move, c.x + 20, y - DRAG_DETENT + 1, r),
            None,
            "less than a detent"
        );
        assert_eq!(
            q.touch(1, Touch::Move, c.x + 20, y - 3 * DRAG_DETENT, r),
            Some(EventKind::Step { index: 1, delta: 3 })
        );
        assert_eq!(
            q.touch(1, Touch::Move, c.x + 20, y - DRAG_DETENT, r),
            Some(EventKind::Step {
                index: 1,
                delta: -2
            })
        );
        assert_eq!(q.touch(1, Touch::Up, c.x + 20, y, r), None);
        assert_eq!(
            q.touch(2, Touch::Move, c.x + 20, y - 40, r),
            None,
            "no drag after the lift"
        );
    }

    #[test]
    fn a_card_takes_its_target_colour_or_the_knobs() {
        let mut q = QLinkColumn::new();
        q.cards[0] = QLinkCard::new("Wash", "Macro 1", "80 %", 0.8);
        q.cards[0].color = Some(Color::rgb(0xC77DBA));
        let t = Theme::dark();
        assert_eq!(q.colour(&t, 0), Color::rgb(0xC77DBA));
        assert_eq!(q.colour(&t, 1), t.qlink(1));
        assert!(q.cards[2].is_free());
    }

    #[test]
    fn the_master_bar_follows_a_drag_from_where_it_lands() {
        let mut m = MasterBar::new();
        let r = Rect::new(1032, 84, MASTER_WIDTH, 666);
        let tr = MasterBar::track(r);
        let at = draw::meter_frac(0.0);
        // Landing anywhere moves nothing, and a tap changes nothing.
        assert_eq!(m.touch(1, Touch::Down, tr.x, tr.y, r), None);
        assert_eq!(m.touch(1, Touch::Up, tr.x, tr.y, r), None);
        // A drag moves it as far as the finger goes, up or down.
        let mid = tr.y + tr.h / 2;
        assert_eq!(m.touch(2, Touch::Down, tr.x, mid, r), None);
        let Some(EventKind::Value(f)) = m.touch(2, Touch::Move, tr.x, mid - tr.h / 10, r) else {
            panic!("a value");
        };
        assert!((f - (at + 0.1)).abs() < 0.01, "{f}");
        assert_eq!(
            m.touch(2, Touch::Move, tr.x, mid + tr.h, r),
            Some(EventKind::Value(0.0)),
            "to the bottom of the scale"
        );
        assert_eq!(m.touch(2, Touch::Cancel, tr.x, mid, r), None);
        assert_eq!(m.touch(2, Touch::Move, tr.x, tr.y, r), None, "let go");
        assert_eq!(MasterBar::y_of(tr, 6.0), tr.y);
        assert_eq!(MasterBar::y_of(tr, -48.0), tr.bottom());
        // Held peaks follow up at once and fall slowly.
        assert!(m.feed([-6.0, -12.0]));
        assert!(m.feed([-30.0, -30.0]));
        assert_eq!(m.hold_db, [-6.0 - HOLD_FALL_DB, -12.0 - HOLD_FALL_DB]);
    }
}
