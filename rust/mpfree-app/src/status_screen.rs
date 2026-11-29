//! System status on the screen (layout spec, section 2a; System status
//! phase 2, Jay's chip spec of 22 Nov 2026 08:17Z): the status chip at the
//! right of the top bar, and the page it opens.
//!
//! - **The chip** shows the CPU and the RAM in one fixed-size chip, "CPU
//!   24 %  RAM 38 %", green, yellow or red by the worst of the CPU, the RAM
//!   and the problems on the board ([`Board::chip_look`]). A number past its
//!   line takes that colour too, and a problem that ended unseen draws the
//!   chip as a ring. Words about problems never go on the chip.
//! - **The page** answers: is anything wrong, which part, what to do. It
//!   is built here from the board ([`view`]) and drawn by
//!   [`mpfree_ui::status_page::StatusPage`], which knows nothing of the
//!   board.
//! - **The hint line**: a red problem's title, in red, when it starts
//!   ([`Hinted`]).
//!
//! The screen thread owns all of it ([`crate::gui::Player`]); nothing
//! here runs on the audio thread.

use std::time::{Duration, Instant};

use mpfree_audiotracks::files::Room;
use mpfree_status::{
    kinds, Action, Board, ChipLook, Kind, Level, ProblemState, ProblemView, Shape, Subject, System,
    Window,
};
use mpfree_stretch::budget::Cache;
use mpfree_time_ui::view::AudioCopies;
use mpfree_ui::status_page::{Card, MadeAudio, MadeShare, StatusView, SystemRow};
use mpfree_ui::widgets::Chip;
use mpfree_ui::Tone;

use crate::heat::Heat;
use crate::status_watch::Watch;

/// The page's name, its widget and its layout: over the page, under the
/// top bar, as Prefs and the browser are.
pub const PAGE: &str = "System status";
pub const WIDGET: &str = "systemstatus";
pub const LAYOUT: &str = "col(header:60, systemstatus:*, hint:26)";

/// The chip's widest text: it is always this wide (Jay, 18 Nov 08:17Z,
/// "one fixed size chip").
pub const CHIP_ROOM: &str = "CPU 100 %  RAM 100 %";

/// The hint line on Memory, where Clear copies is (5c.4, board 6).
pub const MEMORY_HINT: &str = "Tap a system: its problems   ·   Wheel or - / +: the systems   ·   Clear copies: frees the made audio, made again when needed   ·   MENU or the status chip: close";

/// How long a red problem waits before its title can go on the hint line
/// again.
pub const HINT_AGAIN: Duration = Duration::from_secs(60);

/// The colour of a level: red, yellow, or none for a note.
pub fn tone(level: Level) -> Option<Tone> {
    match level {
        Level::Fail => Some(Tone::Bad),
        Level::Warn => Some(Tone::Warn),
        Level::Note => None,
    }
}

fn tone_of(level: Option<Level>) -> Option<Tone> {
    level.and_then(tone)
}

/// The status chip: the CPU and RAM numbers, each in its colour past its
/// line, on a chip in the worst colour. Before the first readings it says
/// "CPU –" and is grey while MPFree starts (unless a problem colours it).
pub fn chip(look: ChipLook, cpu: Option<f64>, ram: Option<f64>, lit: bool) -> Chip {
    let cpu_text = cpu.map_or("CPU –".to_string(), |p| format!("CPU {p:.0} %"));
    let ram_text = ram.map_or("RAM –".to_string(), |p| format!("RAM {p:.0} %"));
    let tone = match tone_of(look.level) {
        Some(t) => t,
        None if cpu.is_none() => Tone::Dim,
        None => Tone::Good,
    };
    Chip::parts(
        vec![
            (cpu_text, tone_of(look.cpu)),
            ("  ".to_string(), None),
            (ram_text, tone_of(look.ram)),
        ],
        tone,
    )
    .room(CHIP_ROOM)
    .ring(look.ring)
    .lit(lit)
}

/// What the audio tracks say about the drives for Storage's numbers (the
/// SD card plan's B2c), asked for about once a second while it shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StorageUse {
    /// The tracks whose takes wait for their first part from the SD card
    /// that came out, by name.
    pub parts: Vec<String>,
    /// What uses the SD card now, as Eject card lists it.
    pub using: Vec<crate::eject_card::Use>,
    /// How many tracks are armed to record.
    pub armed: usize,
    /// Bytes a second the armed takes record (0 with none armed).
    pub armed_bps: u64,
    /// Seconds each armed track could record into memory if the drive
    /// stopped taking them, with the memory free now.
    pub memory_s: Option<f64>,
}

impl StorageUse {
    /// "Vocals recording, Keys playing".
    fn using_words(&self) -> String {
        use crate::eject_card::Use;
        self.using
            .iter()
            .map(|u| match u {
                Use::Recording { track } => format!("{track} recording"),
                Use::Playing { track, .. } => format!("{track} playing"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// "2: Vocals, Guitar".
    fn parts_words(&self) -> String {
        format!("{}: {}", self.parts.len(), self.parts.join(", "))
    }

    /// Seconds of recording `free` bytes hold at the tracks armed now.
    fn room_s(&self, free: u64) -> Option<f64> {
        (self.armed_bps > 0).then(|| free as f64 / self.armed_bps as f64)
    }
}

/// "about 3 h 40 min", "about 6 min", "under a minute".
fn duration_words(s: f64) -> String {
    let min = (s / 60.0).floor() as u64;
    match min {
        0 => "under a minute".to_string(),
        1..=59 => format!("about {min} min"),
        _ if min.is_multiple_of(60) => format!("about {} h", min / 60),
        _ => format!("about {} h {} min", min / 60, min % 60),
    }
}

/// What the screen thread reads besides the board: the head's meters and
/// the systems' plain words.
#[derive(Clone, Debug, Default)]
pub struct Readings {
    /// The sound's share of the processor, %.
    pub cpu_pct: Option<f64>,
    /// RAM in use, %.
    pub ram_pct: Option<f64>,
    /// Memory free (MemAvailable), bytes.
    pub free: Option<u64>,
    /// The stick the audio tracks record to, at its last look (their drive
    /// watcher's, every 3 s), while it answers; None before the first look
    /// or once it stopped answering (Stick missing says so).
    pub stick: Option<Room>,
    /// That drive is the SD card, not the stick: the takes record on the
    /// card's MPFree folder (the SD card plan's S2b, phase B2b).
    pub card: bool,
    /// The SD card is open (read-only, or for saving): Storage offers
    /// Eject card (B2c).
    pub card_open: bool,
    /// Check card can run on the open card (an exFAT card, on a stick with
    /// the write window): Storage offers it (the SD card plan's B4b,
    /// screen 8d).
    pub card_checks: bool,
    /// The card had read or write errors and hasn't been checked clean
    /// since: it opens read-only, and takes record on the stick (B4b).
    pub card_errors: bool,
    /// The card is open for saving: Storage offers Test SD card (the SD
    /// card plan's B4c, screen 8e).
    pub card_saves: bool,
    /// Test SD card running, or the open card's last results (B4c).
    pub card_test: Option<CardTest>,
    /// What the audio tracks last said about their drives, while Storage
    /// shows ([`StorageUse`]).
    pub storage: Option<StorageUse>,
    /// The MPC's temperature and processor clock at the last read (every
    /// 2 s, heat.rs).
    pub heat: Option<Heat>,
    /// Where the sound's time goes, by engine, in the period's last window
    /// (`engines::shares`, in `engines::SHARES`' order, %).
    pub engines: Option<[f64; 6]>,
    /// The tracks using the most of the sound's time in the last window
    /// (track_costs.rs), largest first: whose, its words on the screen
    /// ("Track 3 · Drums") and its share of the period, %.
    pub tracks: Option<Vec<(crate::track_costs::Who, String, f64)>>,
    /// The audio MPFree made, for Memory's card (5c.4).
    pub made: Option<Made>,
}

/// The audio MPFree derives, as the one budget and its caches say it
/// (the audio tracks rethink 5c.4, board 6): read on the screen thread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Made {
    /// The bytes all of it may use together.
    pub total: u64,
    /// Each cache's copies held and on their way, in bytes, in
    /// [`Cache::ALL`]'s order (the budget's `share`).
    pub shares: [(u64, u64); 4],
    /// The audio tracks' tempo copies: how many, playing, under way and
    /// whose.
    pub tracks: AudioCopies,
    /// The sampler's Warps: copies kept, and copies on their way.
    pub warps: (usize, usize),
    /// The looper's tempo copies (5d.4): loops playing one, and of those
    /// the ones heard (not off or muted).
    pub loops: (usize, usize),
}

impl Made {
    /// What all of it uses now.
    pub fn used(&self) -> u64 {
        self.shares.iter().map(|&(h, m)| h + m).sum()
    }
}

/// Storage's Test SD card (the SD card plan's B4c, screen 8e): running,
/// or what the open card took when it was last tested.
#[derive(Clone, Debug, PartialEq)]
pub enum CardTest {
    /// Running, with about `left` to go at most.
    Running { left: Duration },
    /// The open card's last results, measured at `when` (Unix seconds),
    /// against `now`.
    Done {
        when: u64,
        now: u64,
        results: crate::card_test::Results,
    },
}

/// What the test writes and for how long, as its card says (the plan on
/// the MPC: about 600 MB in about 3 minutes, `card_test::Plan::on_the_mpc`).
pub const CARD_TEST_WRITES: &str =
    "The test writes about 600 MB in the card's MPFree folder for 3 minutes, then deletes it.";

/// Test SD card's card, in the words drawn for it (screen 8e).
fn card_test_card(t: &CardTest) -> mpfree_ui::status_page::TestCard {
    use mpfree_ui::status_page::TestCard;
    match t {
        CardTest::Running { left } => TestCard {
            title: "Testing the SD card".to_string(),
            when: format!("about {} min left", left.as_secs().div_ceil(60).max(1)),
            rows: Vec::new(),
            note: "MPFree is writing about 600 MB in the card's MPFree folder, then deletes it. Takes record on the USB stick until it's done.".to_string(),
        },
        CardTest::Done { when, now, results } => {
            let r = results;
            let mix = match r.kept_up {
                0 => "didn't keep up with recording while playing".to_string(),
                1 => "kept up with 1 track recording while 1 played".to_string(),
                n => format!("kept up with {n} tracks recording while {n} played"),
            };
            let small = if r.small_per_s < 1.0 {
                format!("{:.1} files a second", r.small_per_s)
            } else if r.small_per_s.round() == 1.0 {
                "1 file a second".to_string()
            } else {
                format!("{:.0} files a second", r.small_per_s)
            };
            TestCard {
                title: "What this SD card can take".to_string(),
                when: format!(
                    "tested {}",
                    mpfree_browser_ui::state::when_short(*when, *now)
                ),
                rows: vec![
                    ("Recording and playing at once".to_string(), mix),
                    (
                        "Writing, with a save each second".to_string(),
                        format!(
                            "{:.1} MB/s · slowest save {} ms (1 in 100)",
                            r.write_bps / 1e6,
                            r.slowest_save.as_millis()
                        ),
                    ),
                    ("Reading".to_string(), format!("{:.1} MB/s", r.read_bps / 1e6)),
                    ("Saving small files".to_string(), small),
                ],
                note: format!(
                    "MPFree keeps this for this card. Arm more tracks than it kept up with, and Storage says so before you record. {CARD_TEST_WRITES}"
                ),
            }
        }
    }
}

/// A button of the picked system's own, at the foot of its cards, left of
/// Save a report: Storage's, while the SD card is open (the SD card plan's
/// B2c, B4b and B4c, screens 7, 8d and 8e).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foot {
    CheckCard,
    /// Test SD card; `again` once the open card has results.
    TestCard(bool),
    StopTest,
    EjectCard,
}

impl Foot {
    pub fn label(self) -> &'static str {
        match self {
            Foot::CheckCard => "Check card",
            Foot::TestCard(false) => "Test SD card",
            Foot::TestCard(true) => "Test SD card again",
            Foot::StopTest => "Stop the test",
            Foot::EjectCard => "Eject card",
        }
    }
}

/// Where the page is: the system picked and the Now | This session switch.
/// The page's cards (and their buttons) as last built, so a tap on a
/// button finds its job.
#[derive(Debug)]
pub struct Place {
    pub picked: System,
    pub window: Window,
    /// Card `i`'s button.
    pub actions: Vec<Option<Action>>,
    /// The foot's buttons, left to right ([`StatusView::foot`]).
    pub foot: Vec<Foot>,
    /// Seconds since the page was last filled (its ages move).
    pub drawn: f32,
}

impl Default for Place {
    fn default() -> Place {
        Place {
            picked: System::Sound,
            window: Window::Session,
            actions: Vec::new(),
            foot: Vec::new(),
            drawn: 0.0,
        }
    }
}

impl Place {
    /// The page opens on the worst system, the one that gave the chip its
    /// colour: red before yellow, then one with a problem happening now
    /// before one whose problem ended unseen, then the first in page order;
    /// all good, the first (Sound). The switch stays as it was left.
    pub fn opened(&mut self, board: &Board) {
        let systems = board.systems();
        let worst = systems
            .iter()
            .filter(|s| s.level.is_some_and(|l| l > Level::Note))
            .max_by_key(|s| (s.level, s.now > 0, std::cmp::Reverse(s.system.index())));
        self.picked = worst.map_or(System::Sound, |s| s.system);
    }

    /// The wheel or - and +: `delta` systems on or back, stopping at the
    /// ends.
    pub fn step(&mut self, delta: i32) {
        let i = self.picked.index() as i32 + delta;
        self.picked = System::ALL[i.clamp(0, System::ALL.len() as i32 - 1) as usize];
    }
}

/// "12 s", "4 min", "1 h 5 min".
pub fn span(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min", s / 60)
    } else {
        format!("{} h {} min", s / 3600, s % 3600 / 60)
    }
}

/// "1 problem", "3 problems".
fn problems(n: usize) -> String {
    if n == 1 {
        "1 problem".to_string()
    } else {
        format!("{n} problems")
    }
}

/// When and how often, on a card: "3 times · last 12 s ago · first 4 min
/// ago", "now · for 9 s", "for 4 s · ended 30 s ago".
pub fn when(p: &ProblemView, now: Instant) -> String {
    let ago = |t: Instant| span(now.saturating_duration_since(t));
    match p.kind.shape {
        // Several at one moment ("6 voices"): when, once.
        Shape::Happens
            if p.times > 1
                && p.last.saturating_duration_since(p.first) < Duration::from_secs(1) =>
        {
            if p.is_now() {
                format!("{} times · now", p.times)
            } else {
                format!("{} times · {} ago", p.times, ago(p.last))
            }
        }
        Shape::Happens if p.times > 1 => format!(
            "{} times · last {} ago · first {} ago",
            p.times,
            ago(p.last),
            ago(p.first)
        ),
        Shape::Happens if p.is_now() => "now".to_string(),
        Shape::Happens => format!("{} ago", ago(p.last)),
        _ => {
            let spells = if p.times > 1 {
                format!(" · {} times this session", p.times)
            } else {
                String::new()
            };
            match (p.state, p.since, p.ended) {
                (ProblemState::Now, Some(since), _) => format!("now · for {}{spells}", ago(since)),
                (ProblemState::Now, None, _) => format!("now{spells}"),
                (_, _, Some(ended)) => format!("ended {} ago{spells}", ago(ended)),
                _ => format!("{} ago{spells}", ago(p.last)),
            }
        }
    }
}

/// A problem's name with its subject's ("A MIDI device isn't plugged in:
/// Juno-X").
fn titled(p: &ProblemView, names: &Watch) -> String {
    match names.subject_name(p.subject) {
        Some(name) if p.subject != Subject::NONE => format!("{}: {name}", p.kind.title),
        _ => p.kind.title.to_string(),
    }
}

/// The short words for a system's line, with the subject's name in front
/// ("Juno-X: not plugged in").
fn short(p: &ProblemView, names: &Watch) -> String {
    match names.subject_name(p.subject) {
        Some(name) if p.subject != Subject::NONE => {
            format!("{name}: {}", p.kind.short.to_lowercase())
        }
        _ => p.kind.short.to_string(),
    }
}

/// Bytes in plain words: "1.2 GB", "640 MB".
/// The drive the takes record to, as a line names it.
fn drive_name(r: &Readings) -> &'static str {
    if r.card {
        "SD card"
    } else {
        "stick"
    }
}

fn bytes(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", b as f64 / 1e6)
    }
}

/// Bytes in plain words, a megabyte at least: "85 MB", "1 MB".
fn mb_up(b: u64) -> String {
    if b >= 1_000_000_000 {
        bytes(b)
    } else {
        format!("{} MB", b.div_ceil(1_000_000))
    }
}

/// "1 copy", "12 copies".
fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// Memory's Audio MPFree made card (layout spec 2a; the audio tracks
/// rethink 5c.4, board 6): the one budget, a share for each cache with
/// its size and count, then what is being made now and whose.
pub fn made_audio(m: &Made) -> MadeAudio {
    let total = m.total.max(1);
    let held = |c: Cache| m.shares[c as usize].0;
    let share = |name: &str, b: u64, note: String, tone: Tone| MadeShare {
        name: name.to_string(),
        size: mb_up(b),
        note,
        part: (b as f64 / total as f64) as f32,
        tone,
    };
    let t = &m.tracks;
    let tracks = match t.held {
        0 => "none".to_string(),
        n => format!("{} · {} playing", count(n, "copy", "copies"), t.playing),
    };
    let warps = match m.warps.0 {
        0 => "none".to_string(),
        n => count(n, "region", "regions"),
    };
    let mut shares = vec![
        share(
            "Audio tracks: tempo copies",
            held(Cache::Tracks),
            tracks,
            Tone::Accent,
        ),
        share("Sampler: Warps", held(Cache::Warps), warps, Tone::Good),
        share(
            "Looper: tempo copies",
            held(Cache::Looper),
            match m.loops {
                (0, _) if held(Cache::Looper) == 0 => "none".to_string(),
                (n, heard) => format!("{} · {heard} playing", count(n, "loop", "loops")),
            },
            Tone::Accent2,
        ),
    ];
    if held(Cache::Reverse) > 0 {
        shares.push(share(
            "Reverse copies",
            held(Cache::Reverse),
            String::new(),
            Tone::Dim,
        ));
    }
    // What is being made now: every cache's, and whose.
    let making: u64 = m.shares.iter().map(|s| s.1).sum();
    // The looper makes one at a time.
    let looping = usize::from(m.shares[Cache::Looper as usize].1 > 0);
    let jobs = t.making + m.warps.1 + looping;
    let mut whose = t.whose.clone();
    if m.warps.1 > 0 {
        whose.push(count(m.warps.1, "pad", "pads"));
    }
    if looping > 0 {
        whose.push("a loop".to_string());
    }
    let now = match jobs {
        0 => "nothing".to_string(),
        n if whose.is_empty() => count(n, "job", "jobs"),
        n => format!("{}: {}", count(n, "job", "jobs"), whose.join(", ")),
    };
    shares.push(share("Being made now", making, now, Tone::Warn));
    MadeAudio {
        used: mb_up(m.used()),
        of: format!("of {}", mb_up(m.total)),
        shares,
    }
}

/// A system's own words when nothing is wrong with it.
fn all_good_line(system: System, r: &Readings, board: &Board) -> String {
    match system {
        System::Sound => match r.cpu_pct {
            Some(p) if board.problems(System::Sound, Window::Session).is_empty() => {
                format!("CPU {p:.0} % · no dropouts")
            }
            Some(p) => format!("CPU {p:.0} %"),
            None => "Starting".to_string(),
        },
        System::Memory => {
            let line = match (r.ram_pct, r.free) {
                (Some(p), Some(f)) => format!("{p:.0} % used · {} free", bytes(f)),
                (Some(p), None) => format!("{p:.0} % used"),
                _ => "Working".to_string(),
            };
            // The audio MPFree made, once there is some (5c.4).
            match r.made.as_ref().map(Made::used).filter(|&u| u > 0) {
                Some(u) => format!("{line} · copies {}", mb_up(u)),
                None => line,
            }
        }
        System::Storage => match r.stick {
            Some(s) => format!("{} free on the {}", bytes(s.free), drive_name(r)),
            None => "Working".to_string(),
        },
        System::Mpc => match r.heat.map(|h| (h.temp_c, h.slowed)) {
            Some((Some(c), Some(false))) => format!("{c:.0} °C · full speed"),
            Some((Some(c), _)) => format!("{c:.0} °C"),
            _ => "Working".to_string(),
        },
        _ => "Working".to_string(),
    }
}

/// The page from the board as it stands.
pub fn view(
    board: &Board,
    names: &Watch,
    r: &Readings,
    place: &mut Place,
    now: Instant,
) -> StatusView {
    let window = place.window;
    let systems = board.systems();
    // The head: the worst problem happening now, or all good.
    let (mut now_n, mut earlier_n) = (0, 0);
    for s in &systems {
        now_n += s.now;
        earlier_n += s.earlier;
    }
    let worst_now = System::ALL
        .iter()
        .flat_map(|&s| board.problems(s, Window::Now))
        .filter(|p| p.kind.level > Level::Note)
        .max_by_key(|p| (p.kind.level, p.last));
    let (head, head_tone) = match worst_now {
        Some(p) => (
            titled(&p, names),
            tone(p.kind.level).unwrap_or(Tone::Normal),
        ),
        None if earlier_n > 0 => ("Everything is working now".to_string(), Tone::Good),
        None => ("Everything is working".to_string(), Tone::Good),
    };
    let counts = match (now_n, earlier_n) {
        (0, 0) => "Nothing went wrong this session.".to_string(),
        (0, e) => format!(
            "{} earlier this session: tap a system to see them.",
            problems(e)
        ),
        (n, 0) => format!("{} now: tap a system to see why.", problems(n)),
        (n, e) => format!(
            "{} now and {e} earlier: tap a system to see why.",
            problems(n)
        ),
    };
    // The meters: each once it can be read.
    let look = board.chip_look(r.ram_pct);
    let meter_tone = |l: Option<Level>| tone_of(l).unwrap_or(Tone::Good);
    let mut meters = Vec::new();
    if let Some(p) = r.cpu_pct {
        meters.push((
            "CPU".to_string(),
            format!("{p:.0} %"),
            (p / 100.0).clamp(0.0, 1.0) as f32,
            meter_tone(look.cpu),
        ));
    }
    if let Some(p) = r.ram_pct {
        meters.push((
            "RAM".to_string(),
            format!("{p:.0} %"),
            (p / 100.0).clamp(0.0, 1.0) as f32,
            meter_tone(look.ram),
        ));
    }
    // The drive the takes record to: how full, yellow while it is nearly
    // full.
    if let Some(s) = r.stick.filter(|s| s.total > 0) {
        let used = 1.0 - s.free.min(s.total) as f64 / s.total as f64;
        let nearly = if r.card {
            &kinds::CARD_NEARLY_FULL
        } else {
            &kinds::STICK_NEARLY_FULL
        };
        let full = board
            .problems(System::Storage, Window::Now)
            .iter()
            .any(|p| p.kind == nearly);
        meters.push((
            if r.card { "Card" } else { "Stick" }.to_string(),
            format!("{} free", bytes(s.free)),
            used as f32,
            if full { Tone::Warn } else { Tone::Good },
        ));
    }
    // The MPC's temperature, against where the kernel turns it off (or
    // 100 °C where it doesn't say), yellow while it is running hot.
    if let Some(c) = r.heat.and_then(|h| h.temp_c) {
        let off = r.heat.and_then(|h| h.critical_c).unwrap_or(100.0);
        let hot = board
            .problems(System::Mpc, Window::Now)
            .iter()
            .any(|p| p.kind == &kinds::MPC_HOT);
        meters.push((
            "Temp".to_string(),
            format!("{c:.0} °C"),
            (c / off).clamp(0.0, 1.0),
            if hot { Tone::Warn } else { Tone::Good },
        ));
    }
    // The systems: always all nine.
    let rows = systems
        .iter()
        .map(|s| {
            let listed: Vec<ProblemView> = board
                .problems(s.system, window)
                .into_iter()
                .filter(|p| p.kind.level > Level::Note)
                .collect();
            let line = match listed.first() {
                Some(p) => {
                    let mut line = short(p, names);
                    if s.system == System::Sound {
                        if let Some(c) = r.cpu_pct {
                            line = format!("{line} · CPU {c:.0} %");
                        }
                    }
                    // The SD card out: where recording went (B2c). Its
                    // read and write errors, in the words drawn for them
                    // (screen 8d), longer than a short.
                    if p.kind == &kinds::CARD_ERRORS {
                        line = "SD card: read and write errors".to_string();
                    } else if p.kind == &kinds::CARD_OUT {
                        line = format!("{line} · recording on the stick");
                    } else if p.kind == &kinds::CARD_OUT_STOPPED {
                        line = format!("{line} · recording stopped");
                    }
                    line
                }
                None => all_good_line(s.system, r, board),
            };
            SystemRow {
                name: s.system.name().to_string(),
                line,
                tone: Some(tone_of(s.level).unwrap_or(Tone::Good)),
                ring: s.ring,
                badge: listed.len(),
            }
        })
        .collect();
    // The picked system's cards, worst and newest first.
    let picked = board.problems(place.picked, window);
    place.actions = picked.iter().map(|p| p.kind.action).collect();
    let cards = picked
        .iter()
        .map(|p| Card {
            title: titled(p, names),
            tone: tone(p.kind.level).unwrap_or(Tone::Normal),
            now: p.is_now(),
            when: when(p, now),
            what: what(p, r),
            to_try: p.kind.to_try.to_string(),
            button: p.kind.action.map(|a| a.label().to_string()),
        })
        .collect();
    let stopped = board
        .problems(System::Storage, Window::Now)
        .iter()
        .any(|p| p.kind == &kinds::CARD_OUT_STOPPED);
    let numbers = numbers(place.picked, r, stopped);
    let made = r
        .made
        .as_ref()
        .filter(|_| place.picked == System::Memory)
        .map(made_audio);
    // Storage's own buttons while the SD card is open: Check card where it
    // can run, Test SD card while it is open for saving (Stop the test
    // while it runs, with nothing else but Eject card), and Eject card.
    let storage = place.picked == System::Storage;
    let running = matches!(r.card_test, Some(CardTest::Running { .. }));
    place.foot = if storage && r.card_open {
        let mut f = Vec::new();
        if running {
            f.push(Foot::StopTest);
        } else {
            if r.card_checks {
                f.push(Foot::CheckCard);
            }
            if r.card_saves {
                let again = matches!(r.card_test, Some(CardTest::Done { .. }));
                f.push(Foot::TestCard(again));
            }
        }
        f.push(Foot::EjectCard);
        f
    } else {
        Vec::new()
    };
    let foot = place.foot.iter().map(|f| f.label().to_string()).collect();
    let tested = r
        .card_test
        .as_ref()
        .filter(|_| storage && r.card_open)
        .map(card_test_card);
    StatusView {
        head,
        head_tone,
        counts,
        meters,
        systems: rows,
        picked: place.picked.index(),
        now_only: window == Window::Now,
        cards,
        numbers,
        made,
        tested,
        foot,
    }
}

/// What happened, in the card's words: the kind's, but the SD card nearly
/// full says how many minutes of recording are left at the tracks armed
/// now, or that under 1 GB is (B2c).
fn what(p: &ProblemView, r: &Readings) -> String {
    if p.kind == &kinds::CARD_NEARLY_FULL && r.card {
        let room = r
            .storage
            .as_ref()
            .zip(r.stick)
            .and_then(|(u, s)| u.room_s(s.free));
        return match room.map(|s| (s / 60.0).floor() as u64) {
            Some(1) => {
                "About 1 minute of recording is left on the SD card at the tracks armed now."
                    .to_string()
            }
            Some(0) => {
                "Less than a minute of recording is left on the SD card at the tracks armed now."
                    .to_string()
            }
            Some(m) => format!(
                "About {m} minutes of recording are left on the SD card at the tracks armed now."
            ),
            None => "Less than 1 GB is left on the SD card.".to_string(),
        };
    }
    // How many are armed, and how many its test kept up with (B4c).
    if p.kind == &kinds::CARD_TOO_MANY_ARMED && p.is_now() {
        if let (Some(u), Some(CardTest::Done { results, .. })) = (&r.storage, &r.card_test) {
            if u.armed > results.kept_up {
                let n = results.kept_up;
                return format!(
                    "{} tracks are armed, and its test kept up with {n} recording while {n} played. With more, a take may fall behind and stop.",
                    u.armed
                );
            }
        }
    }
    p.kind.what.to_string()
}

/// A system's own numbers, under its cards. `stopped`: the SD card came
/// out and the stick couldn't take recording over.
fn numbers(system: System, r: &Readings, stopped: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match system {
        System::Sound => {
            if let Some(p) = r.cpu_pct {
                out.push((
                    "The sound's share of the CPU".to_string(),
                    format!("{p:.0} %"),
                ));
            }
            // The tracks using the most (track_costs.rs), first, so they
            // stay in view when cards push the numbers down; then where it
            // goes, each engine's part of that share, under "By part".
            let tracks = r.tracks.as_deref().filter(|t| !t.is_empty());
            if let Some(tracks) = tracks {
                out.push(("The tracks using the most".to_string(), String::new()));
                for (_, words, p) in tracks {
                    out.push((format!("  {words}"), crate::engines::share_words(*p)));
                }
            }
            if let Some(s) = r.engines {
                if tracks.is_some() {
                    out.push(("By part".to_string(), String::new()));
                }
                for ((_, name), p) in crate::engines::SHARES.iter().zip(s) {
                    out.push((format!("  {name}"), crate::engines::share_words(p)));
                }
            }
        }
        System::Memory => {
            if let Some(p) = r.ram_pct {
                out.push(("RAM in use".to_string(), format!("{p:.0} %")));
            }
            if let Some(f) = r.free {
                out.push(("Free".to_string(), bytes(f)));
            }
        }
        System::Storage => {
            let none = StorageUse::default();
            let u = r.storage.as_ref().unwrap_or(&none);
            let out_card = !r.card && !u.parts.is_empty();
            if let Some(s) = r.stick {
                let (name, label, on) = if r.card {
                    ("SD card", "The SD card", "the card")
                } else {
                    ("USB stick", "The stick", "the stick")
                };
                // Where the takes go; with the SD card out, until it is
                // back, and the takes waiting for their part from it.
                // Read and write errors on the card: the stick, until the
                // card is checked (screen 8d).
                let checking = !r.card && r.card_errors;
                let to = match (out_card, stopped) {
                    (true, true) => "none: the card is out and the stick is full",
                    (true, false) => "USB stick, until the card is back",
                    _ if checking => "USB stick, until the card is checked",
                    _ => name,
                };
                out.push(("Takes recorded on".to_string(), to.to_string()));
                if checking && r.card_open {
                    out.push((
                        "The card".to_string(),
                        "read only since the errors".to_string(),
                    ));
                }
                if out_card {
                    let what = if stopped {
                        "Takes kept on the card"
                    } else {
                        "Takes with a part on the card"
                    };
                    out.push((what.to_string(), u.parts_words()));
                }
                // How long the armed tracks can record: on the drive, and
                // in memory should the drive stop taking them.
                if let (Some(room), false) = (u.room_s(s.free), stopped) {
                    let mut words = format!("{} on {on}", duration_words(room));
                    if let Some(m) = u.memory_s {
                        words = format!("{words}, {} s a track in memory", m.floor() as u64);
                    }
                    let what = match u.armed {
                        0 => "Recording room".to_string(),
                        1 => "Recording room, 1 track armed".to_string(),
                        n => format!("Recording room, {n} tracks armed"),
                    };
                    out.push((what, words));
                }
                if !u.using.is_empty() {
                    out.push(("Using the card now".to_string(), u.using_words()));
                }
                let on = drive_name(r);
                out.push((format!("Free on the {on}"), bytes(s.free)));
                out.push((format!("{label}'s size"), bytes(s.total)));
                if !s.writable {
                    out.push((label.to_string(), "read only".to_string()));
                }
            } else if !u.using.is_empty() {
                out.push(("Using the card now".to_string(), u.using_words()));
            }
        }
        System::Mpc => {
            let Some(h) = r.heat else {
                return out;
            };
            if let Some(c) = h.temp_c {
                out.push(("Temperature".to_string(), format!("{c:.0} °C")));
            }
            if let Some(c) = h.critical_c {
                out.push(("It turns itself off at".to_string(), format!("{c:.0} °C")));
            }
            if let Some(m) = h.clock_mhz {
                out.push(("Processor speed".to_string(), format!("{m} MHz")));
            }
            match (h.top_mhz, h.full_mhz) {
                (Some(t), Some(f)) if t < f => {
                    out.push(("Top speed".to_string(), format!("{t} MHz, down from {f}")));
                }
                (_, Some(f)) => out.push(("Top speed".to_string(), format!("{f} MHz"))),
                _ => {}
            }
        }
        _ => {}
    }
    out
}

/// When each red problem last went on the hint line: it goes there when it
/// starts, for the hint line's few seconds, and again only after
/// [`HINT_AGAIN`] (Jay's approval, 22 Nov 08:35Z).
#[derive(Debug, Default)]
pub struct Hinted {
    last: Vec<(&'static str, Instant)>,
}

impl Hinted {
    /// The hint line's words for `kind` starting at `now`, if it should go
    /// there: red, not an echo of a cause that is going, and not on the
    /// hint line in the last minute.
    pub fn line(&mut self, kind: &'static Kind, hidden: bool, now: Instant) -> Option<String> {
        if kind.level != Level::Fail || hidden {
            return None;
        }
        match self.last.iter_mut().find(|(id, _)| *id == kind.id) {
            Some((_, at)) if now.saturating_duration_since(*at) < HINT_AGAIN => return None,
            Some((_, at)) => *at = now,
            None => self.last.push((kind.id, now)),
        }
        Some(format!("{}. Tap the status chip to see why.", kind.title))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mpfree_status::{kinds, Report};

    fn board_with(reports: &[Report], at: Instant) -> Board {
        let mut b = Board::new();
        for r in reports {
            b.apply(*r, at);
        }
        b.tick(at);
        b
    }

    #[test]
    fn the_chip_is_one_fixed_size_and_takes_the_worst_colour() {
        let t = Instant::now();
        let quiet = Board::new();
        let c = chip(quiet.chip_look(Some(38.0)), Some(24.0), Some(38.0), false);
        assert_eq!(c.text, "CPU 24 %  RAM 38 %");
        assert_eq!(c.tone, Tone::Good);
        assert_eq!(c.room, Some(CHIP_ROOM));
        assert!(!c.ring);
        // Starting: no CPU yet, grey.
        let c = chip(quiet.chip_look(None), None, None, false);
        assert_eq!((c.text.as_str(), c.tone), ("CPU –  RAM –", Tone::Dim));
        // RAM past its red line: the chip and the RAM number red, the CPU
        // plain.
        let c = chip(quiet.chip_look(Some(90.0)), Some(24.0), Some(90.0), false);
        assert_eq!(c.tone, Tone::Bad);
        assert_eq!(c.inks[0].1, None);
        assert_eq!(c.inks[2].1, Some(Tone::Bad));
        // The sound dropped out: red, the CPU number too.
        let b = board_with(&[Report::happened(&kinds::SOUND_DROPOUT, 1)], t);
        let c = chip(b.chip_look(Some(38.0)), Some(92.0), Some(38.0), true);
        assert_eq!(
            (c.tone, c.inks[0].1, c.lit),
            (Tone::Bad, Some(Tone::Bad), true)
        );
        // No words about problems on the chip, ever.
        assert!(!c.text.contains("dropped"));
    }

    #[test]
    fn the_page_opens_on_the_worst_system_and_names_its_problems() {
        let t = Instant::now();
        let b = board_with(
            &[
                Report::began(&kinds::PORT_MISSING).about(Subject::midi_port(0)),
                Report::happened(&kinds::SOUND_DROPOUT, 3),
            ],
            t,
        );
        let mut place = Place::default();
        place.opened(&b);
        assert_eq!(place.picked, System::Sound, "red now before yellow now");
        let r = Readings {
            cpu_pct: Some(92.0),
            ram_pct: Some(41.0),
            free: Some(1_100_000_000),
            stick: None,
            card: false,
            card_open: true,
            card_checks: false,
            card_errors: false,
            card_saves: false,
            card_test: None,
            storage: None,
            heat: None,
            engines: None,
            tracks: None,
            made: None,
        };
        let v = view(&b, &Watch::default(), &r, &mut place, t);
        assert_eq!(v.head, "The sound dropped out");
        assert!(v.foot.is_empty(), "Eject card is Storage's");
        assert_eq!(v.head_tone, Tone::Bad);
        assert_eq!(v.counts, "2 problems now: tap a system to see why.");
        assert_eq!(v.systems.len(), 9);
        assert_eq!(v.systems[0].line, "Sound dropped out · CPU 92 %");
        assert_eq!(v.systems[0].badge, 1);
        assert_eq!(v.systems[1].line, "41 % used · 1.1 GB free");
        assert_eq!(v.systems[4].tone, Some(Tone::Warn));
        assert_eq!(v.cards.len(), 1);
        assert_eq!(v.cards[0].when, "3 times · now");
        assert!(v.cards[0].now);
        assert_eq!(v.meters[0].0, "CPU");
        assert_eq!(v.meters[0].3, Tone::Bad);
        // Storage, with the SD card open: its Eject card button, and Check
        // card where a check can run (B4b); with the card closed, none.
        place.step(2);
        let v = view(&b, &Watch::default(), &r, &mut place, t);
        assert_eq!(v.foot, ["Eject card"]);
        assert_eq!(place.foot, [Foot::EjectCard]);
        let checks = Readings {
            card_checks: true,
            ..r.clone()
        };
        let v = view(&b, &Watch::default(), &checks, &mut place, t);
        assert_eq!(v.foot, ["Check card", "Eject card"]);
        assert_eq!(place.foot, [Foot::CheckCard, Foot::EjectCard]);
        let closed = Readings {
            card_open: false,
            ..checks.clone()
        };
        assert!(view(&b, &Watch::default(), &closed, &mut place, t)
            .foot
            .is_empty());
        assert!(place.foot.is_empty());
        // Step to MIDI and sync: the port's card.
        for _ in 0..2 {
            place.step(1);
        }
        let v = view(&b, &Watch::default(), &r, &mut place, t);
        assert_eq!(v.picked, 4);
        assert_eq!(v.cards[0].title, "A MIDI device isn't plugged in");
        place.step(9);
        assert_eq!(place.picked, System::Mpc, "stops at the end");
    }

    /// The SD card plan's B4c (screen 8e): Storage's Test SD card while
    /// the card is open for saving, Stop the test while it runs, and what
    /// the open card took when it was last tested, in the words drawn; more
    /// tracks armed than it kept up with, said with how many.
    #[test]
    fn storage_says_what_the_sd_card_took_and_offers_its_test() {
        use crate::card_test::Results;
        let t = Instant::now();
        let mut place = Place {
            picked: System::Storage,
            ..Place::default()
        };
        let open = Readings {
            card_open: true,
            card_checks: true,
            card_saves: true,
            ..Readings::default()
        };
        let v = view(&Board::new(), &Watch::default(), &open, &mut place, t);
        assert_eq!(v.foot, ["Check card", "Test SD card", "Eject card"]);
        assert_eq!(v.tested, None);
        // Read only: no test.
        let read_only = Readings {
            card_saves: false,
            ..open.clone()
        };
        let v = view(&Board::new(), &Watch::default(), &read_only, &mut place, t);
        assert_eq!(v.foot, ["Check card", "Eject card"]);
        // Running: Stop the test and Eject card, and how long is left.
        let running = Readings {
            card_test: Some(CardTest::Running {
                left: Duration::from_secs(130),
            }),
            ..open.clone()
        };
        let v = view(&Board::new(), &Watch::default(), &running, &mut place, t);
        assert_eq!(v.foot, ["Stop the test", "Eject card"]);
        assert_eq!(place.foot, [Foot::StopTest, Foot::EjectCard]);
        let tc = v.tested.unwrap();
        assert_eq!(tc.title, "Testing the SD card");
        assert_eq!(tc.when, "about 3 min left");
        assert!(tc.rows.is_empty());
        // Done: what it took, as drawn, and Test SD card again.
        let results = Results {
            kept_up: 8,
            write_bps: 9.7e6,
            slowest_save: Duration::from_millis(33),
            read_bps: 11.5e6,
            small_per_s: 7.2,
        };
        // 29 Nov 2026 07:10 UTC, an hour before now.
        let when = 1_795_936_200;
        let done = Readings {
            card_test: Some(CardTest::Done {
                when,
                now: when + 3600,
                results: results.clone(),
            }),
            ..open.clone()
        };
        let v = view(&Board::new(), &Watch::default(), &done, &mut place, t);
        assert_eq!(v.foot, ["Check card", "Test SD card again", "Eject card"]);
        assert_eq!(
            place.foot,
            [Foot::CheckCard, Foot::TestCard(true), Foot::EjectCard]
        );
        let tc = v.tested.unwrap();
        assert_eq!(tc.title, "What this SD card can take");
        assert_eq!(tc.when, "tested today 07:10 UTC");
        let rows: Vec<(&str, &str)> = tc
            .rows
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "Recording and playing at once",
                    "kept up with 8 tracks recording while 8 played"
                ),
                (
                    "Writing, with a save each second",
                    "9.7 MB/s · slowest save 33 ms (1 in 100)"
                ),
                ("Reading", "11.5 MB/s"),
                ("Saving small files", "7 files a second"),
            ]
        );
        assert!(tc.note.starts_with("MPFree keeps this for this card."));
        assert!(tc.note.ends_with(CARD_TEST_WRITES));
        // Another system, or the card closed: no card, no buttons.
        let closed = Readings {
            card_open: false,
            ..done.clone()
        };
        let v = view(&Board::new(), &Watch::default(), &closed, &mut place, t);
        assert!(v.tested.is_none() && v.foot.is_empty());
        // More armed than it kept up with: how many, on its card.
        let mut b = board_with(&[Report::began(&kinds::CARD_TOO_MANY_ARMED)], t);
        let t = t + Duration::from_secs(2);
        b.tick(t);
        let armed = Readings {
            card: true,
            storage: Some(StorageUse {
                armed: 10,
                ..StorageUse::default()
            }),
            ..done.clone()
        };
        let v = view(&b, &Watch::default(), &armed, &mut place, t);
        assert_eq!(
            v.cards[0].title,
            "More tracks are armed than the SD card kept up with"
        );
        assert_eq!(
            v.cards[0].what,
            "10 tracks are armed, and its test kept up with 8 recording while 8 played. With more, a take may fall behind and stop."
        );
        assert!(v.tested.is_some(), "after the problems' cards");
    }

    #[test]
    fn all_good_says_so_and_ended_problems_show_as_earlier() {
        let t = Instant::now();
        let mut b = Board::new();
        let mut place = Place::default();
        let r = Readings {
            cpu_pct: Some(24.0),
            ..Readings::default()
        };
        let v = view(&b, &Watch::default(), &r, &mut place, t);
        assert_eq!(v.head, "Everything is working");
        assert_eq!(v.counts, "Nothing went wrong this session.");
        assert_eq!(v.systems[0].line, "CPU 24 % · no dropouts");
        assert!(v.cards.is_empty());
        b.apply(Report::happened(&kinds::SAVE_FAILED, 1), t);
        let later = t + Duration::from_secs(30);
        b.tick(later);
        place.opened(&b);
        assert_eq!(place.picked, System::Storage);
        let v = view(&b, &Watch::default(), &r, &mut place, later);
        assert_eq!(v.head, "Everything is working now");
        assert_eq!(
            v.counts,
            "1 problem earlier this session: tap a system to see them."
        );
        assert_eq!(v.cards[0].when, "30 s ago");
        assert_eq!(place.actions, [None]);
        place.window = Window::Now;
        let v = view(&b, &Watch::default(), &r, &mut place, later);
        assert!(v.cards.is_empty() && v.now_only);
    }

    /// Phase 3: the stick's meter on the head once the audio tracks have
    /// looked at it, yellow while it is nearly full, with its free space on
    /// Storage's line and its numbers under the cards.
    #[test]
    fn the_stick_has_a_meter_once_it_is_looked_at() {
        let t = Instant::now();
        let mut place = Place::default();
        let r = Readings {
            ram_pct: Some(38.0),
            ..Readings::default()
        };
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        assert_eq!(v.meters.len(), 1, "not looked at yet: no stick meter");
        assert_eq!(v.systems[2].line, "Working");
        let r = Readings {
            stick: Some(Room {
                writable: true,
                free: 12_400_000_000,
                total: 15_500_000_000,
            }),
            ..r
        };
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        let m = &v.meters[1];
        assert_eq!((m.0.as_str(), m.1.as_str()), ("Stick", "12.4 GB free"));
        assert!((m.2 - 0.2).abs() < 1e-3, "a fifth used: {}", m.2);
        assert_eq!(m.3, Tone::Good);
        assert_eq!(v.systems[2].line, "12.4 GB free on the stick");
        place.picked = System::Storage;
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        assert_eq!(
            v.numbers,
            [
                ("Takes recorded on".to_string(), "USB stick".to_string()),
                ("Free on the stick".to_string(), "12.4 GB".to_string()),
                ("The stick's size".to_string(), "15.5 GB".to_string()),
            ]
        );
        // Nearly full: the meter turns yellow with the problem.
        let mut b = board_with(&[Report::began(&kinds::STICK_NEARLY_FULL)], t);
        let later = t + Duration::from_secs(2);
        b.tick(later);
        let v = view(&b, &Watch::default(), &r, &mut place, later);
        assert_eq!(v.meters[1].3, Tone::Warn);
        // Takes recording on the SD card (S2b): the card's meter, words and
        // problem, never the stick's.
        let r = Readings { card: true, ..r };
        let v = view(&b, &Watch::default(), &r, &mut place, later);
        assert_eq!(v.meters[1].0, "Card");
        assert_eq!(
            v.meters[1].3,
            Tone::Good,
            "the stick's problem isn't the card's"
        );
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, later);
        assert_eq!(v.systems[2].line, "12.4 GB free on the SD card");
        assert_eq!(
            v.numbers[..2],
            [
                ("Takes recorded on".to_string(), "SD card".to_string()),
                ("Free on the SD card".to_string(), "12.4 GB".to_string()),
            ]
        );
        let mut b = board_with(&[Report::began(&kinds::CARD_NEARLY_FULL)], t);
        b.tick(later);
        let v = view(&b, &Watch::default(), &r, &mut place, later);
        assert_eq!(v.meters[1].3, Tone::Warn);
    }

    /// Storage with takes on the SD card (B2c, screens 7d and 7e): the
    /// recording room at the tracks armed, on the card and in memory, and
    /// what uses the card; nearly full says the minutes left.
    #[test]
    fn storage_says_the_recording_room_and_what_uses_the_card() {
        use crate::eject_card::Use;
        let t = Instant::now();
        let mut place = Place {
            picked: System::Storage,
            ..Place::default()
        };
        // 8 stereo tracks armed at 44.1 kHz: 2 822 400 bytes a second.
        let u = StorageUse {
            parts: Vec::new(),
            using: vec![
                Use::Recording {
                    track: "Vocals".into(),
                },
                Use::Playing {
                    track: "Keys".into(),
                    file: "Rhodes.wav".into(),
                },
            ],
            armed: 8,
            armed_bps: 2_822_400,
            memory_s: Some(7.5),
        };
        let r = Readings {
            card: true,
            card_open: true,
            stick: Some(Room {
                writable: true,
                free: 41_200_000_000,
                total: 63_900_000_000,
            }),
            storage: Some(u.clone()),
            ..Readings::default()
        };
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        assert_eq!(v.systems[2].line, "41.2 GB free on the SD card");
        assert_eq!(
            v.numbers,
            [
                ("Takes recorded on".to_string(), "SD card".to_string()),
                (
                    "Recording room, 8 tracks armed".to_string(),
                    "about 4 h 3 min on the card, 7 s a track in memory".to_string()
                ),
                (
                    "Using the card now".to_string(),
                    "Vocals recording, Keys playing".to_string()
                ),
                ("Free on the SD card".to_string(), "41.2 GB".to_string()),
                ("The SD card's size".to_string(), "63.9 GB".to_string()),
            ]
        );
        assert_eq!(v.foot, ["Eject card"]);
        // Nearly full: the minutes left at the tracks armed now.
        let r = Readings {
            stick: Some(Room {
                writable: true,
                free: 1_100_000_000,
                total: 63_900_000_000,
            }),
            ..r
        };
        let mut b = board_with(&[Report::began(&kinds::CARD_NEARLY_FULL)], t);
        let t = t + Duration::from_secs(2);
        b.tick(t);
        let v = view(&b, &Watch::default(), &r, &mut place, t);
        assert_eq!(
            v.cards[0].what,
            "About 6 minutes of recording are left on the SD card at the tracks armed now."
        );
        assert_eq!(
            v.numbers[1].1,
            "about 6 min on the card, 7 s a track in memory"
        );
        // Nothing armed: no room to give, and nearly full says the space.
        let r = Readings {
            storage: Some(StorageUse {
                armed: 0,
                armed_bps: 0,
                memory_s: None,
                using: Vec::new(),
                ..u
            }),
            ..r
        };
        let v = view(&b, &Watch::default(), &r, &mut place, t);
        assert_eq!(v.cards[0].what, "Less than 1 GB is left on the SD card.");
        assert_eq!(v.numbers.len(), 3);
    }

    /// The SD card came out while takes recorded on it (B2c, screens 6a
    /// and 6b): Storage says so on its line, where the takes go now and
    /// which wait for their part from the card; red once the stick
    /// couldn't take recording over.
    #[test]
    fn a_card_that_came_out_says_where_recording_went() {
        let t = Instant::now();
        let mut place = Place {
            picked: System::Storage,
            ..Place::default()
        };
        let r = Readings {
            stick: Some(Room {
                writable: true,
                free: 12_400_000_000,
                total: 15_900_000_000,
            }),
            storage: Some(StorageUse {
                parts: vec!["Vocals".into(), "Guitar".into()],
                armed: 2,
                armed_bps: 705_600,
                memory_s: Some(30.0),
                ..StorageUse::default()
            }),
            ..Readings::default()
        };
        let mut b = board_with(&[Report::began(&kinds::CARD_OUT)], t);
        let t = t + Duration::from_secs(2);
        b.tick(t);
        let v = view(&b, &Watch::default(), &r, &mut place, t);
        assert_eq!(v.systems[2].line, "SD card out · recording on the stick");
        assert_eq!(v.systems[2].tone, Some(Tone::Warn));
        assert_eq!(v.cards[0].title, "The SD card came out");
        assert_eq!(
            v.numbers,
            [
                (
                    "Takes recorded on".to_string(),
                    "USB stick, until the card is back".to_string()
                ),
                (
                    "Takes with a part on the card".to_string(),
                    "2: Vocals, Guitar".to_string()
                ),
                (
                    "Recording room, 2 tracks armed".to_string(),
                    "about 4 h 52 min on the stick, 30 s a track in memory".to_string()
                ),
                ("Free on the stick".to_string(), "12.4 GB".to_string()),
                ("The stick's size".to_string(), "15.9 GB".to_string()),
            ]
        );
        assert!(v.foot.is_empty(), "nothing to eject");
        // The stick couldn't take over: red, and no room to give.
        let mut b = board_with(&[Report::began(&kinds::CARD_OUT_STOPPED)], t);
        b.tick(t + Duration::from_secs(2));
        let v = view(
            &b,
            &Watch::default(),
            &r,
            &mut place,
            t + Duration::from_secs(2),
        );
        assert_eq!(v.systems[2].line, "SD card out · recording stopped");
        assert_eq!(v.systems[2].tone, Some(Tone::Bad));
        assert_eq!(
            v.numbers[..2],
            [
                (
                    "Takes recorded on".to_string(),
                    "none: the card is out and the stick is full".to_string()
                ),
                (
                    "Takes kept on the card".to_string(),
                    "2: Vocals, Guitar".to_string()
                ),
            ]
        );
        assert_eq!(v.numbers.len(), 4);
    }

    /// Sound's numbers say where the sound's time goes, engine by engine,
    /// under its share of the CPU.
    #[test]
    fn the_sounds_numbers_say_where_its_time_goes() {
        let mut place = Place::default();
        let r = Readings {
            cpu_pct: Some(41.0),
            engines: Some([24.4, 0.0, 0.3, 2.0, 6.0, 8.2]),
            ..Readings::default()
        };
        place.picked = System::Sound;
        let v = view(
            &Board::new(),
            &Watch::default(),
            &r,
            &mut place,
            Instant::now(),
        );
        let n: Vec<(&str, &str)> = v
            .numbers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            n,
            [
                ("The sound's share of the CPU", "41 %"),
                ("  The pads", "24 %"),
                ("  Synths", "none"),
                ("  The looper and line input", "under 1 %"),
                ("  Clips and the arp", "2 %"),
                ("  Mixing", "6 %"),
                ("  MPFree's own work", "8 %"),
            ]
        );
    }

    /// The tracks using the most come first under the CPU share, then the
    /// engines under "By part"; with no track listed the engines stand as
    /// before.
    #[test]
    fn the_sounds_numbers_list_the_tracks_using_the_most() {
        use crate::track_costs::Who;
        let mut place = Place {
            picked: System::Sound,
            ..Place::default()
        };
        let r = Readings {
            cpu_pct: Some(38.0),
            engines: Some([17.6, 4.9, 0.0, 1.2, 6.3, 8.1]),
            tracks: Some(vec![
                (Who::Track(2), "Track 3 · Drums".into(), 12.6),
                (Who::Kit(1), "Kit 2 · pads only".into(), 0.4),
            ]),
            ..Readings::default()
        };
        let v = view(
            &Board::new(),
            &Watch::default(),
            &r,
            &mut place,
            Instant::now(),
        );
        let n: Vec<(&str, &str)> = v
            .numbers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            n[..6],
            [
                ("The sound's share of the CPU", "38 %"),
                ("The tracks using the most", ""),
                ("  Track 3 · Drums", "13 %"),
                ("  Kit 2 · pads only", "under 1 %"),
                ("By part", ""),
                ("  The pads", "18 %"),
            ]
        );
        assert_eq!(n.len(), 11);
        // Nothing listed (nothing played): the engines as before.
        let r = Readings {
            tracks: Some(Vec::new()),
            ..r
        };
        let v = view(
            &Board::new(),
            &Watch::default(),
            &r,
            &mut place,
            Instant::now(),
        );
        assert_eq!(v.numbers.len(), 7);
        assert_eq!(v.numbers[1].0, "  The pads");
    }

    /// Phase 3: the MPC's temperature on the head against where it turns
    /// itself off, yellow while it is running hot, with the processor's
    /// speed on The MPC's line and its numbers.
    #[test]
    fn the_mpc_shows_its_temperature_and_its_speed() {
        let t = Instant::now();
        let mut place = Place::default();
        let mut heat = Heat {
            temp_c: Some(56.5),
            critical_c: Some(113.0),
            clock_mhz: Some(1608),
            top_mhz: Some(1608),
            full_mhz: Some(1608),
            slowed: Some(false),
        };
        let r = Readings {
            heat: Some(heat),
            ..Readings::default()
        };
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        let m = &v.meters[0];
        assert_eq!((m.0.as_str(), m.1.as_str()), ("Temp", "56 °C"));
        assert!((m.2 - 0.5).abs() < 1e-3, "half way to off: {}", m.2);
        assert_eq!(m.3, Tone::Good);
        assert_eq!(v.systems[8].line, "56 °C · full speed");
        place.picked = System::Mpc;
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        assert_eq!(
            v.numbers,
            [
                ("Temperature".to_string(), "56 °C".to_string()),
                ("It turns itself off at".to_string(), "113 °C".to_string()),
                ("Processor speed".to_string(), "1608 MHz".to_string()),
                ("Top speed".to_string(), "1608 MHz".to_string()),
            ]
        );
        // Slowed, and running hot: the meter
        // turns yellow, and the numbers say how far the speed came down.
        heat.top_mhz = Some(1200);
        heat.clock_mhz = Some(1200);
        heat.slowed = Some(true);
        let r = Readings {
            heat: Some(heat),
            ..r
        };
        let mut b = board_with(
            &[
                Report::began(&kinds::MPC_HOT),
                Report::began(&kinds::PROCESSOR_SLOWED),
            ],
            t,
        );
        let later = t + Duration::from_secs(2);
        b.tick(later);
        let v = view(&b, &Watch::default(), &r, &mut place, later);
        assert_eq!(v.meters[0].3, Tone::Warn);
        assert!(
            v.numbers.contains(&(
                "Top speed".to_string(),
                "1200 MHz, down from 1608".to_string()
            )),
            "{:?}",
            v.numbers
        );
        // A machine without the files: no meter, and The MPC just works.
        let r = Readings {
            heat: Some(Heat::default()),
            ..Readings::default()
        };
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        assert!(v.meters.is_empty());
        assert_eq!(v.systems[8].line, "Working");
    }

    /// The anchor mdBook gives a heading.
    fn slug(heading: &str) -> String {
        heading
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                ' ' => Some('-'),
                c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
                _ => None,
            })
            .collect()
    }

    /// Every kind has its entry in the manual's "When something goes
    /// wrong", under its title, at its anchor.
    #[test]
    fn every_problem_has_its_entry_in_the_manual() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/user/src/reference/when-something-goes-wrong.md"
        ))
        .expect("the manual's chapter");
        for k in kinds::ALL {
            assert!(text.contains(&format!("\n### {}\n", k.title)), "{}", k.id);
            assert_eq!(slug(k.title), k.manual, "{}", k.id);
            let label = match k.level {
                Level::Fail => "**Red.**",
                Level::Warn => "**Yellow.**",
                Level::Note => "**Note.**",
            };
            let entry = text
                .split(&format!("### {}\n", k.title))
                .nth(1)
                .unwrap_or_default();
            assert!(entry.trim_start().starts_with(label), "{}: {label}", k.id);
        }
    }

    #[test]
    fn a_red_problem_goes_on_the_hint_line_once_a_minute() {
        let t = Instant::now();
        let mut h = Hinted::default();
        assert_eq!(
            h.line(&kinds::SOUND_DROPOUT, false, t).as_deref(),
            Some("The sound dropped out. Tap the status chip to see why.")
        );
        assert_eq!(
            h.line(&kinds::SOUND_DROPOUT, false, t + Duration::from_secs(30)),
            None
        );
        assert!(
            h.line(&kinds::SAVE_FAILED, false, t).is_some(),
            "each kind its own minute"
        );
        assert!(h
            .line(&kinds::SOUND_DROPOUT, false, t + HINT_AGAIN)
            .is_some());
        assert_eq!(h.line(&kinds::PORT_MISSING, false, t), None, "yellow never");
        assert_eq!(h.line(&kinds::NO_SESSION, true, t), None, "an echo never");
    }

    /// The audio tracks rethink 5c.4 (board 6): Memory's line adds what
    /// the copies use; its card has the one budget, a share for each cache
    /// with its count, what is being made now and whose; another system
    /// has no card.
    #[test]
    fn memory_says_what_the_copies_use_and_its_card_has_each_share() {
        let t = Instant::now();
        let mut shares = [(0, 0); 4];
        shares[Cache::Tracks as usize] = (54_000_000, 6_000_000);
        shares[Cache::Warps as usize] = (22_000_000, 3_000_000);
        shares[Cache::Looper as usize] = (4_000_000, 0);
        let made = Made {
            total: 200_000_000,
            shares,
            tracks: AudioCopies {
                held: 12,
                playing: 3,
                making: 1,
                whose: vec!["Vocal".into()],
            },
            warps: (9, 1),
            loops: (2, 1),
        };
        let r = Readings {
            ram_pct: Some(41.0),
            free: Some(1_100_000_000),
            made: Some(made.clone()),
            ..Readings::default()
        };
        let mut place = Place {
            picked: System::Memory,
            ..Place::default()
        };
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        assert_eq!(v.systems[1].line, "41 % used · 1.1 GB free · copies 89 MB");
        let m = v.made.expect("Memory's card");
        assert_eq!((m.used.as_str(), m.of.as_str()), ("89 MB", "of 200 MB"));
        let lines: Vec<(&str, &str, &str)> = m
            .shares
            .iter()
            .map(|s| (s.name.as_str(), s.size.as_str(), s.note.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (
                    "Audio tracks: tempo copies",
                    "54 MB",
                    "12 copies · 3 playing"
                ),
                ("Sampler: Warps", "22 MB", "9 regions"),
                ("Looper: tempo copies", "4 MB", "2 loops · 1 playing"),
                ("Being made now", "9 MB", "2 jobs: Vocal, 1 pad"),
            ]
        );
        assert!((m.shares[0].part - 0.27).abs() < 1e-6);
        // A loop's copy under way is a job too.
        let mut making = made.clone();
        making.shares[Cache::Looper as usize].1 = 1_000_000;
        let now = made_audio(&making).shares.pop().unwrap();
        assert_eq!(
            (now.size.as_str(), now.note.as_str()),
            ("10 MB", "3 jobs: Vocal, 1 pad, a loop")
        );
        // Nothing made: no words on Memory's line, each share none.
        let empty = Made {
            total: 200_000_000,
            ..Made::default()
        };
        let r = Readings {
            made: Some(empty.clone()),
            ..r
        };
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        assert_eq!(v.systems[1].line, "41 % used · 1.1 GB free");
        let notes: Vec<String> = made_audio(&empty)
            .shares
            .into_iter()
            .map(|s| s.note)
            .collect();
        assert_eq!(notes, ["none", "none", "none", "nothing"]);
        // Another system: no card.
        place.picked = System::Sound;
        let v = view(&Board::new(), &Watch::default(), &r, &mut place, t);
        assert!(v.made.is_none());
    }
}
