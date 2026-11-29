//! An audio clip's tools (audio tracks phase 6.1.3, board 1a, layout spec
//! 4j): the clip card's last row, **Tools ›**, opens them over the Clips
//! grid, as the Mixer's strip menu opens over the strips.
//!
//! - **The title** names the clip ("RIFF · TOOLS").
//! - **Each tool** is a button with its name and, under it, what it would
//!   do in words. One that can't run now is faint, and a tap on it still
//!   reports it, for the page to say why. While a tool runs, its line says
//!   how far it has got, with a line filling along the button's foot.
//! - **A tap off it** (`Toggle(`[`TOOLS_CLOSE`]`)`), or Tools again,
//!   closes it; it takes every touch on the grid while it is open, as the
//!   scene card does. Each acts on the lift, on what the finger landed on
//!   (spec 1a's lift inside), as the Song view's Tempo and Edit cards.
//!
//! Consolidate is the first tool; Commit stretch (6.1.4) and Overdub
//! (6.2) join it as they are built. The page builds it
//! ([`crate::view::clip_tools`]).

use mpfree_ui::sizes::SIZE_FLOOR;
use mpfree_ui::{Align, Class, EventKind, Fingers, FontId, PaintCx, Press, Rect, Target, Touch};

/// A tap on tool `k` reports `Toggle(TOOLS_TAP + k)`.
pub const TOOLS_TAP: usize = 0x7E00;
/// A touch off the tools reports `Toggle(TOOLS_CLOSE)`: they close.
/// Tools past [`TOOLS_MAX`] aren't reported.
pub const TOOLS_CLOSE: usize = 0x7E40;
/// The most tools a clip has.
pub const TOOLS_MAX: usize = 16;
/// The tools' width, how far down the grid they open, and each button's
/// height and the gap between two (board 1a).
pub const TOOLS_W: i32 = 456;
const TOP: i32 = 20;
const BUTTON_H: i32 = 90;
const GAP: i32 = 8;

/// One tool: its name, what it would do in words (or while it runs how
/// far it has got), whether it can run now, and while it runs how far it
/// has got, 0 to 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolButton {
    pub name: String,
    pub line: String,
    pub ok: bool,
    pub progress: Option<f32>,
}

/// The clip's tools, open over the grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipTools {
    /// "RIFF · TOOLS".
    pub title: String,
    pub tools: Vec<ToolButton>,
}

/// A finger that landed while the tools were open: what its lift asks
/// for, the area it must lift in, and whether it landed off the card.
#[derive(Clone, Debug)]
pub struct ToolsPress {
    press: Press,
    ask: Option<EventKind>,
    off: bool,
}

/// Where the tools' parts are, on the grid `r`.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolsParts {
    pub card: Rect,
    pub title: Rect,
    pub buttons: Vec<Rect>,
}

impl ClipTools {
    /// Where its parts are: at the grid's right, 20 px down, 456 px wide
    /// (narrower on a narrow grid), as tall as its buttons.
    pub fn parts(&self, r: Rect) -> ToolsParts {
        let n = self.tools.len() as i32;
        let w = TOOLS_W.min(r.w - 24);
        let h = (38 + n * (BUTTON_H + GAP) - GAP + 14).min(r.h - TOP - 4);
        let card = Rect::new(r.right() - w - 18, r.y + TOP, w, h);
        let buttons = (0..n)
            .map(|k| {
                Rect::new(
                    card.x + 12,
                    card.y + 38 + k * (BUTTON_H + GAP),
                    card.w - 24,
                    BUTTON_H,
                )
            })
            .collect();
        ToolsParts {
            card,
            title: Rect::new(card.x + 16, card.y + 10, card.w - 32, 20),
            buttons,
        }
    }

    pub fn paint(&self, cx: &mut PaintCx, r: Rect) {
        let t = cx.theme.clone();
        let p = self.parts(r);
        let shadow = Rect::new(p.card.x + 2, p.card.y + 4, p.card.w, p.card.h);
        cx.canvas.fill_round_rect(shadow, t.round(12), t.bg);
        let fill = t.surface.mix(t.raised, 0.35);
        cx.canvas.fill_round_rect(p.card, t.round(12), fill);
        cx.canvas
            .stroke_round_rect(p.card, t.round(12), 1, t.outline);
        cx.text(
            FontId::Bold,
            SIZE_FLOOR,
            p.title,
            Align::Left,
            t.text_dim,
            &self.title,
        );
        for (tool, b) in self.tools.iter().zip(&p.buttons) {
            let live = tool.ok || tool.progress.is_some();
            cx.canvas.fill_round_rect(*b, t.round(8), t.raised);
            cx.canvas.stroke_round_rect(
                *b,
                t.round(8),
                1,
                if tool.ok { t.accent } else { t.outline },
            );
            let (name, words) = if live {
                (t.text, t.text_dim)
            } else {
                (t.faded(t.text, t.raised), t.faded(t.text_dim, t.raised))
            };
            cx.text(
                FontId::Bold,
                t.size_small + 2.0,
                Rect::new(b.x + 14, b.y + 8, b.w - 28, 24),
                Align::Left,
                name,
                &tool.name,
            );
            let px = SIZE_FLOOR;
            for (i, line) in wrap(cx, &tool.line, px, b.w - 28)
                .iter()
                .take(3)
                .enumerate()
            {
                cx.text(
                    FontId::Sans,
                    px,
                    Rect::new(b.x + 14, b.y + 34 + i as i32 * 18, b.w - 28, 18),
                    Align::Left,
                    words,
                    line,
                );
            }
            if let Some(done) = tool.progress {
                let bar = Rect::new(b.x + 14, b.bottom() - 8, b.w - 28, 3);
                cx.canvas.fill_rect(bar, t.surface);
                let w = (bar.w as f32 * done.clamp(0.0, 1.0)).round() as i32;
                cx.canvas
                    .fill_rect(Rect::new(bar.x, bar.y, w, bar.h), t.accent);
            }
        }
    }

    /// Each tool (faint where it can't run now), and Close: the biggest
    /// band of the grid off the card (a touch anywhere off it closes them).
    pub fn targets(&self, r: Rect) -> Vec<Target> {
        let p = self.parts(r);
        let mut out: Vec<Target> = self
            .tools
            .iter()
            .zip(&p.buttons)
            .enumerate()
            .map(|(k, (tool, b))| {
                Target::tap("tool", TOOLS_TAP + k, tool.name.clone(), *b).disabled_if(!tool.ok)
            })
            .collect();
        out.push(Target::tap(
            "tools-close",
            TOOLS_CLOSE,
            "Close",
            close_area(r, p.card),
        ));
        out
    }

    /// A finger landing at (x, y): what its lift would ask for (a tool,
    /// faint or not: the page says why one can't run; off the card, Close;
    /// between the card's parts, nothing) and where it must lift.
    fn hit(&self, f: u64, r: Rect, x: i32, y: i32) -> ToolsPress {
        let p = self.parts(r);
        let at = |rect: Rect, ask: Option<EventKind>, off: bool| ToolsPress {
            press: Press::new(f, rect, x, y),
            ask,
            off,
        };
        if !p.card.contains(x, y) {
            return at(r, Some(EventKind::Toggle(TOOLS_CLOSE)), true);
        }
        match p.buttons.iter().position(|b| b.contains(x, y)) {
            Some(k) if k < TOOLS_MAX => {
                at(p.buttons[k], Some(EventKind::Toggle(TOOLS_TAP + k)), false)
            }
            _ => at(p.card, None, false),
        }
    }

    /// A touch while the tools are open: a tool, or Close off the card,
    /// acts as the finger lifts on what it landed on (spec 1a's lift
    /// inside), so a slide off or a cancel calls it off. `fingers` holds
    /// the fingers down, by finger.
    pub fn touch(
        &self,
        fingers: &mut Fingers<ToolsPress>,
        f: u64,
        phase: Touch,
        x: i32,
        y: i32,
        r: Rect,
    ) -> Option<EventKind> {
        if phase == Touch::Down {
            fingers.put(f, self.hit(f, r, x, y));
            return None;
        }
        if phase == Touch::Move {
            return None;
        }
        let tp = fingers.take(f)?;
        if phase == Touch::Cancel {
            return None;
        }
        let inside = if tp.off {
            r.contains(x, y) && !self.parts(r).card.contains(x, y)
        } else {
            tp.press.lifted_inside(x, y)
        };
        if inside {
            tp.ask
        } else {
            None
        }
    }
}

/// The biggest band of the grid `r` off the card, Normal or bigger
/// first: where Close is declared (a touch anywhere off the card closes
/// the tools), so it overlaps none of the card's buttons.
fn close_area(r: Rect, card: Rect) -> Rect {
    let bands = [
        Rect::new(r.x, r.y, r.w, card.y - r.y),
        Rect::new(r.x, card.bottom(), r.w, r.bottom() - card.bottom()),
        Rect::new(r.x, card.y, card.x - r.x, card.h),
        Rect::new(card.right(), card.y, r.right() - card.right(), card.h),
    ];
    bands
        .into_iter()
        .filter(|b| b.w > 0 && b.h > 0)
        .max_by_key(|b| {
            (
                b.w.min(b.h) >= Class::Normal.min_px(),
                b.w as i64 * b.h as i64,
            )
        })
        .unwrap_or(r)
}

/// `text` in lines no wider than `w` at `px`, broken between words.
pub(crate) fn wrap(cx: &mut PaintCx, text: &str, px: f32, w: i32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match lines.last_mut() {
            Some(l) if cx.measure(FontId::Sans, px, &format!("{l} {word}")) <= w => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> ClipTools {
        ClipTools {
            title: "RIFF · TOOLS".into(),
            tools: vec![ToolButton {
                name: "Consolidate".into(),
                line: "One recording at the clip's own tempo, 120 BPM, from its 3 regions with their gains, fades, slip and reverse.".into(),
                ok: true,
                progress: None,
            }],
        }
    }

    /// Board 1a: 456 px wide at the grid's right, 20 px down; a button
    /// 432 by 90 a tool; a tap on one reports it on the lift, faint or
    /// not; a touch off them closes them; on the card between, nothing; a
    /// slide off or a cancel, nothing.
    #[test]
    fn the_tools_open_over_the_grid_and_report_a_tool_or_close() {
        let r = Rect::new(12, 140, 854, 534);
        let mut c = tools();
        let p = c.parts(r);
        assert_eq!((p.card.x, p.card.y, p.card.w), (866 - 18 - 456, 160, 456));
        assert_eq!(p.card.h, 38 + 90 + 14);
        assert_eq!(p.buttons.len(), 1);
        assert_eq!((p.buttons[0].w, p.buttons[0].h), (432, 90));
        let b = p.buttons[0];
        let mut fingers = Fingers::new();
        let mut tap = |c: &ClipTools, x, y| {
            assert_eq!(c.touch(&mut fingers, 3, Touch::Down, x, y, r), None);
            c.touch(&mut fingers, 3, Touch::Up, x, y, r)
        };
        assert_eq!(
            tap(&c, b.x + 20, b.y + 20),
            Some(EventKind::Toggle(TOOLS_TAP))
        );
        assert_eq!(tap(&c, p.card.x + 4, p.card.y + 4), None);
        assert_eq!(
            tap(&c, r.x + 20, r.y + 300),
            Some(EventKind::Toggle(TOOLS_CLOSE))
        );
        c.tools[0].ok = false;
        assert_eq!(
            tap(&c, b.x + 20, b.y + 20),
            Some(EventKind::Toggle(TOOLS_TAP))
        );
        // Slid off a tool, or off the grid's band onto the card, or
        // cancelled: nothing.
        let mut f = Fingers::new();
        assert_eq!(c.touch(&mut f, 1, Touch::Down, b.x + 20, b.y + 20, r), None);
        assert_eq!(c.touch(&mut f, 1, Touch::Up, r.x + 20, r.y + 300, r), None);
        assert_eq!(
            c.touch(&mut f, 1, Touch::Down, r.x + 20, r.y + 300, r),
            None
        );
        assert_eq!(c.touch(&mut f, 1, Touch::Up, b.x + 20, b.y + 20, r), None);
        assert_eq!(c.touch(&mut f, 1, Touch::Down, b.x + 20, b.y + 20, r), None);
        assert_eq!(
            c.touch(&mut f, 1, Touch::Cancel, b.x + 20, b.y + 20, r),
            None
        );
        assert!(f.is_empty());
        // Close is declared off the card: it overlaps no tool.
        let t = c.targets(r);
        let ids: Vec<&str> = t.iter().map(|t| t.id).collect();
        assert_eq!(ids, ["tool", "tools-close"]);
        assert!(!t[0].enabled);
        let (a, z) = (t[0].rect, t[1].rect);
        assert!(!(a.x < z.right() && z.x < a.right() && a.y < z.bottom() && z.y < a.bottom()));
        assert!(!p.card.contains(z.x + z.w / 2, z.y + z.h / 2));
    }
}
