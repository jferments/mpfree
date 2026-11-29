//! A5: the tap test (the touch design set's tab 8). Owner-paced parts that
//! measure where taps really land on targets of the touch classes' sizes,
//! how often the button beside a target is hit at each gap, how far a
//! finger moves before it lifts, and whether a status can be read at a
//! glance. Nothing is timed: each part starts on Start and ends after its
//! taps, and every tap counts where it lands, hit or miss.
//!
//! This module is pure logic, like [`crate::touchlab`]. The app's Tap test
//! page shows each [`Trial`] of a part's [`plan`] in turn, feeds the
//! fingers to a [`TapRecorder`], judges each finished [`Tap`] with
//! [`judge`] and logs [`TapResult::journal_line`]; at the part's end (or
//! when the owner leaves) it logs [`PartSummary::journal_line`].
//!
//! Journal lines (one per line, plain ASCII, `key=value` separated by single
//! spaces, never containing spaces inside a value):
//!
//! - `touch-tap-open: parts=5 px_per_mm=8.49`
//! - `touch-tap-start: part=sizes trials=72 seed=1234 screen=1280x800`
//! - `touch-tap: part=sizes trial=7 layout=isolated w=64 h=64 gap=0 dir=- aim=412,380 down=415,377 up=416,378 moved=2.2 to_ms=640 held_ms=88 press=target lift=target region=m extra=0`
//!   (`press` and `lift` are `target`, `neighbour` or `miss`, and `lift` is
//!   `cancel` when the reader cancelled the finger; a glance answer adds
//!   `shown=` and `picked=`)
//! - `touch-tap-part: part=sizes done=72/72 target=70 neighbour=0 miss=2 lifted_off=0 moved_p50=1.8 moved_p95=6.0 moved_max=11.2 held_p50_ms=92 to_p50_ms=710 dx=0.4 dy=2.1 sd_x=3.2 sd_y=3.9 by=44x44:7:0:8,…`
//!   (`by` is `key:on target:on the neighbour:taps` per size, gap or
//!   screen region)
//! - `touch-tap-exit`
//!
//! [`crate::touchlab::parse_line`] reads any of them back into key/value
//! pairs; the workstation's `tools/touch/fit.py` turns the `touch-tap:` lines
//! into the touch model's numbers.

use crate::mt::{ContactId, Phase};
use crate::pointer::PointerEvent;

/// Logical pixels to the millimetre on the MPC One's 7-inch 1280 x 800
/// panel (the layout spec's 1a).
pub const PX_PER_MM: f32 = 8.49;

/// The squares of the touch classes, Dense to Critical (layout spec 1a).
pub const SQUARES: [i32; 5] = [44, 48, 64, 76, 85];

/// Today's controls' shapes and the proposed ones, as rectangles (the
/// second review, 25 Nov): w x h.
pub const RECTS: [(i32, i32); 8] = [
    (18, 17),
    (44, 36),
    (48, 44),
    (91, 47),
    (92, 64),
    (92, 85),
    (104, 104),
    (196, 44),
];

/// The neighbours part's dead gaps between two buttons, px.
pub const GAPS: [i32; 4] = [0, 8, 12, 24];

/// What the glance part shows, one at a time; also its answers, in this
/// order.
pub const STATUSES: [&str; 4] = ["Recording", "Overdub", "Cued", "Muted"];

/// A rectangle in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Spot {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Spot {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Spot {
        Spot { x, y, w, h }
    }

    /// The `w` x `h` spot centred on (`cx`, `cy`).
    pub fn centred(cx: i32, cy: i32, w: i32, h: i32) -> Spot {
        Spot::new(cx - w / 2, cy - h / 2, w, h)
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x as f32
            && x < self.right() as f32
            && y >= self.y as f32
            && y < self.bottom() as f32
    }

    pub fn centre(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    /// True if the two share any pixel.
    pub fn overlaps(&self, o: &Spot) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// The parts, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// Crosses at 9 places, 10 taps each: each place's offset and spread.
    Land,
    /// Targets of each size, one at a time in random places.
    Sizes,
    /// The lit one of two buttons, at each gap, and MUTE beside SOLO.
    Neighbours,
    /// A status shown for half a second, then which one it was.
    Glance,
    /// The sizes' squares again while the other hand turns a Q-Link
    /// (optional).
    Eyes,
}

/// A part as the page shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    /// Stable: the journal lines and the workstation script use it.
    pub name: &'static str,
    pub title: &'static str,
    /// What you do, on the part's first screen.
    pub instruction: &'static str,
    /// What it finds out, on the list of parts.
    pub gives: &'static str,
    pub optional: bool,
}

pub const PARTS: [Part; 5] = [
    Part {
        kind: PartKind::Land,
        name: "land",
        title: "Where taps land",
        instruction: "Stand as you play. Tap the middle of each cross as it appears: 9 places, 10 times each.",
        gives: "How far from your aim a tap lands, in each part of the screen",
        optional: false,
    },
    Part {
        kind: PartKind::Sizes,
        name: "sizes",
        title: "Sizes",
        instruction: "Tap each target as it appears, as quickly as feels natural. Some are very small: tap them anyway.",
        gives: "How often each size is hit, from 18 px to 104 px",
        optional: false,
    },
    Part {
        kind: PartKind::Neighbours,
        name: "neighbours",
        title: "Neighbours",
        instruction: "Tap the lit one of the two, as quickly as feels natural.",
        gives: "How often the button beside it is hit, at each gap",
        optional: false,
    },
    Part {
        kind: PartKind::Glance,
        name: "glance",
        title: "Glance",
        instruction: "Tap Show and look for a status. It shows for half a second; then tap what it said.",
        gives: "Whether a status can be read at a glance",
        optional: false,
    },
    Part {
        kind: PartKind::Eyes,
        name: "eyes",
        title: "Eyes elsewhere",
        instruction: "Keep turning a Q-Link with your other hand, looking at it, and tap each target as it appears.",
        gives: "How much sizes matter when you aren't looking straight at them",
        optional: true,
    },
];

pub fn part(kind: PartKind) -> &'static Part {
    PARTS
        .iter()
        .find(|p| p.kind == kind)
        .expect("every kind has a part")
}

/// How a trial's buttons are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// A cross to aim at.
    Cross,
    /// One target alone.
    Isolated,
    /// Two buttons with no gap.
    Dense,
    /// Two buttons with a dead gap.
    Gapped,
    /// MUTE beside SOLO: two buttons that mean different things.
    Competing,
    /// The glance part's four answers.
    Glance,
}

impl Layout {
    pub fn name(self) -> &'static str {
        match self {
            Layout::Cross => "cross",
            Layout::Isolated => "isolated",
            Layout::Dense => "dense",
            Layout::Gapped => "gapped",
            Layout::Competing => "competing",
            Layout::Glance => "glance",
        }
    }
}

/// One thing to tap.
#[derive(Clone, Debug, PartialEq)]
pub struct Trial {
    pub layout: Layout,
    /// What to tap. A cross's is the 44 px square round its middle.
    pub target: Spot,
    /// The button beside it (neighbours), or the other answers (glance).
    pub others: Vec<Spot>,
    /// The dead gap between the target and the button beside it, px.
    pub gap: i32,
    /// The pair stands one above the other.
    pub vertical: bool,
    /// Words on the buttons: the target's first, then the others' in
    /// order (MUTE and SOLO; the glance answers). Empty: no words.
    pub words: Vec<&'static str>,
    /// Glance: the status to show, and where.
    pub status: Option<(&'static str, Spot)>,
}

impl Trial {
    fn single(layout: Layout, target: Spot) -> Trial {
        Trial {
            layout,
            target,
            others: Vec::new(),
            gap: 0,
            vertical: false,
            words: Vec::new(),
            status: None,
        }
    }

    /// Where the finger should go: the target's middle.
    pub fn aim(&self) -> (i32, i32) {
        self.target.centre()
    }

    /// Every spot it draws, the target first.
    pub fn spots(&self) -> Vec<Spot> {
        let mut v = vec![self.target];
        v.extend(self.others.iter().copied());
        v
    }

    /// The word on the target, if it has one.
    pub fn word(&self) -> Option<&'static str> {
        self.words.first().copied()
    }

    /// The size key the summary counts it under.
    fn key(&self, part: PartKind) -> String {
        match (part, self.layout) {
            (_, Layout::Competing) => format!(
                "mute-solo-{}x{}-gap{}",
                self.target.w, self.target.h, self.gap
            ),
            (_, Layout::Dense | Layout::Gapped) => format!("gap{}", self.gap),
            (PartKind::Sizes | PartKind::Eyes, _) => {
                format!("{}x{}", self.target.w, self.target.h)
            }
            _ => String::new(),
        }
    }
}

/// A small, steady random source (xorshift64*): the same seed lays out the
/// same trials, so a run can be drawn again from its journal's seed.
#[derive(Clone, Debug)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice((seed ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A whole number from 0 to `n - 1` (0 when `n` is 0 or less).
    pub fn below(&mut self, n: i32) -> i32 {
        if n <= 0 {
            return 0;
        }
        ((self.next() >> 33) % n as u64) as i32
    }

    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i as i32 + 1) as usize;
            v.swap(i, j);
        }
    }
}

/// How far in from the screen's edges a random target may sit, px.
const EDGE: i32 = 24;
/// How far in from the screen's edges the crosses sit, px: half of a 96 px
/// control.
const CROSS_IN: i32 = 48;

/// A `w` x `h` spot at a random place on the screen.
fn anywhere(d: &mut Dice, screen: Spot, w: i32, h: i32) -> Spot {
    let x = screen.x + EDGE + d.below(screen.w - 2 * EDGE - w + 1);
    let y = screen.y + EDGE + d.below(screen.h - 2 * EDGE - h + 1);
    Spot::new(x, y, w, h)
}

/// The nine places the crosses stand: corners, edges and the middle.
pub fn cross_places(screen: Spot) -> [(i32, i32); 9] {
    let xs = [
        screen.x + CROSS_IN,
        screen.x + screen.w / 2,
        screen.right() - CROSS_IN,
    ];
    let ys = [
        screen.y + CROSS_IN,
        screen.y + screen.h / 2,
        screen.bottom() - CROSS_IN,
    ];
    let mut out = [(0, 0); 9];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (xs[i % 3], ys[i / 3]);
    }
    out
}

/// Two buttons of `w` x `h` with `gap` between them, at a random place;
/// the first is the left (or top) one.
fn pair(d: &mut Dice, screen: Spot, w: i32, h: i32, gap: i32, vertical: bool) -> (Spot, Spot) {
    let (pw, ph) = if vertical {
        (w, 2 * h + gap)
    } else {
        (2 * w + gap, h)
    };
    let whole = anywhere(d, screen, pw, ph);
    let first = Spot::new(whole.x, whole.y, w, h);
    let second = if vertical {
        Spot::new(whole.x, whole.y + h + gap, w, h)
    } else {
        Spot::new(whole.x + w + gap, whole.y, w, h)
    };
    (first, second)
}

/// A part's trials on `screen`, in the order they are shown.
pub fn plan(kind: PartKind, screen: Spot, seed: u64) -> Vec<Trial> {
    let mut d = Dice::new(seed);
    let mut v = Vec::new();
    match kind {
        PartKind::Land => {
            for _ in 0..10 {
                for (x, y) in cross_places(screen) {
                    v.push(Trial::single(Layout::Cross, Spot::centred(x, y, 44, 44)));
                }
            }
            d.shuffle(&mut v);
        }
        PartKind::Sizes | PartKind::Eyes => {
            let mut shapes: Vec<(i32, i32)> = Vec::new();
            for s in SQUARES {
                shapes.extend(std::iter::repeat_n((s, s), 8));
            }
            if kind == PartKind::Sizes {
                for r in RECTS {
                    shapes.extend(std::iter::repeat_n(r, 4));
                }
            }
            d.shuffle(&mut shapes);
            for (w, h) in shapes {
                v.push(Trial::single(
                    Layout::Isolated,
                    anywhere(&mut d, screen, w, h),
                ));
            }
        }
        PartKind::Neighbours => {
            for gap in GAPS {
                for i in 0..8 {
                    let vertical = i % 2 == 1;
                    let (a, b) = pair(&mut d, screen, 64, 64, gap, vertical);
                    let (target, other) = if d.below(2) == 0 { (a, b) } else { (b, a) };
                    v.push(Trial {
                        layout: if gap == 0 {
                            Layout::Dense
                        } else {
                            Layout::Gapped
                        },
                        target,
                        others: vec![other],
                        gap,
                        vertical,
                        words: Vec::new(),
                        status: None,
                    });
                }
            }
            // MUTE beside SOLO: as Play's loop row has them today (44 x 36,
            // 6 px apart), and at the spec's Normal size and confusable gap.
            for (w, h, gap) in [(44, 36, 6), (64, 64, 12)] {
                for _ in 0..4 {
                    let (mute, solo) = pair(&mut d, screen, w, h, gap, false);
                    let (target, other, words) = if d.below(2) == 0 {
                        (mute, solo, vec!["MUTE", "SOLO"])
                    } else {
                        (solo, mute, vec!["SOLO", "MUTE"])
                    };
                    v.push(Trial {
                        layout: Layout::Competing,
                        target,
                        others: vec![other],
                        gap,
                        vertical: false,
                        words,
                        status: None,
                    });
                }
            }
            d.shuffle(&mut v);
        }
        PartKind::Glance => {
            // The answers in a row across the middle, always in the same
            // order; the status shows at the top bar's right (where the
            // app's status chip is), the middle, or the bottom left.
            let (bw, bh, gap) = (196, 64, 24);
            let total = 4 * bw + 3 * gap;
            let x0 = screen.x + (screen.w - total) / 2;
            let y = screen.y + screen.h / 2 - bh / 2;
            let answers: Vec<Spot> = (0..4)
                .map(|i| Spot::new(x0 + i * (bw + gap), y, bw, bh))
                .collect();
            let places = [
                Spot::new(screen.right() - 236, screen.y + 8, 220, 44),
                Spot::centred(screen.x + screen.w / 2, screen.y + screen.h / 2, 220, 44),
                Spot::new(screen.x + 16, screen.bottom() - 52, 220, 44),
            ];
            for i in 0..6 {
                let shown = d.below(4) as usize;
                let others = (0..4).filter(|&k| k != shown).collect::<Vec<_>>();
                let mut words = vec![STATUSES[shown]];
                words.extend(others.iter().map(|&k| STATUSES[k]));
                v.push(Trial {
                    layout: Layout::Glance,
                    target: answers[shown],
                    others: others.iter().map(|&k| answers[k]).collect(),
                    gap,
                    vertical: false,
                    words,
                    status: Some((STATUSES[shown], places[i % 3])),
                });
            }
        }
    }
    v
}

/// How many trials a part has.
pub fn trials(kind: PartKind) -> usize {
    match kind {
        PartKind::Land => 90,
        PartKind::Sizes => SQUARES.len() * 8 + RECTS.len() * 4,
        PartKind::Neighbours => GAPS.len() * 8 + 8,
        PartKind::Glance => 6,
        PartKind::Eyes => SQUARES.len() * 8,
    }
}

/// One finger's tap, from its press to its lift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tap {
    pub down: (f32, f32),
    pub up: (f32, f32),
    /// The furthest it moved from where it pressed, px.
    pub moved: f32,
    /// From the trial shown to the press.
    pub to_us: u64,
    /// From the press to the lift.
    pub held_us: u64,
    /// The reader cancelled the finger instead of lifting it.
    pub cancelled: bool,
    /// Other fingers that pressed during the trial (not counted).
    pub extra: u32,
}

/// One trial's finger: the first to press counts, until it lifts.
#[derive(Clone, Debug, Default)]
pub struct TapRecorder {
    shown_us: u64,
    finger: Option<ContactId>,
    down: (f32, f32, u64),
    moved: f32,
    extra: u32,
}

impl TapRecorder {
    /// A trial shown at `shown_us` (the event clock).
    pub fn new(shown_us: u64) -> TapRecorder {
        TapRecorder {
            shown_us,
            ..TapRecorder::default()
        }
    }

    /// True while the counted finger is down.
    pub fn pressed(&self) -> bool {
        self.finger.is_some()
    }

    /// Feed a finger event; the tap once the counted finger lifts.
    pub fn pointer(&mut self, ev: &PointerEvent) -> Option<Tap> {
        match ev.phase {
            Phase::Down => {
                if self.finger.is_some() {
                    self.extra += 1;
                } else {
                    self.finger = Some(ev.id);
                    self.down = (ev.x, ev.y, ev.time_us);
                    self.moved = 0.0;
                }
                None
            }
            Phase::Move => {
                if self.finger == Some(ev.id) {
                    let d = (ev.x - self.down.0).hypot(ev.y - self.down.1);
                    self.moved = self.moved.max(d);
                }
                None
            }
            Phase::Up | Phase::Cancel => {
                if self.finger != Some(ev.id) {
                    return None;
                }
                self.finger = None;
                let d = (ev.x - self.down.0).hypot(ev.y - self.down.1);
                Some(Tap {
                    down: (self.down.0, self.down.1),
                    up: (ev.x, ev.y),
                    moved: self.moved.max(d),
                    to_us: self.down.2.saturating_sub(self.shown_us),
                    held_us: ev.time_us.saturating_sub(self.down.2),
                    cancelled: ev.phase == Phase::Cancel,
                    extra: self.extra,
                })
            }
        }
    }
}

/// Where a press or a lift landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    Target,
    /// The button beside it, or another answer.
    Neighbour,
    Miss,
    /// The reader cancelled the finger (a lift only).
    Cancel,
}

impl On {
    pub fn name(self) -> &'static str {
        match self {
            On::Target => "target",
            On::Neighbour => "neighbour",
            On::Miss => "miss",
            On::Cancel => "cancel",
        }
    }
}

/// Which of the trial's buttons (`x`, `y`) is on, and the index among
/// `others` if it is one of them.
fn landed(trial: &Trial, x: f32, y: f32) -> (On, Option<usize>) {
    if trial.target.contains(x, y) {
        return (On::Target, None);
    }
    match trial.others.iter().position(|o| o.contains(x, y)) {
        Some(i) => (On::Neighbour, Some(i)),
        None => (On::Miss, None),
    }
}

/// The screen region a point is in, of nine: `tl`, `t`, `tr`, `l`, `m`,
/// `r`, `bl`, `b`, `br`.
pub fn region(screen: Spot, x: i32, y: i32) -> &'static str {
    const NAMES: [&str; 9] = ["tl", "t", "tr", "l", "m", "r", "bl", "b", "br"];
    let col = ((x - screen.x) * 3 / screen.w.max(1)).clamp(0, 2);
    let row = ((y - screen.y) * 3 / screen.h.max(1)).clamp(0, 2);
    NAMES[(row * 3 + col) as usize]
}

/// A judged tap.
#[derive(Clone, Debug, PartialEq)]
pub struct TapResult {
    pub part: PartKind,
    /// The trial's number in the part, from 1.
    pub trial: usize,
    pub layout: Layout,
    pub w: i32,
    pub h: i32,
    pub gap: i32,
    pub vertical: bool,
    pub aim: (i32, i32),
    pub tap: Tap,
    pub press: On,
    pub lift: On,
    pub region: &'static str,
    /// The size, gap or region the part's summary counts it under.
    pub key: String,
    /// Glance: what was shown, and the answer pressed (None: none was).
    pub shown: Option<&'static str>,
    pub picked: Option<&'static str>,
}

/// Judge trial `index` (from 0) of `part` from its tap.
pub fn judge(part: PartKind, index: usize, trial: &Trial, tap: Tap, screen: Spot) -> TapResult {
    let (press, which) = landed(trial, tap.down.0, tap.down.1);
    let lift = if tap.cancelled {
        On::Cancel
    } else {
        landed(trial, tap.up.0, tap.up.1).0
    };
    let aim = trial.aim();
    let reg = region(screen, aim.0, aim.1);
    let picked = match (trial.layout, press, which) {
        (Layout::Glance, On::Target, _) => trial.word(),
        (Layout::Glance, On::Neighbour, Some(i)) => trial.words.get(i + 1).copied(),
        _ => None,
    };
    TapResult {
        part,
        trial: index + 1,
        layout: trial.layout,
        w: trial.target.w,
        h: trial.target.h,
        gap: trial.gap,
        vertical: trial.vertical,
        aim,
        tap,
        press,
        lift,
        region: reg,
        key: match part {
            PartKind::Land => reg.to_string(),
            _ => trial.key(part),
        },
        shown: trial.status.map(|(s, _)| s),
        picked,
    }
}

impl TapResult {
    pub fn journal_line(&self) -> String {
        let t = &self.tap;
        let dir = match self.layout {
            Layout::Dense | Layout::Gapped | Layout::Competing if self.vertical => "v",
            Layout::Dense | Layout::Gapped | Layout::Competing => "h",
            _ => "-",
        };
        let mut line = format!(
            "touch-tap: part={} trial={} layout={} w={} h={} gap={} dir={dir} aim={},{} down={:.0},{:.0} up={:.0},{:.0} moved={:.1} to_ms={} held_ms={} press={} lift={} region={} extra={}",
            part(self.part).name,
            self.trial,
            self.layout.name(),
            self.w,
            self.h,
            self.gap,
            self.aim.0,
            self.aim.1,
            t.down.0,
            t.down.1,
            t.up.0,
            t.up.1,
            t.moved,
            t.to_us / 1000,
            t.held_us / 1000,
            self.press.name(),
            self.lift.name(),
            self.region,
            t.extra,
        );
        if let Some(shown) = self.shown {
            line.push_str(&format!(
                " shown={shown} picked={}",
                self.picked.unwrap_or("none")
            ));
        }
        line
    }
}

/// Counts under one size, gap or region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    pub key: String,
    pub target: usize,
    pub neighbour: usize,
    pub taps: usize,
}

/// A part's taps, summed up.
#[derive(Clone, Debug, PartialEq)]
pub struct PartSummary {
    pub part: PartKind,
    pub planned: usize,
    pub taps: usize,
    pub on_target: usize,
    pub on_neighbour: usize,
    pub missed: usize,
    /// Pressed on the target, lifted off it.
    pub lifted_off: usize,
    /// How far fingers moved before they lifted, px.
    pub moved_p50: f32,
    pub moved_p95: f32,
    pub moved_max: f32,
    pub held_p50_ms: u64,
    pub to_p50_ms: u64,
    /// The presses' mean offset from the aim (right and down are +), px.
    pub dx: f32,
    pub dy: f32,
    /// Their spread about that offset (standard deviation), px.
    pub sd_x: f32,
    pub sd_y: f32,
    /// By size, gap or screen region, in a steady order.
    pub by: Vec<Count>,
}

fn percentile(sorted: &[f32], q: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() - 1) as f32 * q).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn mean_sd(v: &[f32]) -> (f32, f32) {
    if v.is_empty() {
        return (0.0, 0.0);
    }
    let n = v.len() as f32;
    let mean = v.iter().sum::<f32>() / n;
    let var = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n;
    (mean, var.sqrt())
}

/// The order `by` lists keys in: regions as read, sizes by area, gaps by
/// width, then MUTE beside SOLO.
fn key_order(k: &str) -> (u8, i64) {
    const REGIONS: [&str; 9] = ["tl", "t", "tr", "l", "m", "r", "bl", "b", "br"];
    if let Some(i) = REGIONS.iter().position(|r| *r == k) {
        return (0, i as i64);
    }
    if let Some(g) = k.strip_prefix("gap") {
        return (2, g.parse().unwrap_or(0));
    }
    if k.starts_with("mute-solo-") {
        let wh = k
            .trim_start_matches("mute-solo-")
            .split('-')
            .next()
            .unwrap_or("");
        return (3, area(wh));
    }
    (1, area(k))
}

fn area(wh: &str) -> i64 {
    let mut it = wh.split('x').map(|n| n.parse::<i64>().unwrap_or(0));
    let (w, h) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
    w * h * 1000 + w
}

impl PartSummary {
    pub fn of(part: PartKind, planned: usize, taps: &[TapResult]) -> PartSummary {
        let count = |on: On| taps.iter().filter(|t| t.press == on).count();
        let mut moved: Vec<f32> = taps.iter().map(|t| t.tap.moved).collect();
        moved.sort_by(f32::total_cmp);
        let mut held: Vec<f32> = taps.iter().map(|t| t.tap.held_us as f32).collect();
        held.sort_by(f32::total_cmp);
        let mut to: Vec<f32> = taps.iter().map(|t| t.tap.to_us as f32).collect();
        to.sort_by(f32::total_cmp);
        let dxs: Vec<f32> = taps.iter().map(|t| t.tap.down.0 - t.aim.0 as f32).collect();
        let dys: Vec<f32> = taps.iter().map(|t| t.tap.down.1 - t.aim.1 as f32).collect();
        let (dx, sd_x) = mean_sd(&dxs);
        let (dy, sd_y) = mean_sd(&dys);
        let mut by: Vec<Count> = Vec::new();
        for t in taps.iter().filter(|t| !t.key.is_empty()) {
            let c = match by.iter_mut().position(|c| c.key == t.key) {
                Some(i) => &mut by[i],
                None => {
                    by.push(Count {
                        key: t.key.clone(),
                        target: 0,
                        neighbour: 0,
                        taps: 0,
                    });
                    by.last_mut().expect("just pushed")
                }
            };
            c.taps += 1;
            match t.press {
                On::Target => c.target += 1,
                On::Neighbour => c.neighbour += 1,
                _ => {}
            }
        }
        by.sort_by_key(|c| key_order(&c.key));
        PartSummary {
            part,
            planned,
            taps: taps.len(),
            on_target: count(On::Target),
            on_neighbour: count(On::Neighbour),
            missed: count(On::Miss),
            lifted_off: taps
                .iter()
                .filter(|t| t.press == On::Target && t.lift != On::Target)
                .count(),
            moved_p50: percentile(&moved, 0.5),
            moved_p95: percentile(&moved, 0.95),
            moved_max: moved.last().copied().unwrap_or(0.0),
            held_p50_ms: (percentile(&held, 0.5) / 1000.0) as u64,
            to_p50_ms: (percentile(&to, 0.5) / 1000.0) as u64,
            dx,
            dy,
            sd_x,
            sd_y,
            by,
        }
    }

    /// Every planned tap was made.
    pub fn done(&self) -> bool {
        self.taps >= self.planned
    }

    pub fn journal_line(&self) -> String {
        let by = self
            .by
            .iter()
            .map(|c| format!("{}:{}:{}:{}", c.key, c.target, c.neighbour, c.taps))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "touch-tap-part: part={} done={}/{} target={} neighbour={} miss={} lifted_off={} moved_p50={:.1} moved_p95={:.1} moved_max={:.1} held_p50_ms={} to_p50_ms={} dx={:.1} dy={:.1} sd_x={:.1} sd_y={:.1} by={}",
            part(self.part).name,
            self.taps,
            self.planned,
            self.on_target,
            self.on_neighbour,
            self.missed,
            self.lifted_off,
            self.moved_p50,
            self.moved_p95,
            self.moved_max,
            self.held_p50_ms,
            self.to_p50_ms,
            self.dx,
            self.dy,
            self.sd_x,
            self.sd_y,
            if by.is_empty() { "-" } else { &by },
        )
    }

    /// The part's result in plain words, a line each, for the page. Only
    /// where fingers landed and moved: times are in the journal line.
    pub fn sentences(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.taps == 0 {
            v.push("No taps yet.".to_string());
            return v;
        }
        if !self.done() {
            v.push(format!("Stopped after {} of {}.", self.taps, self.planned));
        }
        match self.part {
            PartKind::Land => {
                v.push(offset_words(self.dx, self.dy));
                let spread = ((self.sd_x * self.sd_x + self.sd_y * self.sd_y) / 2.0).sqrt();
                v.push(format!(
                    "Most land within {} of that, either way.",
                    px_mm(2.0 * spread)
                ));
                v.push(format!(
                    "A 44 px target at each cross was hit {} of {} times.",
                    self.on_target, self.taps
                ));
            }
            PartKind::Sizes | PartKind::Eyes => {
                v.push(format!("Hit {} of {}.", self.on_target, self.taps));
                let line = |pick: &dyn Fn(&Count) -> bool| {
                    self.by
                        .iter()
                        .filter(|c| pick(c))
                        .map(|c| format!("{} {}/{}", c.key.replace('x', " × "), c.target, c.taps))
                        .collect::<Vec<_>>()
                        .join(",  ")
                };
                let squares =
                    line(&|c: &Count| SQUARES.iter().any(|s| c.key == format!("{s}x{s}")));
                if !squares.is_empty() {
                    v.push(format!("Squares: {squares}"));
                }
                let rects =
                    line(&|c: &Count| RECTS.iter().any(|(w, h)| c.key == format!("{w}x{h}")));
                if !rects.is_empty() {
                    v.push(format!("Today's shapes: {rects}"));
                }
            }
            PartKind::Neighbours => {
                v.push(format!(
                    "The one beside it was hit {} times in {}, and neither {} times.",
                    self.on_neighbour, self.taps, self.missed
                ));
                let gaps = self
                    .by
                    .iter()
                    .filter(|c| c.key.starts_with("gap"))
                    .map(|c| {
                        let g = c.key.trim_start_matches("gap");
                        let name = if g == "0" {
                            "no gap".to_string()
                        } else {
                            format!("{g} px")
                        };
                        format!("{name} {}/{}", c.neighbour, c.taps)
                    })
                    .collect::<Vec<_>>()
                    .join(",  ");
                if !gaps.is_empty() {
                    v.push(format!("Beside it, by gap: {gaps}"));
                }
                let pairs = self
                    .by
                    .iter()
                    .filter(|c| c.key.starts_with("mute-solo-"))
                    .map(|c| {
                        let mut it = c.key.trim_start_matches("mute-solo-").split('-');
                        let wh = it.next().unwrap_or("").replace('x', " × ");
                        let gap = it.next().unwrap_or("").trim_start_matches("gap");
                        format!("{wh} {gap} px apart {}/{}", c.neighbour, c.taps)
                    })
                    .collect::<Vec<_>>()
                    .join(",  ");
                if !pairs.is_empty() {
                    v.push(format!("MUTE beside SOLO, the wrong one: {pairs}"));
                }
            }
            PartKind::Glance => {
                v.push(format!(
                    "Read right {} times of {}.",
                    self.on_target, self.taps
                ));
            }
        }
        v.push(format!(
            "Fingers moved up to {:.0} px before lifting; most under {:.0} px.",
            self.moved_max, self.moved_p95
        ));
        if self.lifted_off > 0 {
            v.push(format!(
                "{} pressed the target and lifted off it.",
                self.lifted_off
            ));
        }
        v
    }
}

/// Where taps land on average, in a sentence: "On average, taps land 4 px
/// (0.5 mm) below your aim and 2 px (0.2 mm) to its right."
fn offset_words(dx: f32, dy: f32) -> String {
    let side = if dx > 0.0 { "right" } else { "left" };
    let across = (dx.abs() >= 0.5).then(|| px_mm(dx.abs()));
    let down = (dy.abs() >= 0.5).then(|| {
        format!(
            "{} {} your aim",
            px_mm(dy.abs()),
            if dy > 0.0 { "below" } else { "above" }
        )
    });
    match (down, across) {
        (None, None) => "On average, taps land right on your aim.".to_string(),
        (Some(d), None) => format!("On average, taps land {d}."),
        (None, Some(a)) => format!("On average, taps land {a} to the {side} of your aim."),
        (Some(d), Some(a)) => format!("On average, taps land {d} and {a} to its {side}."),
    }
}

/// `px` as "12 px (1.4 mm)".
pub fn px_mm(px: f32) -> String {
    format!("{:.0} px ({:.1} mm)", px, px / PX_PER_MM)
}

/// The page's open line.
pub fn open_line() -> String {
    format!(
        "touch-tap-open: parts={} px_per_mm={PX_PER_MM}",
        PARTS.len()
    )
}

/// A part's start line.
pub fn start_line(kind: PartKind, trials: usize, seed: u64, screen: Spot) -> String {
    format!(
        "touch-tap-start: part={} trials={trials} seed={seed} screen={}x{}",
        part(kind).name,
        screen.w,
        screen.h
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Spot = Spot::new(0, 0, 1280, 800);

    fn ev(id: u64, phase: Phase, x: f32, y: f32, t: u64) -> PointerEvent {
        PointerEvent {
            id: ContactId(id),
            phase,
            x,
            y,
            time_us: t,
        }
    }

    /// A tap from (x, y) to (x2, y2), pressed at `t` and held 90 ms.
    fn tap_at(rec: &mut TapRecorder, x: f32, y: f32, x2: f32, y2: f32, t: u64) -> Tap {
        assert_eq!(rec.pointer(&ev(1, Phase::Down, x, y, t)), None);
        rec.pointer(&ev(
            1,
            Phase::Move,
            (x + x2) / 2.0,
            (y + y2) / 2.0,
            t + 40_000,
        ));
        rec.pointer(&ev(1, Phase::Up, x2, y2, t + 90_000))
            .expect("the lift ends the tap")
    }

    #[test]
    fn every_part_plans_its_trials_on_the_screen() {
        for p in PARTS {
            let v = plan(p.kind, SCREEN, 7);
            assert_eq!(v.len(), trials(p.kind), "{}", p.name);
            for t in &v {
                for s in t.spots() {
                    assert!(
                        s.x >= 0 && s.y >= 0 && s.right() <= 1280 && s.bottom() <= 800,
                        "{} {s:?}",
                        p.name
                    );
                }
                for o in &t.others {
                    assert!(!o.overlaps(&t.target), "{} {t:?}", p.name);
                }
            }
            // The same seed lays out the same trials; another seed doesn't.
            assert_eq!(plan(p.kind, SCREEN, 7), v);
            if p.kind != PartKind::Glance {
                assert_ne!(plan(p.kind, SCREEN, 8), v, "{}", p.name);
            }
        }
    }

    #[test]
    fn the_parts_cover_the_places_sizes_and_gaps_asked_for() {
        let land = plan(PartKind::Land, SCREEN, 1);
        for place in cross_places(SCREEN) {
            assert_eq!(land.iter().filter(|t| t.aim() == place).count(), 10);
        }
        assert_eq!(cross_places(SCREEN)[0], (48, 48));
        assert_eq!(cross_places(SCREEN)[8], (1232, 752));
        let sizes = plan(PartKind::Sizes, SCREEN, 1);
        for s in SQUARES {
            let n = sizes
                .iter()
                .filter(|t| (t.target.w, t.target.h) == (s, s))
                .count();
            assert_eq!(n, 8, "{s}");
        }
        for (w, h) in RECTS {
            let n = sizes
                .iter()
                .filter(|t| (t.target.w, t.target.h) == (w, h))
                .count();
            assert_eq!(n, 4, "{w}x{h}");
        }
        let n = plan(PartKind::Neighbours, SCREEN, 1);
        for g in GAPS {
            let pairs: Vec<_> = n
                .iter()
                .filter(|t| t.layout != Layout::Competing && t.gap == g)
                .collect();
            assert_eq!(pairs.len(), 8, "gap {g}");
            assert_eq!(pairs.iter().filter(|t| t.vertical).count(), 4);
            for t in pairs {
                let (a, b) = (t.target, t.others[0]);
                let between = if t.vertical {
                    (a.y.max(b.y)) - (a.bottom().min(b.bottom()))
                } else {
                    (a.x.max(b.x)) - (a.right().min(b.right()))
                };
                assert_eq!(between, g, "{t:?}");
            }
        }
        let competing: Vec<_> = n.iter().filter(|t| t.layout == Layout::Competing).collect();
        assert_eq!(competing.len(), 8);
        for t in competing {
            // MUTE always stands left of SOLO, as in the app.
            let mute = if t.word() == Some("MUTE") {
                t.target
            } else {
                t.others[0]
            };
            let solo = if t.word() == Some("SOLO") {
                t.target
            } else {
                t.others[0]
            };
            assert!(mute.x < solo.x, "{t:?}");
        }
        let glance = plan(PartKind::Glance, SCREEN, 1);
        for t in &glance {
            let (shown, _) = t.status.expect("a status to show");
            assert_eq!(t.word(), Some(shown));
            assert_eq!(t.others.len(), 3);
        }
    }

    #[test]
    fn the_first_finger_counts_and_its_wander_is_measured() {
        let mut rec = TapRecorder::new(1_000_000);
        rec.pointer(&ev(1, Phase::Down, 100.0, 100.0, 1_600_000));
        assert!(rec.pressed());
        // A second finger presses: not counted, but noted.
        rec.pointer(&ev(2, Phase::Down, 500.0, 500.0, 1_620_000));
        rec.pointer(&ev(1, Phase::Move, 106.0, 108.0, 1_640_000));
        rec.pointer(&ev(1, Phase::Move, 102.0, 101.0, 1_660_000));
        assert_eq!(
            rec.pointer(&ev(2, Phase::Up, 500.0, 500.0, 1_670_000)),
            None
        );
        let tap = rec
            .pointer(&ev(1, Phase::Up, 101.0, 100.0, 1_690_000))
            .expect("tap");
        assert_eq!(tap.down, (100.0, 100.0));
        assert_eq!(tap.up, (101.0, 100.0));
        assert_eq!(tap.moved, 10.0);
        assert_eq!(tap.to_us, 600_000);
        assert_eq!(tap.held_us, 90_000);
        assert_eq!(tap.extra, 1);
        assert!(!tap.cancelled && !rec.pressed());
        // A lift with no press: nothing.
        assert_eq!(rec.pointer(&ev(3, Phase::Up, 1.0, 1.0, 1_700_000)), None);
        // A cancelled finger still ends the trial, marked so.
        let mut rec = TapRecorder::new(0);
        rec.pointer(&ev(4, Phase::Down, 10.0, 10.0, 100));
        let tap = rec
            .pointer(&ev(4, Phase::Cancel, 10.0, 10.0, 200))
            .expect("tap");
        assert!(tap.cancelled);
    }

    #[test]
    fn a_tap_is_judged_by_where_it_pressed_and_lifted() {
        let t = Trial {
            layout: Layout::Gapped,
            target: Spot::new(100, 100, 64, 64),
            others: vec![Spot::new(176, 100, 64, 64)],
            gap: 12,
            vertical: false,
            words: Vec::new(),
            status: None,
        };
        let mut rec = TapRecorder::new(0);
        let r = judge(
            PartKind::Neighbours,
            0,
            &t,
            tap_at(&mut rec, 130.0, 130.0, 131.0, 132.0, 500_000),
            SCREEN,
        );
        assert_eq!((r.press, r.lift, r.trial), (On::Target, On::Target, 1));
        assert_eq!(r.key, "gap12");
        assert_eq!(r.region, "tl");
        // Pressed on the target, slid onto the neighbour before lifting.
        let r = judge(
            PartKind::Neighbours,
            1,
            &t,
            tap_at(&mut rec, 160.0, 130.0, 190.0, 130.0, 900_000),
            SCREEN,
        );
        assert_eq!((r.press, r.lift), (On::Target, On::Neighbour));
        // In the gap: a miss.
        let r = judge(
            PartKind::Neighbours,
            2,
            &t,
            tap_at(&mut rec, 170.0, 130.0, 170.0, 130.0, 1_300_000),
            SCREEN,
        );
        assert_eq!(r.press, On::Miss);
        let line = r.journal_line();
        assert!(
            line.starts_with("touch-tap: part=neighbours trial=3 layout=gapped w=64 h=64 gap=12 dir=h aim=132,132 down=170,130 up=170,130 moved=0.0 "),
            "{line}"
        );
        assert!(
            line.ends_with(" press=miss lift=miss region=tl extra=0"),
            "{line}"
        );
        let (tag, pairs) = crate::touchlab::parse_line(&line).expect("parses");
        assert_eq!(tag, "touch-tap");
        assert!(pairs.contains(&("held_ms", "90")));
        assert!(!line.contains("  "));
    }

    #[test]
    fn a_glance_answer_names_what_was_shown_and_what_was_picked() {
        let trials = plan(PartKind::Glance, SCREEN, 3);
        let t = &trials[0];
        let (shown, _) = t.status.unwrap();
        let wrong = t.others[0];
        let mut rec = TapRecorder::new(0);
        let (cx, cy) = wrong.centre();
        let r = judge(
            PartKind::Glance,
            0,
            t,
            tap_at(&mut rec, cx as f32, cy as f32, cx as f32, cy as f32, 10),
            SCREEN,
        );
        assert_eq!(r.press, On::Neighbour);
        assert_eq!(r.shown, Some(shown));
        assert_eq!(r.picked, Some(t.words[1]));
        assert!(
            r.journal_line()
                .ends_with(&format!(" shown={shown} picked={}", t.words[1])),
            "{}",
            r.journal_line()
        );
    }

    #[test]
    fn a_part_sums_up_by_size_and_in_words() {
        let trials = plan(PartKind::Sizes, SCREEN, 5);
        let mut rec = TapRecorder::new(0);
        let mut taps = Vec::new();
        for (i, t) in trials.iter().enumerate() {
            // Every target's middle, 3 px right and 2 px down, except the
            // 18 x 17s, pressed 20 px left of them.
            let (cx, cy) = t.aim();
            let (x, y) = if t.target.w == 18 {
                (cx as f32 - 20.0, cy as f32)
            } else {
                (cx as f32 + 3.0, cy as f32 + 2.0)
            };
            let tap = tap_at(&mut rec, x, y, x, y, i as u64 * 1_000_000);
            taps.push(judge(PartKind::Sizes, i, t, tap, SCREEN));
        }
        let s = PartSummary::of(PartKind::Sizes, trials.len(), &taps);
        assert!(s.done());
        assert_eq!((s.taps, s.on_target, s.missed), (72, 68, 4));
        assert_eq!(s.by.len(), 13);
        assert_eq!(s.by[0].key, "18x17");
        assert_eq!((s.by[0].target, s.by[0].taps), (0, 4));
        assert_eq!(s.by.last().unwrap().key, "104x104");
        assert_eq!(s.held_p50_ms, 90);
        let line = s.journal_line();
        assert!(
            line.starts_with(
                "touch-tap-part: part=sizes done=72/72 target=68 neighbour=0 miss=4 lifted_off=0 "
            ),
            "{line}"
        );
        assert!(line.contains(" by=18x17:0:0:4,44x36:4:0:4,"), "{line}");
        let words = s.sentences();
        assert_eq!(words[0], "Hit 68 of 72.");
        assert!(words[1].starts_with("Squares: 44 × 44 8/8"), "{words:?}");
        assert!(
            words[2].starts_with("Today's shapes: 18 × 17 0/4"),
            "{words:?}"
        );
        // A part stopped early says so.
        let s = PartSummary::of(PartKind::Sizes, 72, &taps[..10]);
        assert!(!s.done());
        assert_eq!(s.sentences()[0], "Stopped after 10 of 72.");
    }

    #[test]
    fn landing_offsets_and_spread_come_out_in_px_and_mm() {
        let trials = plan(PartKind::Land, SCREEN, 9);
        let mut rec = TapRecorder::new(0);
        let taps: Vec<TapResult> = trials
            .iter()
            .enumerate()
            .map(|(i, t)| {
                // 4 px below the aim, and 2 px either side by turns.
                let (cx, cy) = t.aim();
                let x = cx as f32 + if i % 2 == 0 { 2.0 } else { -2.0 };
                let y = cy as f32 + 4.0;
                judge(
                    PartKind::Land,
                    i,
                    t,
                    tap_at(&mut rec, x, y, x, y, 0),
                    SCREEN,
                )
            })
            .collect();
        let s = PartSummary::of(PartKind::Land, 90, &taps);
        assert!((s.dx).abs() < 0.01 && (s.dy - 4.0).abs() < 0.01, "{s:?}");
        assert!((s.sd_x - 2.0).abs() < 0.01 && s.sd_y < 0.01, "{s:?}");
        assert_eq!(s.by.len(), 9);
        assert_eq!(s.by[0].key, "tl");
        assert_eq!((s.by[4].key.as_str(), s.by[4].taps), ("m", 10));
        let words = s.sentences();
        assert_eq!(
            words[0],
            "On average, taps land 4 px (0.5 mm) below your aim."
        );
        assert_eq!(
            offset_words(-3.0, -6.0),
            "On average, taps land 6 px (0.7 mm) above your aim and 3 px (0.4 mm) to its left."
        );
        assert_eq!(
            offset_words(2.0, 0.2),
            "On average, taps land 2 px (0.2 mm) to the right of your aim."
        );
        assert_eq!(
            offset_words(0.1, -0.3),
            "On average, taps land right on your aim."
        );
    }

    #[test]
    fn the_regions_split_the_screen_in_nine() {
        assert_eq!(region(SCREEN, 10, 10), "tl");
        assert_eq!(region(SCREEN, 640, 400), "m");
        assert_eq!(region(SCREEN, 1279, 799), "br");
        assert_eq!(region(SCREEN, 1279, 10), "tr");
        assert_eq!(region(SCREEN, 5, 700), "bl");
    }

    #[test]
    fn the_dice_are_steady_and_spread() {
        let mut d = Dice::new(42);
        let a: Vec<i32> = (0..8).map(|_| d.below(100)).collect();
        let mut d = Dice::new(42);
        let b: Vec<i32> = (0..8).map(|_| d.below(100)).collect();
        assert_eq!(a, b);
        let mut d = Dice::new(1);
        let mut seen = [0; 4];
        for _ in 0..400 {
            seen[d.below(4) as usize] += 1;
        }
        assert!(seen.iter().all(|&n| n > 60), "{seen:?}");
        assert_eq!(d.below(0), 0);
    }
}
