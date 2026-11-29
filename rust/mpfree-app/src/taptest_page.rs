//! The Tap test page (the touch plan's A5, the touch design set's tab 8):
//! the untimed parts of `mpfree_touch::taptest` on screen, at the owner's
//! own pace. A list of the parts, each with its Start; a part's first
//! screen says what to do; then its targets come one at a time over the
//! whole screen, each tap counting where it lands, hit or miss; then the
//! part's result in plain words, with Redo and Next.
//!
//! It opens from Prefs > System > Buttons and touch ("Tap test", beside the
//! Touch lab, reachable with SHIFT + MENU and the wheel) and closes with its
//! Exit or any page change from the app (MENU, a page button), which is how
//! a part is stopped: parts done are kept until MPFree restarts, and a part
//! stopped part-way says so. While it is open, touches go only to it.
//!
//! Nothing waits on the owner: no countdowns, no time limits. The one timer
//! is the glance part's, whose status shows for half a second by design.
//! Every tap's line (`touch-tap:`) and each part's summary
//! (`touch-tap-part:`) is queued for the screen thread to print, so the
//! device round's tool finds them in the app's log.

use crate::touchlab_page::TouchPage;
use mpfree_touch::mt::{ContactId, Phase};
use mpfree_touch::pointer::PointerEvent;
use mpfree_touch::taptest::{
    self, judge, plan, Layout, PartKind, PartSummary, Spot, TapRecorder, TapResult, Trial, PARTS,
};
use mpfree_ui::{Align, Color, FontId, PaintCx, Rect, Target, Touch, Widget};
use std::time::{SystemTime, UNIX_EPOCH};

/// How long the glance part's status shows.
const GLANCE_US: u64 = 500_000;
/// The list's and the part screens' top line.
const TOP: i32 = 96;
/// A row of the list of parts.
const ROW_H: i32 = 96;
const ROW_GAP: i32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Exit,
    /// A part's Start (or Redo) on the list.
    Part(usize),
    /// A part's first screen: begin its taps.
    Begin,
    /// Back to the list.
    List,
    /// The glance part: show the status.
    Show,
    Redo,
    Next,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    List,
    /// A part's first screen.
    Intro(usize),
    /// Trial `.1` of part `.0` is shown (for the glance part, its answers).
    Trial(usize, usize),
    /// The glance part: Show is waiting for trial `.1`.
    GlanceReady(usize, usize),
    /// The glance part: the status on screen since `.2`.
    GlanceShowing(usize, usize, u64),
    /// A part's result.
    Summary(usize),
}

/// What a finger is doing, from its press to its lift.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Finger {
    Button(Button),
    Trial,
    Ignored,
}

pub struct TapTestView {
    clock: Box<dyn Fn() -> u64 + Send>,
    /// A fixed seed for every part (tests and sample screens); None: the
    /// clock's time when a part begins.
    seed: Option<u64>,
    stage: Stage,
    screen: Spot,
    trials: Vec<Trial>,
    recorder: TapRecorder,
    taps: Vec<TapResult>,
    results: Vec<Option<PartSummary>>,
    fingers: Vec<(u64, Finger)>,
    lines: Vec<String>,
    exit: bool,
    /// The kernel's time for the next finger event, if the caller has it.
    event_time: Option<u64>,
}

impl TapTestView {
    /// Times are wall-clock microseconds, the clock evdev stamps finger
    /// events with (see the Touch lab), so the kernel's own times can be
    /// used (`set_event_time`).
    pub fn new() -> TapTestView {
        TapTestView::with_clock(Box::new(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_micros() as u64)
                .unwrap_or(0)
        }))
    }

    /// `clock`: microseconds on any steady clock (tests pass their own).
    pub fn with_clock(clock: Box<dyn Fn() -> u64 + Send>) -> TapTestView {
        TapTestView {
            clock,
            seed: None,
            stage: Stage::List,
            screen: Spot::new(0, 0, 1280, 800),
            trials: Vec::new(),
            recorder: TapRecorder::default(),
            taps: Vec::new(),
            results: vec![None; PARTS.len()],
            fingers: Vec::new(),
            lines: Vec::new(),
            exit: false,
            event_time: None,
        }
    }

    /// Lay every part out from `seed` (sample screens and tests).
    pub fn set_seed(&mut self, seed: u64) {
        self.seed = Some(seed);
    }

    /// Stop the clock at `at` (sample screens: the glance part's status
    /// stays up however long the screen takes to draw).
    pub fn freeze_clock(&mut self, at: u64) {
        self.clock = Box::new(move || at);
    }

    /// The trial on screen, if one is (sample screens and tests).
    pub fn shown(&self) -> Option<&Trial> {
        match self.stage {
            Stage::Trial(_, i) | Stage::GlanceReady(_, i) | Stage::GlanceShowing(_, i, _) => {
                self.trials.get(i)
            }
            _ => None,
        }
    }

    /// The middle of the button labelled `label` on the page `r`, if shown
    /// (sample screens and tests).
    pub fn button_at(&self, r: Rect, label: &str) -> Option<(i32, i32)> {
        self.buttons(r)
            .into_iter()
            .find(|(_, _, l)| l == label)
            .map(|(_, b, _)| (b.x + b.w / 2, b.y + b.h / 2))
    }

    /// The middle of part `p`'s Start (or Redo) on the list.
    pub fn part_button_at(&self, r: Rect, p: usize) -> Option<(i32, i32)> {
        self.buttons(r)
            .into_iter()
            .find(|(b, _, _)| *b == Button::Part(p))
            .map(|(_, b, _)| (b.x + b.w / 2, b.y + b.h / 2))
    }

    /// Back to the list, each time the page is opened. Parts done are kept.
    pub fn reset(&mut self) {
        self.stage = Stage::List;
        self.exit = false;
        self.fingers.clear();
        self.lines.push(taptest::open_line());
    }

    /// Journal lines queued since the last call.
    pub fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }

    pub fn has_lines(&self) -> bool {
        !self.lines.is_empty()
    }

    /// True once Exit was pressed (cleared by `reset`).
    pub fn wants_exit(&self) -> bool {
        self.exit
    }

    /// The kernel's timestamp (microseconds, wall clock) of the finger event
    /// about to be passed to `touch`, used when within a second of this
    /// page's clock.
    pub fn set_event_time(&mut self, time_us: u64) {
        self.event_time = Some(time_us);
    }

    /// Leave: a part under way is summed up as far as it got and logged,
    /// then `touch-tap-exit`. Again does nothing until `reset`.
    pub fn leave(&mut self) {
        if self.exit {
            return;
        }
        if let Some(p) = self.running() {
            if !self.taps.is_empty() {
                self.finish(p);
            }
        }
        self.stage = Stage::List;
        self.lines.push("touch-tap-exit".to_string());
        self.exit = true;
    }

    /// Show the glance part's answers once its half second is up. Returns
    /// true when the screen changed.
    pub fn tick(&mut self) -> bool {
        if let Stage::GlanceShowing(p, i, t0) = self.stage {
            let now = (self.clock)();
            if now >= t0 + GLANCE_US {
                self.stage = Stage::Trial(p, i);
                self.recorder = TapRecorder::new(now);
                return true;
            }
        }
        false
    }

    /// The glance part's answers at once, its half second skipped (sample
    /// screens).
    pub fn show_answers(&mut self) {
        if let Stage::GlanceReady(p, i) | Stage::GlanceShowing(p, i, _) = self.stage {
            self.stage = Stage::Trial(p, i);
            self.recorder = TapRecorder::new((self.clock)());
        }
    }

    /// The part whose taps are under way.
    fn running(&self) -> Option<usize> {
        match self.stage {
            Stage::Trial(p, _) | Stage::GlanceReady(p, _) | Stage::GlanceShowing(p, _, _) => {
                Some(p)
            }
            _ => None,
        }
    }

    fn kind(p: usize) -> PartKind {
        PARTS[p].kind
    }

    fn begin(&mut self, p: usize, r: Rect) {
        let now = (self.clock)();
        let seed = self.seed.unwrap_or(now);
        self.screen = Spot::new(r.x, r.y, r.w, r.h);
        self.trials = plan(Self::kind(p), self.screen, seed);
        self.taps.clear();
        self.lines.push(taptest::start_line(
            Self::kind(p),
            self.trials.len(),
            seed,
            self.screen,
        ));
        self.show(p, 0, now);
    }

    /// Trial `i` of part `p` (or the part's end).
    fn show(&mut self, p: usize, i: usize, now: u64) {
        if i >= self.trials.len() {
            self.finish(p);
            return;
        }
        self.stage = if Self::kind(p) == PartKind::Glance {
            Stage::GlanceReady(p, i)
        } else {
            Stage::Trial(p, i)
        };
        self.recorder = TapRecorder::new(now);
    }

    fn finish(&mut self, p: usize) {
        let s = PartSummary::of(Self::kind(p), self.trials.len(), &self.taps);
        self.lines.push(s.journal_line());
        self.results[p] = Some(s);
        self.stage = Stage::Summary(p);
    }

    /// The part after `p` still to do, if any.
    fn next_part(&self, p: usize) -> Option<usize> {
        let todo = |i: &usize| !self.results[*i].as_ref().is_some_and(|s| s.done());
        (p + 1..PARTS.len())
            .find(todo)
            .or_else(|| (0..p).find(todo))
    }

    fn press(&mut self, b: Button, r: Rect) {
        let now = (self.clock)();
        match (b, self.stage) {
            (Button::Exit, _) => self.leave(),
            (Button::Part(p), _) => self.stage = Stage::Intro(p),
            (Button::Begin, Stage::Intro(p)) => self.begin(p, r),
            (Button::List, _) => self.stage = Stage::List,
            (Button::Show, Stage::GlanceReady(p, i)) => {
                self.stage = Stage::GlanceShowing(p, i, now);
            }
            (Button::Redo, Stage::Summary(p)) => self.stage = Stage::Intro(p),
            (Button::Next, Stage::Summary(p)) => {
                if let Some(n) = self.next_part(p) {
                    self.stage = Stage::Intro(n);
                }
            }
            _ => {}
        }
    }

    fn tapped(&mut self, ev: &PointerEvent) {
        let Stage::Trial(p, i) = self.stage else {
            return;
        };
        let Some(tap) = self.recorder.pointer(ev) else {
            return;
        };
        let result = judge(Self::kind(p), i, &self.trials[i], tap, self.screen);
        self.lines.push(result.journal_line());
        self.taps.push(result);
        self.show(p, i + 1, ev.time_us);
    }

    // ------------------------------------------------------------ layout

    fn exit_rect(r: Rect) -> Rect {
        Rect::new(r.right() - 150, r.y + 16, 130, 64)
    }

    fn row_rect(r: Rect, i: usize) -> Rect {
        Rect::new(
            r.x + 20,
            r.y + TOP + 16 + i as i32 * (ROW_H + ROW_GAP),
            r.w - 40,
            ROW_H,
        )
    }

    /// The buttons on screen now, none while a target is shown.
    fn buttons(&self, r: Rect) -> Vec<(Button, Rect, String)> {
        let bottom = r.bottom() - 100;
        let centred = |w: i32| r.x + (r.w - w) / 2;
        match self.stage {
            Stage::List => {
                let mut v = vec![(Button::Exit, Self::exit_rect(r), "Exit".to_string())];
                for i in 0..PARTS.len() {
                    let row = Self::row_rect(r, i);
                    let label = if self.results[i].is_some() {
                        "Redo"
                    } else {
                        "Start"
                    };
                    v.push((
                        Button::Part(i),
                        Rect::new(row.right() - 196, row.y + (row.h - 64) / 2, 180, 64),
                        label.to_string(),
                    ));
                }
                v
            }
            Stage::Intro(_) => vec![
                (Button::Exit, Self::exit_rect(r), "Exit".to_string()),
                (
                    Button::Begin,
                    Rect::new(centred(260), bottom - 16, 260, 76),
                    "Start".to_string(),
                ),
                (
                    Button::List,
                    Rect::new(r.x + 20, bottom - 10, 200, 64),
                    "All parts".to_string(),
                ),
            ],
            Stage::GlanceReady(..) => vec![(
                Button::Show,
                Rect::new(centred(260), bottom - 16, 260, 76),
                "Show".to_string(),
            )],
            Stage::Summary(p) => {
                let mut v = vec![
                    (Button::Exit, Self::exit_rect(r), "Exit".to_string()),
                    (
                        Button::Redo,
                        Rect::new(r.x + 20, bottom - 10, 200, 64),
                        "Redo".to_string(),
                    ),
                    (
                        Button::List,
                        Rect::new(r.right() - 220, bottom - 10, 200, 64),
                        "All parts".to_string(),
                    ),
                ];
                if self.next_part(p).is_some() {
                    v.push((
                        Button::Next,
                        Rect::new(centred(260), bottom - 16, 260, 76),
                        "Next part".to_string(),
                    ));
                }
                v
            }
            Stage::Trial(..) | Stage::GlanceShowing(..) => Vec::new(),
        }
    }
}

impl Default for TapTestView {
    fn default() -> Self {
        TapTestView::new()
    }
}

impl TouchPage for TapTestView {
    fn open(&mut self) {
        TapTestView::reset(self);
    }

    fn leave(&mut self) {
        TapTestView::leave(self);
    }

    fn wants_exit(&self) -> bool {
        TapTestView::wants_exit(self)
    }

    fn has_lines(&self) -> bool {
        TapTestView::has_lines(self)
    }

    fn take_lines(&mut self) -> Vec<String> {
        TapTestView::take_lines(self)
    }

    fn tick(&mut self) {
        TapTestView::tick(self);
    }

    /// The glance part's status: still for its half second, then the
    /// answers.
    fn waiting(&self) -> bool {
        matches!(self.stage, Stage::GlanceShowing(..))
    }

    fn set_event_time(&mut self, time_us: u64) {
        TapTestView::set_event_time(self, time_us);
    }
}

fn rect(s: Spot) -> Rect {
    Rect::new(s.x, s.y, s.w, s.h)
}

/// `s` broken into lines no wider than `w`.
fn wrap(cx: &mut PaintCx, font: FontId, px: f32, w: i32, s: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let tried = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && cx.measure(font, px, &tried) > w {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = tried;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Lines of text down from the top of `r`, `step` apart; returns the
/// height used.
#[allow(clippy::too_many_arguments)]
fn paragraph(
    cx: &mut PaintCx,
    font: FontId,
    px: f32,
    r: Rect,
    step: i32,
    color: Color,
    s: &str,
) -> i32 {
    let lines = wrap(cx, font, px, r.w, s);
    for (k, l) in lines.iter().enumerate() {
        let line = Rect::new(r.x, r.y + k as i32 * step, r.w, step);
        cx.text(font, px, line, Align::Left, color, l);
    }
    lines.len() as i32 * step
}

impl TapTestView {
    fn paint_head(&self, cx: &mut PaintCx, r: Rect, title: &str, sub: &str) {
        let t = cx.theme.clone();
        let head = Rect::new(r.x + 20, r.y + 14, r.w - 200, 40);
        cx.text(FontId::Bold, t.size_title, head, Align::Left, t.text, title);
        let line = Rect::new(r.x + 20, r.y + 56, r.w - 200, 28);
        cx.text(
            FontId::Sans,
            t.size_small,
            line,
            Align::Left,
            t.text_dim,
            sub,
        );
    }

    fn paint_list(&self, cx: &mut PaintCx, r: Rect) {
        let t = cx.theme.clone();
        self.paint_head(
            cx,
            r,
            "Tap test",
            "About 10 minutes, at your own pace: nothing is timed. MENU stops a part at any time.",
        );
        for (i, part) in PARTS.iter().enumerate() {
            let row = Self::row_rect(r, i);
            cx.panel(row);
            let num = Rect::new(row.x + 16, row.y + (row.h - 48) / 2, 48, 48);
            cx.canvas.fill_round_rect(num, 24, t.raised);
            cx.text(
                FontId::Bold,
                t.size_body,
                num,
                Align::Center,
                t.text,
                &(i + 1).to_string(),
            );
            let words = Rect::new(row.x + 84, row.y + 14, row.w - 84 - 470, 34);
            let title = if part.optional {
                format!("{} (optional)", part.title)
            } else {
                part.title.to_string()
            };
            cx.text(
                FontId::Bold,
                t.size_body,
                words,
                Align::Left,
                t.text,
                &title,
            );
            let gives = Rect::new(words.x, row.y + 50, words.w, 30);
            cx.text(
                FontId::Sans,
                t.size_small,
                gives,
                Align::Left,
                t.text_dim,
                part.gives,
            );
            let (status, color) = match &self.results[i] {
                Some(s) if s.done() => (
                    match part.kind {
                        PartKind::Land => format!("Done: {} taps", s.taps),
                        PartKind::Glance => format!("Done: {} of {} right", s.on_target, s.taps),
                        _ => format!("Done: {} of {} hit", s.on_target, s.taps),
                    },
                    t.good,
                ),
                Some(s) => (format!("Stopped at {} of {}", s.taps, s.planned), t.warn),
                None => (format!("{} taps", taptest::trials(part.kind)), t.text_dim),
            };
            let at = Rect::new(row.right() - 470, row.y, 260, row.h);
            cx.text(FontId::Sans, t.size_small, at, Align::Right, color, &status);
        }
        let foot = Rect::new(r.x + 20, r.bottom() - 60, r.w - 40, 30);
        cx.text(
            FontId::Sans,
            t.size_small,
            foot,
            Align::Left,
            t.text_dim,
            "Every tap goes to the system log, where the device round's tool collects it. Parts done are kept until MPFree restarts.",
        );
    }

    fn paint_intro(&self, cx: &mut PaintCx, r: Rect, p: usize) {
        let t = cx.theme.clone();
        let part = &PARTS[p];
        self.paint_head(
            cx,
            r,
            &format!("Part {} of {}: {}", p + 1, PARTS.len(), part.title),
            part.gives,
        );
        let panel = Rect::new(r.x + 20, r.y + TOP + 16, r.w - 40, 420);
        cx.panel(panel);
        let inner = panel.inset(28);
        let used = paragraph(
            cx,
            FontId::Sans,
            t.size_title,
            inner,
            48,
            t.text,
            part.instruction,
        );
        let n = taptest::trials(part.kind);
        let more = match part.kind {
            PartKind::Glance => format!(
                "{n} times. The answers come up in the middle; tap the one it said, or your best guess."
            ),
            PartKind::Neighbours => format!(
                "{n} pairs, one at a time over the whole screen. Every tap counts where it lands, hit or miss."
            ),
            _ => format!(
                "{n} targets, one at a time over the whole screen. Every tap counts where it lands, hit or miss."
            ),
        };
        let below = Rect::new(inner.x, inner.y + used + 24, inner.w, inner.h - used - 24);
        let used2 = paragraph(cx, FontId::Sans, t.size_body, below, 36, t.text_dim, &more);
        let last = Rect::new(below.x, below.y + used2 + 12, below.w, 36);
        cx.text(
            FontId::Sans,
            t.size_body,
            last,
            Align::Left,
            t.text_dim,
            "Nothing waits on you: take each one as it comes. MENU stops the part.",
        );
    }

    /// The part's name and how far it has got, small, away from the target.
    fn paint_progress(&self, cx: &mut PaintCx, r: Rect, p: usize, i: usize, near: Option<Spot>) {
        let t = cx.theme.clone();
        let words = format!("{} · {} of {}", PARTS[p].title, i + 1, self.trials.len());
        let top = Rect::new(r.x + r.w / 2 - 200, r.y + 6, 400, 28);
        let bottom = Rect::new(r.x + r.w / 2 - 200, r.bottom() - 34, 400, 28);
        let line = match near {
            Some(s) if rect(s).intersect(top.inset(-24)).is_empty() => top,
            Some(_) => bottom,
            None => top,
        };
        cx.text(
            FontId::Sans,
            t.size_small,
            line,
            Align::Center,
            t.text_dim,
            &words,
        );
    }

    fn paint_trial(&self, cx: &mut PaintCx, r: Rect, p: usize, i: usize) {
        let t = cx.theme.clone();
        let Some(trial) = self.trials.get(i) else {
            return;
        };
        let target = rect(trial.target);
        match trial.layout {
            Layout::Cross => {
                let (x, y) = trial.aim();
                cx.canvas
                    .fill_rect(Rect::new(x - 22, y - 1, 45, 3), t.accent);
                cx.canvas
                    .fill_rect(Rect::new(x - 1, y - 22, 3, 45), t.accent);
                cx.canvas
                    .fill_round_rect(Rect::new(x - 5, y - 5, 11, 11), 5, t.accent);
            }
            Layout::Isolated => {
                let radius = (target.w.min(target.h) / 6).min(t.radius);
                cx.canvas.fill_round_rect(target, radius, t.accent);
            }
            Layout::Dense | Layout::Gapped | Layout::Competing | Layout::Glance => {
                let radius = (target.w.min(target.h) / 6).min(t.radius);
                let lit = trial.layout != Layout::Glance;
                for (k, s) in trial.spots().into_iter().enumerate() {
                    let b = rect(s);
                    let on = lit && k == 0;
                    cx.canvas
                        .fill_round_rect(b, radius, if on { t.accent } else { t.raised });
                    if !on {
                        cx.canvas.stroke_round_rect(b, radius, 2, t.outline);
                    }
                    if let Some(w) = trial.words.get(k) {
                        let px = if b.h < 48 { t.size_small } else { t.size_body };
                        let ink = if on { t.on_accent } else { t.text };
                        cx.text(FontId::Bold, px, b, Align::Center, ink, w);
                    }
                }
                let ask = match (trial.layout, trial.word()) {
                    (Layout::Glance, _) => Some("What did it say?".to_string()),
                    (Layout::Competing, Some(w)) => Some(format!("Tap {w}")),
                    _ => None,
                };
                if let Some(ask) = ask {
                    // Above the buttons, or below them near the top.
                    let whole = trial
                        .spots()
                        .into_iter()
                        .map(rect)
                        .fold(target, |a, b| a.union(b));
                    let above = Rect::new(whole.x - 100, whole.y - 52, whole.w + 200, 40);
                    let line = if above.y > r.y + 40 {
                        above
                    } else {
                        Rect::new(above.x, whole.bottom() + 12, above.w, 40)
                    };
                    cx.text(FontId::Bold, t.size_body, line, Align::Center, t.text, &ask);
                }
            }
        }
        self.paint_progress(cx, r, p, i, Some(trial.target));
    }

    fn paint_glance(&self, cx: &mut PaintCx, r: Rect, p: usize, i: usize, showing: bool) {
        let t = cx.theme.clone();
        if showing {
            if let Some((word, at)) = self.trials.get(i).and_then(|tr| tr.status) {
                let chip = rect(at);
                cx.canvas.fill_round_rect(chip, chip.h / 2, t.raised);
                cx.canvas.stroke_round_rect(chip, chip.h / 2, 2, t.accent);
                cx.text(FontId::Bold, t.size_body, chip, Align::Center, t.text, word);
            }
            return;
        }
        let mid = Rect::new(r.x + 100, r.y + r.h / 2 - 60, r.w - 200, 120);
        let lines = [
            "Tap Show, then look for the status.",
            "It shows for half a second, somewhere on the screen.",
        ];
        for (k, l) in lines.iter().enumerate() {
            let line = Rect::new(mid.x, mid.y + k as i32 * 48, mid.w, 44);
            cx.text(
                FontId::Sans,
                t.size_body,
                line,
                Align::Center,
                if k == 0 { t.text } else { t.text_dim },
                l,
            );
        }
        self.paint_progress(cx, r, p, i, None);
    }

    fn paint_summary(&self, cx: &mut PaintCx, r: Rect, p: usize) {
        let t = cx.theme.clone();
        let part = &PARTS[p];
        let done = self.results[p].as_ref();
        let title = match done {
            Some(s) if s.done() => format!("Part {} done: {}", p + 1, part.title),
            _ => format!("Part {} stopped: {}", p + 1, part.title),
        };
        self.paint_head(cx, r, &title, "Your numbers are in the system log too.");
        let panel = Rect::new(r.x + 20, r.y + TOP + 16, r.w - 40, 460);
        cx.panel(panel);
        let mut at = panel.inset(28);
        for s in done.map(|s| s.sentences()).unwrap_or_default() {
            let used = paragraph(cx, FontId::Sans, t.size_body, at, 40, t.text, &s);
            at = Rect::new(at.x, at.y + used + 8, at.w, at.h - used - 8);
        }
    }
}

impl Widget for TapTestView {
    fn paint(&self, cx: &mut PaintCx, r: Rect) {
        let t = cx.theme.clone();
        cx.canvas.fill_rect(r, t.bg);
        match self.stage {
            Stage::List => self.paint_list(cx, r),
            Stage::Intro(p) => self.paint_intro(cx, r, p),
            Stage::Trial(p, i) => self.paint_trial(cx, r, p, i),
            Stage::GlanceReady(p, i) => self.paint_glance(cx, r, p, i, false),
            Stage::GlanceShowing(p, i, _) => self.paint_glance(cx, r, p, i, true),
            Stage::Summary(p) => self.paint_summary(cx, r, p),
        }
        for (b, br, label) in self.buttons(r) {
            let primary = matches!(b, Button::Begin | Button::Next | Button::Show);
            let fill = if primary { t.accent } else { t.raised };
            cx.canvas.fill_round_rect(br, t.radius, fill);
            if !primary {
                cx.canvas.stroke_round_rect(br, t.radius, 2, t.outline);
            }
            let ink = if primary { t.on_accent } else { t.text };
            cx.text(FontId::Bold, t.size_body, br, Align::Center, ink, &label);
        }
    }

    fn targets(&self, r: Rect) -> Vec<Target> {
        let mut out: Vec<Target> = self
            .buttons(r)
            .into_iter()
            .enumerate()
            .map(|(i, (_, br, label))| Target::tap("button", i, label, br))
            .collect();
        if let Stage::Trial(..) = self.stage {
            // A tap anywhere is the trial's answer, hit or miss.
            out.push(Target::tap("area", 0, "the test's target", r));
        }
        out
    }

    fn touch(
        &mut self,
        finger: u64,
        phase: Touch,
        x: i32,
        y: i32,
        r: Rect,
    ) -> Option<mpfree_ui::EventKind> {
        let clock = (self.clock)();
        let now = match self.event_time.take() {
            Some(t) if t.abs_diff(clock) < 1_000_000 => t,
            _ => clock,
        };
        if phase == Touch::Down {
            let what = if let Some((b, _, _)) = self
                .buttons(r)
                .into_iter()
                .find(|(_, br, _)| br.contains(x, y))
            {
                Finger::Button(b)
            } else if matches!(self.stage, Stage::Trial(..)) {
                Finger::Trial
            } else {
                Finger::Ignored
            };
            self.fingers.retain(|(f, _)| *f != finger);
            self.fingers.push((finger, what));
        }
        let what = self
            .fingers
            .iter()
            .find(|(f, _)| *f == finger)
            .map(|(_, w)| *w)?;
        if matches!(phase, Touch::Up | Touch::Cancel) {
            self.fingers.retain(|(f, _)| *f != finger);
        }
        match what {
            Finger::Button(b) => {
                if phase == Touch::Up
                    && self
                        .buttons(r)
                        .iter()
                        .any(|(bb, br, _)| *bb == b && br.contains(x, y))
                {
                    self.press(b, r);
                }
            }
            Finger::Trial => {
                let ev = PointerEvent {
                    id: ContactId(finger),
                    phase: match phase {
                        Touch::Down => Phase::Down,
                        Touch::Move => Phase::Move,
                        Touch::Up => Phase::Up,
                        Touch::Cancel => Phase::Cancel,
                    },
                    x: x as f32,
                    y: y as f32,
                    time_us: now,
                };
                self.tapped(&ev);
            }
            Finger::Ignored => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    const SCREEN: Rect = Rect::new(0, 0, 1280, 800);

    fn page() -> (TapTestView, Arc<AtomicU64>) {
        let t = Arc::new(AtomicU64::new(1_000_000));
        let c = t.clone();
        let mut p = TapTestView::with_clock(Box::new(move || c.load(Ordering::SeqCst)));
        p.set_seed(11);
        p.reset();
        (p, t)
    }

    fn tap_button(p: &mut TapTestView, b: Button, finger: u64) {
        let (_, r, _) = p
            .buttons(SCREEN)
            .into_iter()
            .find(|(bb, _, _)| *bb == b)
            .unwrap_or_else(|| panic!("{b:?} shown in {:?}", p.stage));
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        p.touch(finger, Touch::Down, x, y, SCREEN);
        p.touch(finger, Touch::Up, x, y, SCREEN);
    }

    /// Tap the shown trial's target (or `dx` px right of its middle).
    fn tap_trial(p: &mut TapTestView, t: &AtomicU64, finger: u64, dx: i32) {
        let Stage::Trial(_, i) = p.stage else {
            panic!("no trial shown: {:?}", p.stage);
        };
        let (x, y) = p.trials[i].aim();
        t.fetch_add(400_000, Ordering::SeqCst);
        p.touch(finger, Touch::Down, x + dx, y, SCREEN);
        t.fetch_add(80_000, Ordering::SeqCst);
        p.touch(finger, Touch::Up, x + dx, y, SCREEN);
    }

    #[test]
    fn a_part_runs_from_the_list_to_its_result_and_logs_every_tap() {
        let (mut p, t) = page();
        assert_eq!(
            p.take_lines(),
            vec!["touch-tap-open: parts=5 px_per_mm=8.49"]
        );
        tap_button(&mut p, Button::Part(1), 1);
        assert_eq!(p.stage, Stage::Intro(1));
        tap_button(&mut p, Button::Begin, 2);
        assert_eq!(p.stage, Stage::Trial(1, 0));
        assert_eq!(
            p.take_lines(),
            vec!["touch-tap-start: part=sizes trials=72 seed=11 screen=1280x800"]
        );
        for k in 0..72 {
            tap_trial(&mut p, &t, 10 + k, 0);
        }
        assert_eq!(p.stage, Stage::Summary(1));
        let lines = p.take_lines();
        assert_eq!(lines.len(), 73);
        assert!(
            lines[0].starts_with("touch-tap: part=sizes trial=1 "),
            "{}",
            lines[0]
        );
        assert!(lines[0].contains(" to_ms=400 held_ms=80 press=target lift=target "));
        assert!(
            lines[72].starts_with("touch-tap-part: part=sizes done=72/72 target=72 "),
            "{}",
            lines[72]
        );
        // Next goes to the first part still to do after it.
        tap_button(&mut p, Button::Next, 3);
        assert_eq!(p.stage, Stage::Intro(2));
        tap_button(&mut p, Button::List, 4);
        assert_eq!(p.stage, Stage::List);
        assert_eq!(
            p.buttons(SCREEN)
                .iter()
                .find(|(b, _, _)| *b == Button::Part(1))
                .map(|(_, _, l)| l.as_str()),
            Some("Redo")
        );
    }

    #[test]
    fn a_miss_counts_and_the_next_target_comes_at_once() {
        let (mut p, t) = page();
        tap_button(&mut p, Button::Part(0), 1);
        tap_button(&mut p, Button::Begin, 2);
        p.take_lines();
        // 60 px right of the cross: outside its 44 px square.
        tap_trial(&mut p, &t, 5, 60);
        assert_eq!(p.stage, Stage::Trial(0, 1));
        let line = p.take_lines().remove(0);
        assert!(line.contains(" press=miss lift=miss "), "{line}");
        // A finger that went down on a button, or before the trial, is not a tap.
        assert_eq!(p.taps.len(), 1);
    }

    #[test]
    fn the_glance_part_shows_its_status_for_half_a_second_then_asks() {
        let (mut p, t) = page();
        tap_button(&mut p, Button::Part(3), 1);
        tap_button(&mut p, Button::Begin, 2);
        assert_eq!(p.stage, Stage::GlanceReady(3, 0));
        tap_button(&mut p, Button::Show, 3);
        assert!(matches!(p.stage, Stage::GlanceShowing(3, 0, _)));
        // Ticked while it shows, but not redrawn: nothing on it moves.
        assert!(TouchPage::waiting(&p));
        assert!(!p.animating());
        // A tap while it shows does nothing.
        p.touch(4, Touch::Down, 640, 400, SCREEN);
        p.touch(4, Touch::Up, 640, 400, SCREEN);
        assert!(p.taps.is_empty());
        t.fetch_add(300_000, Ordering::SeqCst);
        assert!(!p.tick());
        t.fetch_add(250_000, Ordering::SeqCst);
        assert!(p.tick());
        assert_eq!(p.stage, Stage::Trial(3, 0));
        tap_trial(&mut p, &t, 5, 0);
        assert_eq!(p.stage, Stage::GlanceReady(3, 1));
        let lines = p.take_lines();
        let tap = lines.iter().find(|l| l.starts_with("touch-tap: ")).unwrap();
        let shown = p.trials[0].word().unwrap();
        assert!(
            tap.ends_with(&format!(" shown={shown} picked={shown}")),
            "{tap}"
        );
    }

    #[test]
    fn leaving_part_way_keeps_what_was_done_and_says_so() {
        let (mut p, t) = page();
        tap_button(&mut p, Button::Part(2), 1);
        tap_button(&mut p, Button::Begin, 2);
        for k in 0..5 {
            tap_trial(&mut p, &t, 10 + k, 0);
        }
        p.take_lines();
        p.leave();
        assert!(p.wants_exit());
        let lines = p.take_lines();
        assert!(
            lines[0].starts_with("touch-tap-part: part=neighbours done=5/40 "),
            "{lines:?}"
        );
        assert_eq!(lines.last().unwrap(), "touch-tap-exit");
        p.leave();
        assert!(p.take_lines().is_empty());
        // Opened again: the list, with the part stopped where it was.
        p.reset();
        assert_eq!(p.stage, Stage::List);
        assert!(!p.wants_exit());
        let s = p.results[2].as_ref().unwrap();
        assert_eq!((s.taps, s.planned), (5, 40));
        // Leaving from the list logs no part.
        p.take_lines();
        p.leave();
        assert_eq!(p.take_lines(), vec!["touch-tap-exit"]);
    }

    #[test]
    fn no_buttons_show_while_a_target_does_and_buttons_meet_normal() {
        let (mut p, t) = page();
        for b in p.buttons(SCREEN) {
            assert!(b.1.h >= 64 && b.1.w >= 64, "{b:?}");
        }
        tap_button(&mut p, Button::Part(0), 1);
        for b in p.buttons(SCREEN) {
            assert!(b.1.h >= 64, "{b:?}");
        }
        tap_button(&mut p, Button::Begin, 2);
        assert!(p.buttons(SCREEN).is_empty());
        let targets = p.targets(SCREEN);
        assert_eq!(targets.len(), 1);
        assert_eq!((targets[0].id, targets[0].rect), ("area", SCREEN));
        tap_trial(&mut p, &t, 3, 0);
        assert!(p.buttons(SCREEN).is_empty());
    }

    #[test]
    fn every_stage_draws() {
        let (mut p, t) = page();
        let mut canvas = mpfree_ui::SoftCanvas::new(1280, 800);
        let mut fonts = mpfree_ui::Fonts::embedded();
        let theme = mpfree_ui::Theme::dark();
        let mut draw = |p: &TapTestView| {
            let mut cx = PaintCx {
                canvas: &mut canvas,
                theme: &theme,
                fonts: &mut fonts,
            };
            p.paint(&mut cx, SCREEN);
        };
        for part in 0..PARTS.len() {
            draw(&p);
            tap_button(&mut p, Button::Part(part), 1);
            draw(&p);
            tap_button(&mut p, Button::Begin, 2);
            for k in 0..taptest::trials(PARTS[part].kind) as u64 {
                draw(&p);
                if let Stage::GlanceReady(..) = p.stage {
                    tap_button(&mut p, Button::Show, 3);
                    draw(&p);
                    t.fetch_add(600_000, Ordering::SeqCst);
                    p.tick();
                    draw(&p);
                }
                tap_trial(&mut p, &t, 10 + k, 0);
            }
            assert_eq!(p.stage, Stage::Summary(part));
            draw(&p);
            tap_button(&mut p, Button::List, 4);
        }
        assert!(p
            .results
            .iter()
            .all(|r| r.as_ref().is_some_and(|s| s.done())));
    }
}
