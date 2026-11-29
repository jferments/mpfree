//! The grain voice: schedules grains and mixes them.

use crate::buffer::{Aim, GrainSource};
use crate::filter::{GrainFilter, Svf};
use crate::motion::{env_level, moved, GrainEnv, GrainLfo, LfoState, MotionTarget};
use crate::quality::{Quality, Stage, RUN};
use crate::rng::Rng;
use crate::window::{Window, WindowTable};

/// Grains one voice can play at once.
pub const MAX_GRAINS: usize = 64;
/// Window tables a voice keeps ([`GrainVoice::set_params`]): a new shape
/// goes into one no grain reads, so every grain keeps the window it started
/// with, playing or fading out under a hit, until it ends.
pub const WINDOWS: usize = 4;
/// A voice renders in parts of at most this many frames, through its own
/// scratch buffers (see [`GrainVoice::render`], "Level").
const PART: usize = 64;
// The quality stage takes a part at a time.
const _: () = assert!(PART <= RUN);
/// How fast the voice follows how its grains add up (one-pole, seconds).
const COHERENCE_SECS: f64 = 0.05;
/// How fast the floor under the level's divisor rises (seconds). It falls
/// over a quarter of a grain, so a cloud's first grains, and grains cut
/// short by a live buffer that has only just started, keep their windows.
const FLOOR_SECS: f64 = 0.01;
/// The floor in a dense cloud: below it, a lone grain's window shows again.
const FLOOR_DENSE: f32 = 0.3;
/// The smoothed window power a voice needs before it judges coherence.
const COVER: f32 = 0.25;
/// Coherence is measured in one part of every this many (parts are
/// counted on the voice's own clock), which keeps most grain frames to
/// the four sums the level needs.
const MEASURE_EVERY: u64 = 4;
/// Grains one voice aims to keep alive at most: when a cloud wants more
/// (a long size at a high density) the gaps widen to fit, so it thins
/// evenly instead of skipping grains at random. Under [`MAX_GRAINS`] by
/// enough that random timing's shorter gaps rarely reach the cap.
const CAP_FIT: f64 = 54.0;
/// A cloud starts with about this many grains under way (or fewer, as its
/// density sets): enough to sound at its level at once, without the cost
/// of the whole cloud for a short hit.
const START_GRAINS: f64 = 8.0;
/// A cloud that starts already running fades in over this long, so its
/// first frame doesn't click (seconds).
const START_FADE_SECS: f64 = 0.004;
/// Mixed into the seed of the timing's own random sequence, so timing
/// draws never shift the other parameters' draws (and timing 0 plays
/// exactly as before it existed).
const TIMING_SEED: u64 = 0x7A3E_D1CE_0F7E_57A3;
/// Mixed into the seed of the size and level variation's own random
/// sequence, for the same reason: with no variation a cloud plays exactly
/// as before variation existed.
const VARY_SEED: u64 = 0x5EED_0B1A_C0DE_2611;
/// Mixed into the seed of the LFO's own random sequence (its Hold and
/// Drift values), for the same reason.
const LFO_SEED: u64 = 0x1F0D_5EED_0A7E_B3B3;
/// The per-grain filter's cutoff spray has a random sequence of its own,
/// so turning it on leaves every other draw where it was.
const FILTER_SEED: u64 = 0xF117_E25E_ED00_C4C4;
/// Steady Stretch (sampler plan step 19): how far either side of its
/// place a grain may start to follow on from the grain before (seconds:
/// half a cycle of a 62 Hz note).
const ALIGN_SECS: f64 = 0.008;
/// The search's coarse step, in frames of the source, at 11,025 frames a
/// second (4 at 44.1 kHz): the search looks at every this many frames,
/// then every frame around the best.
const ALIGN_RATE: u32 = 5_512;
/// The coarse search's offsets either side, and the stretch of sound it
/// compares (both in coarse steps: ALIGN_SECS at ALIGN_RATE).
const ALIGN_STEPS: usize = 44;
const _: () = assert!(ALIGN_STEPS == (ALIGN_SECS * ALIGN_RATE as f64) as usize);
/// A grain varied all the way down in level (`Params::level_spray` 1) is
/// this many decibels down.
const LEVEL_SPRAY_DB: f32 = 24.0;

/// A grain stopped at a hit shorter than this much of its size is not
/// made (see [`GrainVoice::render`], "Hits").
const MIN_CUT: f64 = 0.25;

/// How fast the grains playing fade as a hit starts.
const HIT_FADE_SECS: f64 = 0.003;

/// The widest [`Params::width`]: a stereo grain's sides twice as loud
/// against its middle.
pub const MAX_WIDTH: f32 = 2.0;

/// A grain's [`Grain::cross`] for a source `src` and the settings `p`.
fn cross<S: GrainSource>(src: &S, p: &Params) -> f32 {
    if src.channels() > 1 {
        (1.0 - p.width.clamp(0.0, MAX_WIDTH)) * 0.5
    } else {
        0.0
    }
}

/// How [`Params::spray`] spreads grains around the position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SprayShape {
    /// Anywhere in the spray's range, as likely at its edges as at the
    /// position.
    #[default]
    Even,
    /// Most grains near the position and a few far out (the offset is the
    /// even draw cubed): a focused cloud with stray grains.
    Peaked,
}

/// Locks density and size to the tempo. Grains then start on exact frames
/// of the transport's timeline, so a synced cloud stays on the grid however
/// the audio is cut into periods.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TempoSync {
    /// Output frames per beat (60 × rate / BPM).
    pub frames_per_beat: f64,
    /// Grains per beat (4 = sixteenths). `None` keeps `Params::density`.
    pub grains_per_beat: Option<f32>,
    /// Grain length in beats. `None` keeps `Params::size_ms`.
    pub size_beats: Option<f32>,
}

/// Everything a performer can turn. Out-of-range values are clamped when
/// grains are made, so any value is safe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Where grains read, 0 to 1 across the source's span.
    pub position: f32,
    /// Random offset of each grain's start, 0 to 1 of the span.
    pub spray: f32,
    /// Grain length, 1 ms to 4 s (the design's range is 2 ms to 2 s).
    pub size_ms: f32,
    /// Grains per second, 0.1 to 1000.
    pub density: f32,
    /// Semitones, ±48.
    pub pitch: f32,
    /// Random pitch per grain, ± this many semitones (0 to 24).
    pub pitch_spray: f32,
    /// Allowed semitones as a 12-bit mask relative to the sample's own pitch
    /// (bit 0 is the original pitch). 0 turns quantising off.
    /// `0b1010_1011_0101` is a major scale.
    pub scale: u16,
    /// How fast the reading position moves through the source: 1 is the
    /// original speed, 0 frozen, negative backwards (−4 to 4).
    pub scan: f32,
    pub window: Window,
    /// Chance that a grain plays backwards, 0 to 1.
    pub reverse: f32,
    /// Random pan per grain, 0 (centre) to 1 (anywhere): Pan spray on the
    /// screen.
    pub spread: f32,
    /// How wide each grain of a stereo source is: 0 mono, 1 as recorded,
    /// up to 2 (its sides twice as loud against its middle). A mono source
    /// has no width; it is left as it is (sampler step 21).
    pub width: f32,
    /// Linear output gain.
    pub gain: f32,
    /// The tempo (BPM) the source was played at, for a stretch that keeps
    /// time: with a tempo set on the voice ([`GrainVoice::set_tempo`]) the
    /// scan moves the transport's tempo over this times as fast, so scan 1
    /// plays the source in time at any tempo. None: the scan is as set.
    pub scan_tempo: Option<f32>,
    pub sync: Option<TempoSync>,
    /// How the gaps between grains vary, 0 to 1: 0 regular (every gap one
    /// density period: grains in lockstep, which buzzes at the grain rate
    /// and makes a frozen cloud comb, its level rising and falling with
    /// the density; each grain starts at its exact time, between two
    /// frames if it falls there, so the rate is exact and a cloud of short
    /// grains can play a tone at the density), up to 1 random (each gap anywhere from none to two
    /// periods). The density on average is the same at any setting.
    /// Synced density keeps its grains on the beat grid and ignores it.
    pub timing: f32,
    /// How each grain's length varies, 0 to 1: at 1 a grain is anywhere
    /// from half to twice the size (2^(±1), even in octaves). The cloud
    /// keeps its density.
    pub size_spray: f32,
    /// How each grain's level varies, 0 to 1: at 1 a grain is anywhere from
    /// its full level to 24 dB down (even in decibels). The cloud as a
    /// whole keeps its level (see [`GrainVoice::render`], "Level"), so
    /// variation changes its texture, with some grains standing out.
    pub level_spray: f32,
    /// How the position spray spreads grains: evenly, or peaked at the
    /// position.
    pub spray_shape: SprayShape,
    /// The voice's LFO, moving one setting (see [`crate::motion`]).
    pub lfo: GrainLfo,
    /// The voice's movement envelope, moving one setting from the voice's
    /// start (see [`crate::motion`]).
    pub env: GrainEnv,
    /// Each grain's own filter, set when it is born (see
    /// [`crate::filter`]). Off by default.
    pub filter: GrainFilter,
    /// How the cloud is coloured on its way out: Clean (the default, as
    /// it is), Tape or Lo-fi ([`crate::quality`]).
    pub quality: Quality,
    /// Steady stretch (sampler plan step 19): each new grain reading
    /// forward, without spray, starts up to 8 ms either side of its place
    /// where it best follows on from the youngest grain playing, so a
    /// slowed or sped-up pitched sound doesn't phase. Only while the
    /// grains read at another speed than the scan moves. Off by default.
    pub align: bool,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            position: 0.0,
            spray: 0.0,
            size_ms: 80.0,
            density: 25.0,
            pitch: 0.0,
            pitch_spray: 0.0,
            scale: 0,
            scan: 0.0,
            window: Window::Hann,
            reverse: 0.0,
            spread: 0.0,
            width: 1.0,
            gain: 1.0,
            scan_tempo: None,
            sync: None,
            timing: 0.3,
            size_spray: 0.0,
            level_spray: 0.0,
            spray_shape: SprayShape::Even,
            lfo: GrainLfo::default(),
            env: GrainEnv::default(),
            filter: GrainFilter::default(),
            quality: Quality::Clean,
            align: false,
        }
    }
}

/// A cap on grains alive at once, shared by every voice the audio thread
/// renders, so the period's cost is bounded however many voices play.
/// Voices count their grains in as they start and out as they end; a voice
/// that is dropped while playing must be [`GrainVoice::kill`]ed first, or
/// its grains stay counted.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub limit: usize,
    live: usize,
    /// Grains refused by this budget since it was made: it was full, or
    /// the voice had its share of it ([`GrainVoice::set_share`]).
    pub skipped: u64,
}

impl Budget {
    pub fn new(limit: usize) -> Self {
        Budget {
            limit,
            live: 0,
            skipped: 0,
        }
    }
    /// Grains alive now across the voices using this budget.
    pub fn live(&self) -> usize {
        self.live
    }
}

/// Counters a UI or test can read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub spawned: u64,
    /// Grains not made because the voice or the budget was full.
    pub skipped: u64,
    pub active: usize,
    pub peak_active: usize,
    /// True while the cloud wants more grains than a voice keeps
    /// ([`GrainVoice`] then spaces them out to fit, keeping the level).
    pub thinned: bool,
    /// New window shapes that waited for a table to free, all
    /// [`WINDOWS`] being read by grains still playing (new grains kept
    /// the newest shape meanwhile).
    pub window_waits: u64,
    /// Grains not made because the voice had its share of the budget
    /// ([`GrainVoice::set_share`]; counted in `skipped` too).
    pub held_back: u64,
    /// Grains ended early, fading over a few milliseconds along their own
    /// windows, to make room for others ([`GrainVoice::fade_oldest`]).
    pub faded: u64,
}

/// One grain, for drawing the cloud.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GrainView {
    /// Reading position, 0 to 1 across the span.
    pub position: f32,
    /// The window's current value, 0 to 1.
    pub level: f32,
    pub reverse: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Grain {
    pos: f64,
    inc: f64,
    age: u32,
    len: u32,
    dphase: f32,
    /// Where the window was at its first frame: a grain due between two
    /// frames starts that part of a frame in (0 for most grains).
    phase0: f32,
    /// The grain's own level, before its pan.
    lvl: f32,
    /// Left and right pan gains.
    pl: f32,
    pr: f32,
    /// How much of each side of a stereo read goes to the other, from
    /// [`Params::width`]: (1 - width) / 2, so 0 as recorded, 0.5 mono and
    /// -0.5 twice as wide. Always 0 for a mono source.
    cross: f32,
    /// How the source reads it ([`GrainSource::aim`]).
    aim: Aim,
    /// Its own filter, when the voice's is on as it is born.
    filtered: bool,
    svf: Svf,
    /// The window table it reads, for its whole life
    /// ([`GrainVoice::set_params`]).
    win: u8,
}

/// What a part's grains add up to, frame by frame, before the level is
/// set: the left and right sums, the sum of the grains' window levels, the
/// sum of their squares, and the sum of each grain's own power.
#[derive(Clone, Debug)]
struct Scratch {
    l: [f32; PART],
    r: [f32; PART],
    s1: [f32; PART],
    s2: [f32; PART],
    q: [f32; PART],
}

impl Scratch {
    fn new() -> Self {
        Scratch {
            l: [0.0; PART],
            r: [0.0; PART],
            s1: [0.0; PART],
            s2: [0.0; PART],
            q: [0.0; PART],
        }
    }

    fn clear(&mut self, m: usize, measure: bool) {
        self.l[..m].fill(0.0);
        self.r[..m].fill(0.0);
        self.s1[..m].fill(0.0);
        self.s2[..m].fill(0.0);
        if measure {
            self.q[..m].fill(0.0);
        }
    }
}

/// The next gap, in density periods, for `timing` (0 to 1) and a uniform
/// draw `u` in [0, 1): anywhere from `1 - timing` to `1 + timing`, so the
/// average stays one period.
fn gap_factor(timing: f32, u: f32) -> f64 {
    let t = if timing.is_finite() {
        timing.clamp(0.0, 1.0)
    } else {
        0.0
    };
    f64::from(1.0 + t * (2.0 * u - 1.0))
}

/// A grain's offset from the position, in −1 to 1 of the spray, for an
/// even draw `r` in −1 to 1.
fn spray_draw(shape: SprayShape, r: f32) -> f32 {
    match shape {
        SprayShape::Even => r,
        SprayShape::Peaked => r * r * r,
    }
}

/// Decibels as a gain.
fn db_gain(db: f32) -> f32 {
    (db * (std::f32::consts::LN_10 / 20.0)).exp()
}

/// The floor under the level's divisor for an overlap: 1 for a sparse
/// cloud (each grain keeps its window and its level), [`FLOOR_DENSE`] from
/// overlap 2 (the cloud is held at its source's level), a line between.
/// `rms` is the grains' RMS level ([`level_rms`]): grains varied in level
/// are quieter on average, so a dense cloud's floor comes down with them,
/// or it would hold a dense cloud of them under its source's level.
fn floor_for(overlap: f64, rms: f32) -> f32 {
    let o = overlap as f32;
    let dense = FLOOR_DENSE * rms;
    if o <= 1.0 {
        1.0
    } else if o >= 2.0 {
        dense
    } else {
        1.0 - (o - 1.0) * (1.0 - dense)
    }
}

/// The RMS of grain levels varied evenly in decibels from 0 to
/// `level_spray` × [`LEVEL_SPRAY_DB`] down: 1 with no variation, 0.42 at
/// full.
fn level_rms(level_spray: f32) -> f32 {
    let d = LEVEL_SPRAY_DB * level_spray.clamp(0.0, 1.0);
    if d.is_nan() || d < 1e-3 {
        return 1.0;
    }
    // The mean of 10^(-x/10) for x even in 0 to d.
    let k = d / 10.0 * std::f32::consts::LN_10;
    ((1.0 - (-k).exp()) / k).sqrt()
}

/// One-pole coefficient for a time constant.
fn coefficient(secs: f64, rate: u32) -> f32 {
    (1.0 - (-1.0 / (secs * f64::from(rate))).exp()) as f32
}

/// Zero for anything too small to matter, so the averages never decay
/// into denormals.
#[inline]
fn settle(x: f32) -> f32 {
    if x < 1e-20 {
        0.0
    } else {
        x
    }
}

/// One granular voice: a fixed array of grains, a scheduler and a seeded
/// generator. Make it off the audio thread; every method after that is
/// real-time safe.
#[derive(Clone, Debug)]
pub struct GrainVoice {
    out_rate: u32,
    /// The settings as set ([`GrainVoice::set_params`]).
    params: Params,
    /// The settings the grains are made with: as set, moved by the LFO and
    /// the envelope (see [`crate::motion`]).
    moved: Params,
    /// The LFO's place and random values, and its value and the
    /// envelope's level at the start of this part.
    lfo: LfoState,
    lfo_value: f32,
    env_value: f32,
    /// Voice clock frames: the voice's start, and when the LFO was last
    /// moved on.
    started: u64,
    motion_at: u64,
    /// The window tables. New grains read `windows[win]`; a grain keeps
    /// its table until it ends, and a table is written only while no grain
    /// reads it (`users`, playing and fading grains). `wanted` is a shape
    /// waiting for a table to free.
    windows: [WindowTable; WINDOWS],
    users: [u16; WINDOWS],
    win: u8,
    wanted: Option<Window>,
    grains: [Grain; MAX_GRAINS],
    active: usize,
    /// Grains fading out under a hit (see [`GrainVoice::render`], "Hits"),
    /// at the level they had: outside the level's sums, so the hit plays
    /// at its own.
    fading: [Grain; MAX_GRAINS],
    fading_n: usize,
    rng: Rng,
    /// The timing's own random sequence (see [`TIMING_SEED`]).
    trng: Rng,
    /// The size and level variation's own (see [`VARY_SEED`]).
    vrng: Rng,
    /// The filter's cutoff spray's own (see [`FILTER_SEED`]).
    frng: Rng,
    /// The gap to the next free-running grain, in density periods.
    gap: f64,
    /// Set by [`GrainVoice::start`]: the next grain comes with the ones a
    /// running cloud would have, part-way through their windows.
    prefill: bool,
    /// How long the grains can be (output frames): the size, or shorter
    /// when a grain at the cloud's pitch would read past the source's
    /// span. What the cap's fit and the running start go by.
    fit_size: f64,
    /// Frames left of the fade-in after a prefilled start, and its length.
    fade_left: u32,
    fade_len: u32,
    /// Output frames rendered.
    clock: u64,
    /// Voice clock frame of the next free-running grain.
    next_at: f64,
    last_spawn: f64,
    spawning: bool,
    /// How far scanning has moved the reading position, in source frames.
    scan_offset: f64,
    span: (i64, i64),
    stats: Stats,
    /// The last hit a grain was started on (see [`GrainVoice::render`],
    /// "Hits"): its frame in the source, and the voice clock's frame.
    last_hit: Option<(f64, u64)>,
    /// The transport's frames per beat, set by [`GrainVoice::set_tempo`]:
    /// a synced cloud follows it in place of its own `frames_per_beat`.
    beat: Option<f64>,
    sc: Scratch,
    /// Smoothed: the output's power, the grains' own powers summed, the
    /// window sum squared and the window powers summed.
    ey: f32,
    eq: f32,
    es1: f32,
    es2: f32,
    /// How far the grains add in step (1) rather than as unrelated
    /// sounds (0): judged from those averages every 8 frames
    /// (`coherence_to`), and glided to every frame, so the level never
    /// steps.
    coherence: f32,
    coherence_to: f32,
    /// The floor under the level's divisor, gliding to [`floor_for`] the
    /// overlap while grains are made and to 1 after.
    floor: f32,
    /// The averages' coefficient (per measured frame) and the coherence
    /// glide's (per frame).
    k_measure: f32,
    k_coherence: f32,
    k_floor: f32,
    /// The floor's falling coefficient and the grain size it was made for.
    k_floor_down: f32,
    k_floor_size: f64,
    /// The quality mode's stage on the way out ([`Params::quality`]).
    stage: Stage,
    /// The most grains it may keep alive at once: its share of the budget
    /// ([`GrainVoice::set_share`]), [`MAX_GRAINS`] unless the budget is
    /// crowded.
    share: usize,
}

impl GrainVoice {
    pub fn new(out_rate: u32, seed: u64) -> Self {
        let params = Params::default();
        GrainVoice {
            out_rate: out_rate.max(1),
            params,
            moved: params,
            lfo: LfoState::new(Rng::new(seed ^ LFO_SEED)),
            lfo_value: 0.0,
            env_value: 0.0,
            started: 0,
            motion_at: 0,
            windows: std::array::from_fn(|_| WindowTable::new(params.window)),
            users: [0; WINDOWS],
            win: 0,
            wanted: None,
            grains: [Grain::default(); MAX_GRAINS],
            active: 0,
            fading: [Grain::default(); MAX_GRAINS],
            fading_n: 0,
            rng: Rng::new(seed),
            trng: Rng::new(seed ^ TIMING_SEED),
            vrng: Rng::new(seed ^ VARY_SEED),
            frng: Rng::new(seed ^ FILTER_SEED),
            gap: 1.0,
            prefill: false,
            fit_size: 2.0,
            fade_left: 0,
            fade_len: ((START_FADE_SECS * f64::from(out_rate.max(1))) as u32).max(1),
            clock: 0,
            next_at: 0.0,
            last_spawn: 0.0,
            spawning: false,
            scan_offset: 0.0,
            span: (0, 0),
            stats: Stats::default(),
            last_hit: None,
            beat: None,
            sc: Scratch::new(),
            ey: 0.0,
            eq: 0.0,
            es1: 0.0,
            es2: 0.0,
            coherence: 0.0,
            coherence_to: 0.0,
            floor: 1.0,
            k_measure: coefficient(COHERENCE_SECS / MEASURE_EVERY as f64, out_rate.max(1)),
            k_coherence: coefficient(COHERENCE_SECS, out_rate.max(1)),
            k_floor: coefficient(FLOOR_SECS, out_rate.max(1)),
            k_floor_down: coefficient(FLOOR_SECS, out_rate.max(1)),
            k_floor_size: 0.0,
            stage: Stage::new(out_rate),
            share: MAX_GRAINS,
        }
    }

    /// The most grains it may keep alive at once from now on: its share of
    /// a crowded budget (the sampler plan's step 9). Under [`MAX_GRAINS`]
    /// the cloud thins evenly, its gaps widening to fit as for
    /// [`CAP_FIT`], at the same level; grains already playing finish, so a
    /// share smaller than what it has only slows its new grains. At 0 it
    /// makes no new grains and finishes the ones it has. [`MAX_GRAINS`]
    /// (or more) is no share at all: it plays as it always did.
    pub fn set_share(&mut self, grains: usize) {
        self.share = grains.min(MAX_GRAINS);
    }

    /// Its share ([`GrainVoice::set_share`]).
    pub fn share(&self) -> usize {
        self.share
    }

    /// Grains alive now: playing, and fading under a hit.
    pub fn alive(&self) -> usize {
        self.active + self.fading_n
    }

    /// About how many grains it would keep alive at its settings with no
    /// share holding it back: none once it stops making them (its grains
    /// finish), else its overlap (the density by its grains' size, as last
    /// fitted) with the headroom random timing needs, at most
    /// [`MAX_GRAINS`].
    pub fn wants(&self) -> usize {
        if !self.spawning {
            return 0;
        }
        let gap = self
            .sync_interval()
            .unwrap_or(f64::from(self.out_rate) / self.density().max(1e-9));
        let overlap = (self.fit_size / gap.max(1.0)).min(CAP_FIT);
        ((overlap * MAX_GRAINS as f64 / CAP_FIT).ceil() as usize + 1).min(MAX_GRAINS)
    }

    /// About how many grains it will have alive `frames` from now with no
    /// share holding it back: those alive now and those it starts
    /// meanwhile, at most what it [wants](GrainVoice::wants). A new hit
    /// asks for this rather than all it will ever want, so a few hits at
    /// once don't take every grain for their first moments.
    pub fn wants_within(&self, frames: u64) -> usize {
        let wants = self.wants();
        if wants == 0 {
            return 0;
        }
        let gap = self.sync_interval().unwrap_or_else(|| {
            (f64::from(self.out_rate) / self.density().max(1e-9)).max(self.fit_size / CAP_FIT)
        });
        let starts = (frames as f64 / gap.max(1.0)).ceil() as usize + 1;
        (self.alive() + starts).min(wants)
    }

    /// Output frames since it last started ([`GrainVoice::start`]): how
    /// long the cloud has played.
    pub fn played(&self) -> u64 {
        self.clock.saturating_sub(self.started)
    }

    /// Grains alive now that end within `frames`: playing, and fading
    /// under a hit or to make room.
    pub fn ending(&self, frames: u32) -> usize {
        let soon = |g: &&Grain| g.len.saturating_sub(g.age) <= frames;
        self.grains[..self.active].iter().filter(soon).count()
            + self.fading[..self.fading_n].iter().filter(soon).count()
    }

    /// Ends up to `n` of its grains early, the oldest first, each fading
    /// out over `frames` along the rest of its own window (one still
    /// rising from where its falling side has the same level), as grains
    /// do under a hit: never cut. A grain already ending within `frames`
    /// is left as it is and not counted. They stay counted in the budget
    /// until they end. Returns how many it ended.
    pub fn fade_oldest(&mut self, n: usize, frames: u32) -> usize {
        let f = frames.max(2);
        let mut done = 0;
        while done < n {
            // The oldest grain not ending within `f` yet.
            let mut oldest: Option<usize> = None;
            for (i, g) in self.grains[..self.active].iter().enumerate() {
                if g.len.saturating_sub(g.age) > f
                    && oldest.is_none_or(|o| g.age > self.grains[o].age)
                {
                    oldest = Some(i);
                }
            }
            let Some(i) = oldest else { break };
            let peak = self.windows[usize::from(self.grains[i].win)].peak();
            let g = &mut self.grains[i];
            let now = g.age as f32 * g.dphase + g.phase0;
            let q = if now < peak {
                peak + (peak - now) * (1.0 - peak) / peak
            } else {
                now
            };
            g.dphase = (1.0 - q) / f as f32;
            g.phase0 = q - g.age as f32 * g.dphase;
            g.len = g.age + f;
            done += 1;
        }
        self.stats.faded += done as u64;
        done
    }

    /// The most grains it aims to keep alive, for the even thinning: as
    /// [`CAP_FIT`] is to [`MAX_GRAINS`], so its share is to this. With no
    /// share at all it keeps its usual gaps, every grain held back, so it
    /// starts again at once when a share comes back.
    fn cap_fit(&self) -> f64 {
        if self.share >= MAX_GRAINS || self.share == 0 {
            CAP_FIT
        } else {
            (self.share as f64 * CAP_FIT / MAX_GRAINS as f64).max(1.0)
        }
    }

    /// The tempo a synced cloud follows, as output frames per beat (60 ×
    /// rate / BPM), whatever its [`TempoSync::frames_per_beat`] says: a
    /// player sets it from the transport, so a tempo change moves the
    /// grains at once. Ignored unless finite and at least one frame.
    pub fn set_tempo(&mut self, frames_per_beat: f64) {
        if frames_per_beat.is_finite() && frames_per_beat >= 1.0 {
            self.beat = Some(frames_per_beat);
        }
    }

    /// The tempo sync in force: the params', at the tempo set.
    fn sync(&self) -> Option<TempoSync> {
        let mut s = self.moved.sync?;
        if let Some(b) = self.beat {
            s.frames_per_beat = b;
        }
        Some(s)
    }

    /// The settings as set.
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// The settings the next grains are made with: as set, moved by the
    /// LFO and the envelope as they are now.
    pub fn moved_params(&self) -> &Params {
        &self.moved
    }

    /// New grains take window `shape`: from a table that holds it already,
    /// else written into the table new grains read if no grain reads it,
    /// else into a free one; with every table read, it waits (counted).
    fn set_window(&mut self, shape: Window) {
        if let Some(j) = (0..WINDOWS).find(|&j| self.windows[j].shape() == shape) {
            self.win = j as u8;
            self.wanted = None;
            return;
        }
        let w = usize::from(self.win);
        let free = if self.users[w] == 0 {
            Some(w)
        } else {
            (0..WINDOWS).find(|&j| self.users[j] == 0)
        };
        match free {
            Some(j) => {
                self.windows[j].set(shape);
                self.win = j as u8;
                self.wanted = None;
            }
            None => {
                if self.wanted != Some(shape) {
                    self.stats.window_waits += 1;
                }
                self.wanted = Some(shape);
            }
        }
    }

    /// The table a grain born now reads: a shape waiting gets a table as
    /// soon as one is free.
    fn window_now(&mut self) -> usize {
        if let Some(shape) = self.wanted {
            if let Some(j) = (0..WINDOWS).find(|&j| self.users[j] == 0) {
                self.windows[j].set(shape);
                self.win = j as u8;
                self.wanted = None;
            }
        }
        usize::from(self.win)
    }

    /// Every grain is gone: no table is read.
    fn drop_grains(&mut self, budget: &mut Budget) {
        budget.live = budget.live.saturating_sub(self.active + self.fading_n);
        self.active = 0;
        self.fading_n = 0;
        self.users = [0; WINDOWS];
        self.stats.active = 0;
    }

    /// Takes effect for the next grain; grains already playing finish as
    /// they started. A new window shape goes into one of the [`WINDOWS`]
    /// tables no grain reads (1025 values), so grains playing or fading
    /// keep theirs; with all of them read, new grains keep the newest
    /// shape until one frees, at most a grain's length later, and the
    /// latest shape asked for wins ([`Stats::window_waits`]).
    /// The LFO and the envelope move the new settings by as much as they
    /// moved the old (they move on at the next part of the voice's clock).
    /// A new quality mode crossfades from the old over 10 ms while the
    /// voice plays, and takes over at once while it is silent.
    pub fn set_params(&mut self, p: Params) {
        self.params = p;
        self.set_window(p.window);
        // A silent voice switches at once; one playing crossfades.
        if self.is_active() {
            self.stage.set(p.quality);
        } else {
            self.stage.jump(p.quality);
        }
        self.apply_motion();
    }

    /// Restarts the random sequence.
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
        self.trng = Rng::new(seed ^ TIMING_SEED);
        self.vrng = Rng::new(seed ^ VARY_SEED);
        self.frng = Rng::new(seed ^ FILTER_SEED);
        self.lfo = LfoState::new(Rng::new(seed ^ LFO_SEED));
    }

    /// Moves the LFO on to the voice's clock, takes its value and the
    /// envelope's level, and moves the settings by them.
    fn tick_motion(&mut self) {
        let rate = f64::from(self.out_rate);
        let lfo = self.params.lfo;
        let period = match lfo.beats {
            Some(b) if b.is_finite() && b > 0.0 => {
                f64::from(b.clamp(1.0 / 64.0, 256.0)) * self.beat.unwrap_or(rate * 0.5)
            }
            _ => rate / f64::from(lfo.rate_hz.clamp(0.01, 40.0)),
        };
        self.lfo
            .advance((self.clock - self.motion_at) as f64 / period.max(1.0));
        self.motion_at = self.clock;
        self.lfo_value = if lfo.target == MotionTarget::Off {
            0.0
        } else {
            self.lfo.value(lfo.shape)
        };
        let env = self.params.env;
        self.env_value = if env.target == MotionTarget::Off {
            0.0
        } else {
            env_level(&env, self.clock - self.started, self.out_rate)
        };
        self.apply_motion();
    }

    /// The settings as set, moved by the LFO's value and the envelope's
    /// level as they last were.
    fn apply_motion(&mut self) {
        let mut p = self.params;
        let (lfo, env) = (p.lfo, p.env);
        moved(
            &mut p,
            lfo.target,
            lfo.depth.clamp(-1.0, 1.0) * self.lfo_value,
        );
        moved(
            &mut p,
            env.target,
            env.depth.clamp(-1.0, 1.0) * self.env_value,
        );
        self.moved = p;
    }

    /// Starts making grains, the first at the start of the next render.
    /// Scanning restarts from `position`. The cloud starts already running:
    /// with the first grain come a few that would be playing had it been
    /// running for a grain's length (up to 8, each part-way through its
    /// window, reading on from where the scan was then, never wrapped round
    /// the span), and the voice fades in over 4 ms, so
    /// a cloud speaks at its level at once at any size and fills in to its
    /// density over the next grain (a slow swell is the amp envelope's
    /// attack). A start on a hit (see [`GrainVoice::render`], "Hits") has
    /// only the hit's grain. The LFO and the envelope start again.
    pub fn start(&mut self) {
        // The LFO and the envelope start again.
        self.lfo.restart();
        self.started = self.clock;
        self.motion_at = self.clock;
        self.tick_motion();
        self.spawning = true;
        self.prefill = true;
        // A cloud starts unshared, until the budget is shared out again.
        self.share = MAX_GRAINS;
        self.next_at = self.clock as f64;
        self.last_spawn = self.clock as f64;
        self.scan_offset = 0.0;
        self.last_hit = None;
        // Until the cloud has played long enough to tell, guess how its
        // grains add from the settings: in step only when every grain
        // reads the same audio as the one before it at the same moment.
        let p = &self.moved;
        let ratio = (p.pitch.clamp(-48.0, 48.0) / 12.0).exp2();
        // Steady stretch (step 19) puts grains in step at any scan where
        // the sound allows it, a pitched one most of all.
        let in_step = p.spray <= 0.0
            && p.pitch_spray <= 0.0
            && p.reverse <= 0.0
            && (p.align || (p.scan.clamp(-4.0, 4.0) - ratio).abs() < 0.01);
        self.coherence = if in_step { 1.0 } else { 0.0 };
        self.coherence_to = self.coherence;
        self.ey = 0.0;
        self.eq = 0.0;
        self.es1 = 0.0;
        self.es2 = 0.0;
        self.floor = 1.0;
    }

    /// Stops making grains; the ones playing finish (a natural release).
    pub fn stop(&mut self) {
        self.spawning = false;
    }

    /// Silences at once and hands its grains back to the budget. Clicks
    /// unless the output is already being faded.
    pub fn kill(&mut self, budget: &mut Budget) {
        self.spawning = false;
        self.drop_grains(budget);
        self.stage.jump(self.params.quality);
    }

    /// True while making grains or while any still play.
    pub fn is_active(&self) -> bool {
        self.spawning || self.active > 0 || self.fading_n > 0
    }
    pub fn is_spawning(&self) -> bool {
        self.spawning
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// The reading position (before spray), 0 to 1 across the span of the
    /// last render.
    pub fn playhead(&self) -> f32 {
        let len = (self.span.1 - self.span.0) as f64;
        if len <= 0.0 {
            return 0.0;
        }
        (self.base_offset(len) / len) as f32
    }

    /// Fills `out` with the grains playing now and returns how many.
    pub fn grains(&self, out: &mut [GrainView]) -> usize {
        let (start, end) = self.span;
        let len = ((end - start) as f64).max(1.0);
        let n = self.active.min(out.len());
        for (o, g) in out.iter_mut().zip(&self.grains[..n]) {
            *o = GrainView {
                position: ((g.pos - start as f64) / len).clamp(0.0, 1.0) as f32,
                level: self.windows[usize::from(g.win)].at(g.age as f32 * g.dphase + g.phase0),
                reverse: g.inc < 0.0,
            };
        }
        n
    }

    /// How many grains overlap at once at these settings.
    fn overlap(&self) -> f64 {
        self.density() * self.size_frames() / f64::from(self.out_rate)
    }

    /// Where the cloud reads (before spray), 0 to `len` into the span: the
    /// position plus how far the scan has moved it, round the span. The
    /// far right (100 %, nothing scanned) is the span's end, not its start.
    fn base_offset(&self, len: f64) -> f64 {
        let at = f64::from(self.moved.position.clamp(0.0, 1.0)) * len + self.scan_offset;
        if at == len {
            len
        } else {
            at.rem_euclid(len)
        }
    }

    /// How much longer than the size the varied grains are on average:
    /// the mean of 2^(s·u) for u even in −1 to 1, which is 1.08 at full
    /// variation.
    /// How much faster the scan moves for the tempo ([`Params::scan_tempo`]):
    /// the transport's tempo over the source's, 1 without both (held to
    /// 1/8 to 8).
    fn scan_tempo_ratio(&self) -> f64 {
        match (self.moved.scan_tempo, self.beat) {
            (Some(bpm), Some(beat)) if bpm.is_finite() && bpm > 0.0 => {
                let now = 60.0 * f64::from(self.out_rate) / beat;
                (now / f64::from(bpm)).clamp(0.125, 8.0)
            }
            _ => 1.0,
        }
    }

    /// Free-running grains at regular times (timing 0), which keep their
    /// exact times.
    fn exact(&self) -> bool {
        self.moved.timing <= 0.0 && self.sync_interval().is_none()
    }

    fn size_spray_mean(&self) -> f64 {
        let s = f64::from(self.moved.size_spray.clamp(0.0, 1.0));
        if s < 1e-6 {
            return 1.0;
        }
        (s.exp2() - (-s).exp2()) / (2.0 * s * std::f64::consts::LN_2)
    }

    fn size_frames(&self) -> f64 {
        let p = &self.moved;
        let rate = f64::from(self.out_rate);
        let frames = match self
            .sync()
            .and_then(|s| s.size_beats.map(|b| f64::from(b) * s.frames_per_beat))
        {
            Some(f) => f,
            None => f64::from(p.size_ms) * rate / 1000.0,
        };
        frames.clamp(rate * 0.001, rate * 4.0).max(2.0)
    }

    /// Grains per second, synced or not.
    fn density(&self) -> f64 {
        let p = &self.moved;
        let d = match self.sync().and_then(|s| s.grains_per_beat.map(|g| (s, g))) {
            Some((s, g)) if s.frames_per_beat > 0.0 => {
                f64::from(g) * f64::from(self.out_rate) / s.frames_per_beat
            }
            _ => f64::from(p.density),
        };
        d.clamp(0.1, 1000.0)
    }

    /// Synced grain interval in output frames, if density is synced.
    fn sync_interval(&self) -> Option<f64> {
        let s = self.sync()?;
        let g = s.grains_per_beat?;
        if s.frames_per_beat <= 0.0 || g <= 0.0 {
            return None;
        }
        Some((s.frames_per_beat / f64::from(g)).max(1.0))
    }

    /// The average gap between free-running grains, in output frames: the
    /// density's, or wider when the cloud wants more grains than
    /// [`CAP_FIT`] (it thins evenly).
    fn period(&self) -> f64 {
        (f64::from(self.out_rate) / self.density()).max(self.fit_size / self.cap_fit())
    }

    /// Offset in this block (at or after `from`, before `n`) of the next grain.
    fn next_spawn(&mut self, transport_frame: u64, from: usize, n: usize) -> Option<usize> {
        if !self.spawning || from >= n {
            return None;
        }
        if let Some(iv) = self.sync_interval() {
            // Grain k starts on frame round(k × interval) of the transport.
            let t = transport_frame + from as u64;
            let mut k = ((t as f64 - 0.5) / iv).ceil().max(0.0) as u64;
            while ((k as f64) * iv).round() < t as f64 {
                k += 1;
            }
            let f = ((k as f64) * iv).round() as u64;
            let off = f.checked_sub(transport_frame)? as usize;
            return (off < n).then_some(off);
        }
        // A faster density takes effect at once, not after a slow wait.
        let gap = self.period();
        self.next_at = self.next_at.min(self.last_spawn + gap * self.gap);
        let off = (self.next_at - self.clock as f64).ceil().max(from as f64);
        (off < n as f64).then_some(off as usize)
    }

    /// Mixes this voice into `left` and `right` (it adds; clear them first
    /// if this is the only voice). `transport_frame` is the absolute frame of
    /// `left[0]`, used only for tempo sync.
    ///
    /// **Level.** Overlapping grains add up, and how depends on what they
    /// read: grains of unrelated audio add in power (`n` of them are `√n`
    /// louder), grains reading the same audio in step (a granular time
    /// stretch, a steady tone) add in amplitude (`n` louder). The voice
    /// keeps, frame by frame, the sum of the grains' window levels (`S1`)
    /// and of their squares (`S2`), and divides the cloud by `c × S1 +
    /// (1 - c) × √S2`, where `c` is how far the grains are in step: what
    /// the output's power (smoothed over 50 ms) is against the grains'
    /// own powers summed, between 1 (unrelated) and `S1² / S2` (in step).
    /// So a dense cloud plays at its source's level whatever its size,
    /// density, scan, spray or window, and the window sum's ripple is gone.
    /// The divisor never goes below a floor: 1 in a sparse cloud (overlap
    /// 1 or less), so lone grains keep their windows and today's level;
    /// 0.3 from overlap 2. It starts at 1 and falls over a quarter of a
    /// grain, so a cloud's first grains keep their windows, and it glides
    /// back to 1 (in 10 ms) once grains stop, so a cloud's tail fades as
    /// its last grains do.
    ///
    /// **Hits.** A source with hits ([`GrainSource::next_hit`]: the sampler
    /// gives a sound's drum hits to a pad in Stretch mode) keeps them sharp
    /// while the scan moves forward. Overlapping grains each play a hit
    /// from their own place, so a stretched drum flams (early when it is
    /// slowed, late when it is sped up) and loses its attack. Instead, a
    /// grain reading forward stops at the next hit: its window is fitted
    /// to end there, and a grain that would be under a quarter of its size
    /// is not made. When the scan reaches a hit, between frames if it falls
    /// there, one grain starts on it at its window's peak and plays the
    /// rest of its window over at least half the size, at the cloud's
    /// pitch, in the centre and at full level; the free-running grains
    /// start again a period after it. So each hit plays once, at its time
    /// and at its own attack; what a slowed stretch has too little of
    /// just before a hit thins out, as a beat-slicing stretch gaps.
    ///
    /// **Movement.** At the start of each 64-frame part of the voice's
    /// clock the LFO moves on and the envelope is read ([`crate::motion`]),
    /// and the part's grains are made with the settings they move
    /// ([`GrainVoice::moved_params`]).
    pub fn render<S: GrainSource>(
        &mut self,
        src: &S,
        budget: &mut Budget,
        transport_frame: u64,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let n = left.len().min(right.len());
        let (start, end) = src.span();
        if end - start < crate::buffer::MIN_SPAN {
            // Nothing readable: let playing grains fall silent with the
            // source. A sound that can never be long enough stops making
            // grains, so the voice ends; a buffer still filling waits.
            self.drop_grains(budget);
            if !src.grows() {
                self.spawning = false;
            }
            self.span = (start, end);
            self.clock += n as u64;
            return;
        }
        self.span = (start, end);
        let len = (end - start) as f64;
        let src_ratio = f64::from(src.rate()) / f64::from(self.out_rate);
        let mut at = 0usize;
        while at < n {
            // Parts follow the voice's clock, not the call, so the output
            // doesn't depend on how the audio is cut into periods.
            let into = (self.clock % PART as u64) as usize;
            let m = (n - at).min(PART - into);
            if into == 0 {
                self.tick_motion();
            }
            let (scan, floor_to) = self.part_settings(len, src_ratio);
            let measure = (self.clock / PART as u64).is_multiple_of(MEASURE_EVERY);
            self.sc.clear(m, measure);
            let mut done = 0usize;
            let mut search = 0usize;
            // At most a few hits a part (they are 30 ms apart or more).
            let mut hits_left = 4u8;
            while done < m {
                let next = self.next_spawn(transport_frame + at as u64, search, m);
                let mut seg = next.unwrap_or(m);
                let mut hit = None;
                if scan > 0.0 && hits_left > 0 {
                    if let Some((k, h, frac)) =
                        self.hit_between(src, done, seg.min(m - 1), scan, len)
                    {
                        seg = k;
                        hit = Some((h, frac));
                    }
                }
                mix::<S, true>(
                    &mut self.grains,
                    &mut self.active,
                    &self.windows,
                    &mut self.users,
                    src,
                    budget,
                    &mut self.sc,
                    done,
                    seg,
                    measure,
                );
                if self.fading_n > 0 {
                    mix::<S, false>(
                        &mut self.fading,
                        &mut self.fading_n,
                        &self.windows,
                        &mut self.users,
                        src,
                        budget,
                        &mut self.sc,
                        done,
                        seg,
                        false,
                    );
                }
                self.scan_offset = (self.scan_offset + scan * (seg - done) as f64).rem_euclid(len);
                done = seg;
                if let Some((h, frac)) = hit {
                    // A start on a hit needs no grains from before it.
                    self.prefill = false;
                    self.fade_for_hit(budget);
                    self.spawn_hit(src, budget, src_ratio, h, frac);
                    let born = self.clock as f64 + seg as f64 - frac;
                    self.last_spawn = born;
                    self.gap = gap_factor(self.moved.timing, self.trng.unit());
                    self.next_at = born + self.period() * self.gap;
                    self.last_hit = Some((h, self.clock + seg as u64));
                    hits_left -= 1;
                    search = seg + 1;
                    continue;
                }
                if let Some(off) = next {
                    if self.prefill {
                        self.prefill = false;
                        self.prefill_grains(src, budget, src_ratio, scan);
                    }
                    let now = self.clock as f64 + off as f64;
                    // Regular grains keep their exact times, between frames
                    // when the period isn't a whole number of frames, so
                    // their rate is exact (a tone's pitch); others start
                    // on the frame.
                    let due = now - self.next_at;
                    let born = if self.exact() && (0.0..1.0).contains(&due) {
                        self.next_at
                    } else {
                        now
                    };
                    self.spawn(src, budget, src_ratio, 0, scan, now - born);
                    self.last_spawn = born;
                    self.gap = gap_factor(self.moved.timing, self.trng.unit());
                    self.next_at = born + self.period() * self.gap;
                    search = off + 1;
                }
            }
            if self.stage.is_clean() {
                self.level::<true>(
                    &mut left[at..at + m],
                    &mut right[at..at + m],
                    floor_to,
                    measure,
                );
            } else {
                // The part, levelled, through the quality stage.
                self.level::<false>(
                    &mut left[at..at + m],
                    &mut right[at..at + m],
                    floor_to,
                    measure,
                );
                let (l, r) = (&mut self.sc.l[..m], &mut self.sc.r[..m]);
                self.stage.process(l, r, self.clock);
                for i in 0..m {
                    left[at + i] += l[i];
                    right[at + i] += r[i];
                }
            }
            self.clock += m as u64;
            at += m;
        }
        self.stats.active = self.active;
        self.stats.thinned = self.spawning
            && self.density() * self.fit_size / f64::from(self.out_rate) > self.cap_fit();
    }

    /// What this part's grains go by, from the settings (as moved): the
    /// scan's speed in source frames an output frame, and the floor the
    /// level's divisor glides to. Sets the grains' fitted size and the
    /// floor's falling coefficient.
    fn part_settings(&mut self, len: f64, src_ratio: f64) -> (f64, f32) {
        let scan =
            f64::from(self.moved.scan.clamp(-4.0, 4.0)) * src_ratio * self.scan_tempo_ratio();
        // As `spawn` shortens a grain whose read wouldn't fit.
        let speed = f64::from((self.moved.pitch.clamp(-48.0, 48.0) / 12.0).exp2()) * src_ratio;
        let size = self.size_frames();
        self.fit_size = (size * self.size_spray_mean())
            .min((len - 4.0) / speed)
            .max(2.0);
        let floor_to = if self.spawning {
            floor_for(self.overlap(), level_rms(self.moved.level_spray))
        } else {
            1.0
        };
        if size != self.k_floor_size {
            // A quarter of a grain, at least the rising time.
            let secs = (size / f64::from(self.out_rate) / 4.0).max(FLOOR_SECS);
            self.k_floor_down = coefficient(secs, self.out_rate);
            self.k_floor_size = size;
        }
        (scan, floor_to)
    }

    /// The first hit the scan reaches on a frame from `from` to `last` of
    /// this part (see [`GrainVoice::render`], "Hits"): the frame, the hit's
    /// frame in the source, and how far past it the scan is by then, in
    /// output frames (0 to 1). The scan moves `scan` source frames an
    /// output frame, forward. A hit started on this frame or the one
    /// before is not found again.
    fn hit_between<S: GrainSource>(
        &self,
        src: &S,
        from: usize,
        last: usize,
        scan: f64,
        len: f64,
    ) -> Option<(usize, f64, f64)> {
        if last < from {
            return None;
        }
        let (start, end) = self.span;
        let now = self.clock + from as u64;
        let just = self
            .last_hit
            .filter(|&(_, at)| now <= at + 1)
            .map(|(h, _)| h);
        let find = |lo: f64, hi: f64| match src.next_hit(lo, hi) {
            Some(h) if Some(h) == just => src.next_hit(h, hi),
            h => h,
        };
        // Where the scan is on frame `from`, and was the frame before.
        let p = start as f64 + self.base_offset(len);
        let (lo, hi) = (p - scan, p + scan * (last - from) as f64);
        let (h, at) = match find(lo, hi) {
            Some(h) => (h, h),
            // Past the span's end the scan reads from its start again.
            None if hi >= end as f64 => {
                let h = find(lo - len, hi - len)?;
                (h, h + len)
            }
            None => return None,
        };
        let k = from + ((at - p) / scan).ceil().max(0.0) as usize;
        if k > last {
            return None;
        }
        let frac = ((p + scan * (k - from) as f64 - at) / scan).clamp(0.0, 0.999_999);
        Some((k, h, frac))
    }

    /// As a hit starts, the grains playing fade out over [`HIT_FADE_SECS`]
    /// along the rest of their windows (one still rising from where its
    /// falling side has the same level), at the level the cloud gave them,
    /// and leave the level's sums: the hit plays alone at its own level.
    fn fade_for_hit(&mut self, budget: &mut Budget) {
        let f = (HIT_FADE_SECS * f64::from(self.out_rate)).max(2.0) as u32;
        // The divisor the level law gives them now (see `level`).
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for g in &self.grains[..self.active] {
            let w = &self.windows[usize::from(g.win)];
            let a = w.at(g.age as f32 * g.dphase + g.phase0) * g.lvl;
            s1 += a;
            s2 += a * a;
        }
        let c = self.coherence;
        let divisor = (c * s1 + (1.0 - c) * s2.sqrt()).max(self.floor);
        for i in 0..self.active {
            let mut g = self.grains[i];
            // Along the rest of its own window.
            let peak = self.windows[usize::from(g.win)].peak();
            if g.len - g.age > f {
                let now = g.age as f32 * g.dphase + g.phase0;
                let q = if now < peak {
                    peak + (peak - now) * (1.0 - peak) / peak
                } else {
                    now
                };
                g.dphase = (1.0 - q) / f as f32;
                g.phase0 = q - g.age as f32 * g.dphase;
                g.len = g.age + f;
            }
            g.lvl /= divisor;
            if self.fading_n < MAX_GRAINS {
                self.fading[self.fading_n] = g;
                self.fading_n += 1;
            } else {
                budget.live = budget.live.saturating_sub(1);
                let u = &mut self.users[usize::from(g.win)];
                *u = u.saturating_sub(1);
            }
        }
        self.active = 0;
    }

    /// True, and counted (in `budget` too), when its share holds back a
    /// new grain.
    fn held_back(&mut self, budget: &mut Budget) -> bool {
        if self.share >= MAX_GRAINS || self.alive() < self.share {
            return false;
        }
        self.stats.skipped += 1;
        self.stats.held_back += 1;
        budget.skipped += 1;
        true
    }

    /// A new grain's filter, its cutoff `r_cut` (-1 to 1) of the spray
    /// from the cutoff; `None` while the filter is off.
    fn grain_filter(&self, f: &GrainFilter, r_cut: f32) -> Option<Svf> {
        if !f.on() {
            return None;
        }
        Svf::new(f, f.cutoff_for(r_cut), self.out_rate)
    }

    /// Starts the grain on a hit at source frame `hit`, `frac` of an output
    /// frame ago (see [`GrainVoice::render`], "Hits").
    fn spawn_hit<S: GrainSource>(
        &mut self,
        src: &S,
        budget: &mut Budget,
        src_ratio: f64,
        hit: f64,
        frac: f64,
    ) {
        if self.held_back(budget) {
            return;
        }
        if self.active >= MAX_GRAINS || budget.live >= budget.limit {
            self.stats.skipped += 1;
            budget.skipped += 1;
            return;
        }
        let p = self.moved;
        let (start, end) = src.span();
        let hi = end as f64 - 3.0;
        let mut semis = p.pitch.clamp(-48.0, 48.0);
        if p.scale & 0xFFF != 0 {
            semis = quantise(semis, p.scale);
        }
        let speed = f64::from((semis / 12.0).exp2()) * src_ratio;
        if hit < start as f64 || hit >= hi {
            return;
        }
        // From the window's peak to its end, over at least half the size.
        let win = self.window_now();
        let peak = f64::from(self.windows[win].peak()).min(0.999);
        let size = self.size_frames();
        let mut frames = ((1.0 - peak).max(0.5) * (size - 1.0)).floor();
        // Not through the next hit, nor past the span.
        let reach = |f: f64| hit + (f + frac) * speed;
        if let Some(next) = src.next_hit(hit, reach(frames)) {
            frames = frames.min(((next - hit) / speed - frac).floor());
        }
        if reach(frames) > hi {
            frames = ((hi - hit) / speed - frac).floor();
        }
        if frames < 2.0 {
            return;
        }
        let dphase = ((1.0 - peak) / frames) as f32;
        // At the cutoff itself, as it is at the cloud's pitch and centred.
        let svf = self.grain_filter(&p.filter, 0.0);
        self.grains[self.active] = Grain {
            pos: hit + speed * frac,
            inc: speed,
            age: 0,
            len: frames as u32 + 1,
            dphase,
            phase0: peak as f32 + frac as f32 * dphase,
            lvl: 1.0,
            pl: 1.0,
            pr: 1.0,
            cross: cross(src, &p),
            aim: src.aim(speed),
            filtered: svf.is_some(),
            svf: svf.unwrap_or_default(),
            win: win as u8,
        };
        self.users[win] += 1;
        self.active += 1;
        budget.live += 1;
        self.stats.spawned += 1;
        self.stats.peak_active = self.stats.peak_active.max(self.active);
    }

    /// Grains a running cloud would have now, besides the one being born:
    /// walking back one gap at a time (drawn as the timing draws them, or
    /// the synced interval; at least a [`START_GRAINS`]th of a grain) while
    /// a grain born then would still play, each made with that age.
    fn prefill_grains<S: GrainSource>(
        &mut self,
        src: &S,
        budget: &mut Budget,
        src_ratio: f64,
        scan: f64,
    ) {
        let size = self.fit_size;
        let synced = self.sync_interval();
        // A thinner cloud than the density's: enough for the level and the
        // sound from the first frame, while the full density fills in
        // over the next grain.
        let thin = size / START_GRAINS;
        let period = self.period().max(thin);
        let mut age = 0.0;
        let mut made = false;
        loop {
            age += match synced {
                Some(iv) => iv.max(thin),
                None => period * gap_factor(self.moved.timing, self.trng.unit()),
            };
            if age >= size - 1.0 {
                break;
            }
            self.spawn(src, budget, src_ratio, age as u32, scan, 0.0);
            made = true;
        }
        if made {
            self.fade_left = self.fade_len;
        }
    }

    /// Sets the level of the part in the scratch buffers (see
    /// [`GrainVoice::render`]) and adds it to `left` and `right` (`ADD`),
    /// or leaves it in the scratch's `l` and `r` for the quality stage.
    fn level<const ADD: bool>(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        floor_to: f32,
        measure: bool,
    ) {
        let m = left.len().min(right.len());
        let gain = self.moved.gain;
        let (k, km) = (self.k_coherence, self.k_measure);
        // Grains varied in level cover less window power.
        let cover = COVER * level_rms(self.moved.level_spray).powi(2);
        let kf = if floor_to < self.floor {
            self.k_floor_down
        } else {
            self.k_floor
        };
        let sc = &mut self.sc;
        for i in 0..m {
            let (yl, yr, s1, s2) = (sc.l[i], sc.r[i], sc.s1[i], sc.s2[i]);
            self.floor += kf * (floor_to - self.floor);
            if measure {
                self.ey = settle(self.ey + km * (yl * yl + yr * yr - self.ey));
                self.eq = settle(self.eq + km * (sc.q[i] - self.eq));
                self.es1 = settle(self.es1 + km * (s1 * s1 - self.es1));
                self.es2 = settle(self.es2 + km * (s2 - self.es2));
                // Judged every 8 frames of the voice's own clock.
                if (self.clock + i as u64) & 7 == 0 && self.es2 > cover && self.eq > 1e-12 {
                    // What grains fully in step would give; near 1 the
                    // two laws agree anyway.
                    let in_step = self.es1 / self.es2;
                    if in_step > 1.05 {
                        self.coherence_to =
                            ((self.ey / self.eq - 1.0) / (in_step - 1.0)).clamp(0.0, 1.0);
                    }
                }
            }
            self.coherence += k * (self.coherence_to - self.coherence);
            let c = self.coherence;
            let divisor = (c * s1 + (1.0 - c) * s2.sqrt()).max(self.floor);
            let mut g = gain / divisor;
            if self.fade_left > 0 {
                g *= 1.0 - self.fade_left as f32 / self.fade_len as f32;
                self.fade_left -= 1;
            }
            if ADD {
                left[i] += yl * g;
                right[i] += yr * g;
            } else {
                sc.l[i] = yl * g;
                sc.r[i] = yr * g;
            }
        }
    }

    /// Makes one grain. `age` (frames) makes it as if it had been born
    /// that long ago: read from where the scan was then (`scan`, source
    /// frames an output frame) and already that far through its window.
    /// Steady stretch ([`Params::align`]): where within [`ALIGN_SECS`]
    /// either side of `now` (the frame a new grain would read now, moving
    /// `inc` a frame) it best follows on from the youngest grain reading
    /// forward: the offset in source frames, 0 when no grain plays. The
    /// sound the two would read next is compared by normalised
    /// correlation, every few frames over the whole range and then every
    /// frame around the best. A fixed amount of work a grain, with no
    /// allocation.
    fn align<S: GrainSource>(&self, src: &S, now: f64, inc: f64) -> f64 {
        let Some(prev) = self.grains[..self.active]
            .iter()
            .filter(|g| g.inc > 0.0)
            .min_by_key(|g| g.age)
        else {
            return 0.0;
        };
        let (start, end) = src.span();
        let two = src.channels() > 1;
        let at = |f: f64| -> f32 {
            let k = (f.max(start as f64) as i64).min(end - 1);
            if two {
                src.sample(0, k) + src.sample(1, k)
            } else {
                src.sample(0, k)
            }
        };
        let step = (src.rate() / ALIGN_RATE).max(1) as f64;
        const N: usize = ALIGN_STEPS;
        // What the youngest grain reads next, and the new grain's sound
        // from the furthest back it may start to past the furthest on.
        let mut want = [0.0f32; N];
        for (k, w) in want.iter_mut().enumerate() {
            *w = at(prev.pos + k as f64 * step * prev.inc);
        }
        // Read at the grain's own speed, so offset j's sound is
        // `near[j..j + N]` (offsets of a step at that speed).
        let hop = step * inc;
        let mut near = [0.0f32; 3 * N];
        let from = now - N as f64 * hop;
        for (k, x) in near.iter_mut().enumerate() {
            *x = at(from + k as f64 * hop);
        }
        // Coarse: every offset of a step, the candidate's power slid along.
        let score = |c: f32, e: f32| if e > 1e-12 { c * c.abs() / e } else { f32::MIN };
        let mut e: f32 = near[..N].iter().map(|x| x * x).sum();
        let (mut best, mut best_score) = (N, f32::MIN);
        for j in 0..=2 * N {
            if j > 0 {
                e += near[j + N - 1] * near[j + N - 1] - near[j - 1] * near[j - 1];
            }
            let c: f32 = want.iter().zip(&near[j..j + N]).map(|(a, b)| a * b).sum();
            let sc = score(c, e.max(0.0));
            // Ties keep the offset nearest the grain's own place.
            let nearer = (j as isize - N as isize).abs() < (best as isize - N as isize).abs();
            if sc > best_score || (sc == best_score && nearer) {
                (best, best_score) = (j, sc);
            }
        }
        // Fine: every frame within a step of the best, read directly.
        let coarse = (best as f64 - N as f64) * hop;
        let (mut off, mut fine_score) = (coarse, f32::MIN);
        let reach = hop.ceil() as i64 - 1;
        for d in -reach..=reach {
            let o = coarse + d as f64;
            let (mut c, mut e) = (0.0f32, 0.0f32);
            for (k, w) in want.iter().enumerate() {
                let x = at(now + o + k as f64 * hop);
                c += w * x;
                e += x * x;
            }
            let sc = score(c, e);
            if sc > fine_score {
                (off, fine_score) = (o, sc);
            }
        }
        off
    }

    fn spawn<S: GrainSource>(
        &mut self,
        src: &S,
        budget: &mut Budget,
        src_ratio: f64,
        age: u32,
        scan: f64,
        frac: f64,
    ) {
        // Draw the same random numbers every time, used or not, so changing
        // one parameter doesn't reshuffle the others.
        let r_spray = self.rng.bipolar();
        let r_pitch = self.rng.bipolar();
        let r_rev = self.rng.unit();
        let r_pan = self.rng.bipolar();
        let r_size = self.vrng.bipolar();
        let r_level = self.vrng.unit();
        let r_cut = self.frng.bipolar();
        if self.held_back(budget) {
            return;
        }
        if self.active >= MAX_GRAINS || budget.live >= budget.limit {
            self.stats.skipped += 1;
            budget.skipped += 1;
            return;
        }
        let p = self.moved;
        let (start, end) = src.span();
        let len = (end - start) as f64;

        let mut semis = p.pitch.clamp(-48.0, 48.0) + p.pitch_spray.clamp(0.0, 24.0) * r_pitch;
        if p.scale & 0xFFF != 0 {
            semis = quantise(semis, p.scale);
        }
        let ratio = f64::from((semis / 12.0).exp2());
        let reverse = r_rev < p.reverse.clamp(0.0, 1.0);
        let speed = ratio * src_ratio;

        // Keep the whole read (with the interpolator's neighbours) in the span.
        let lo = start as f64 + 1.0;
        let hi = end as f64 - 3.0;
        let mut size = self.size_frames();
        let size_spray = p.size_spray.clamp(0.0, 1.0);
        if size_spray > 0.0 {
            size *= f64::from((size_spray * r_size).exp2());
        }
        if size * speed > hi - lo {
            size = (hi - lo) / speed;
        }
        if size < 2.0 {
            self.stats.skipped += 1;
            return;
        }
        let size = size.floor();
        let extent = (size - 1.0 + frac) * speed;
        if age as f64 >= size - 1.0 {
            return;
        }
        let spray = f64::from(p.spray.clamp(0.0, 1.0) * spray_draw(p.spray_shape, r_spray));
        // A grain of the running start, born `age` frames ago, began where
        // the scan was then, not wrapped round the span: only what it still
        // has to play is read, which keeps the start in step with the
        // cloud to come rather than opening with the sound's far end.
        let past = f64::from(age);
        // A scanning cloud reads round and round the span; a still one
        // stays where it is put, so spray past an end turns back from it,
        // and the far right reads the sound's end (the clamps below fit
        // each grain inside: a forward one ends on the last frame it can
        // read, a reversed one starts from it).
        let off = self.base_offset(len) + spray * len * 0.5;
        let off = if scan == 0.0 {
            fold(off, len)
        } else {
            off.rem_euclid(len)
        };
        let pos = start as f64 + off - scan * past;
        let pos = if reverse {
            pos.clamp(lo + extent, hi + speed * past)
        } else {
            pos.clamp(lo - speed * past, hi - extent)
        };
        let inc = if reverse { -speed } else { speed };
        let pos = if p.align && !reverse && spray == 0.0 && (scan - speed).abs() > 1e-6 {
            let now = pos + inc * (past + frac);
            let d = self.align(src, now, inc);
            (pos + d).clamp(lo - speed * past, hi - extent)
        } else {
            pos
        };
        // In a forward scan, a grain reading forward stops at the next hit
        // (see `render`, "Hits"): its window fitted to end there.
        let mut size = size;
        if scan > 0.0 && !reverse {
            if let Some(h) = src.next_hit(pos, pos + extent - 1e-6) {
                let cut = ((h - pos) / speed - frac).floor() + 1.0;
                if cut < (size * MIN_CUT).max(2.0) || f64::from(age) >= cut - 1.0 {
                    return;
                }
                size = cut;
            }
        }

        // Equal-power pan, 1 on both sides in the centre, so a spread cloud
        // of unrelated grains keeps its level. At full spread the pans
        // lean toward the sides (|r|^0.5), which widens the cloud.
        let lean = r_pan.abs().sqrt().copysign(r_pan);
        let pan = p.spread.clamp(0.0, 1.0) * lean;
        let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        // The cloud's level is set as the grains add up (`level`), so each
        // grain plays at full level here, or its varied level.
        let level_spray = p.level_spray.clamp(0.0, 1.0);
        let lvl = if level_spray > 0.0 {
            db_gain(-LEVEL_SPRAY_DB * level_spray * r_level)
        } else {
            1.0
        };
        let svf = self.grain_filter(&p.filter, r_cut);
        let win = self.window_now();
        self.grains[self.active] = Grain {
            pos: pos + inc * (f64::from(age) + frac),
            inc,
            age,
            len: size as u32,
            dphase: 1.0 / (size as f32 - 1.0),
            phase0: frac as f32 / (size as f32 - 1.0),
            lvl,
            pl: angle.cos() * std::f32::consts::SQRT_2,
            pr: angle.sin() * std::f32::consts::SQRT_2,
            cross: cross(src, &p),
            aim: src.aim(speed),
            filtered: svf.is_some(),
            svf: svf.unwrap_or_default(),
            win: win as u8,
        };
        self.users[win] += 1;
        self.active += 1;
        budget.live += 1;
        self.stats.spawned += 1;
        self.stats.peak_active = self.stats.peak_active.max(self.active);
    }
}

/// Mixes the grains playing into frames `from..to` of the scratch buffers,
/// each through its own window table, and retires the ones that finish
/// (their tables' `users` count them out).
#[allow(clippy::too_many_arguments)]
fn mix<S: GrainSource, const LEVEL: bool>(
    grains: &mut [Grain; MAX_GRAINS],
    active: &mut usize,
    windows: &[WindowTable; WINDOWS],
    users: &mut [u16; WINDOWS],
    src: &S,
    budget: &mut Budget,
    sc: &mut Scratch,
    from: usize,
    to: usize,
    measure: bool,
) {
    let n = to.saturating_sub(from);
    if n == 0 {
        return;
    }
    let (sl_, sr_) = (&mut sc.l[from..to], &mut sc.r[from..to]);
    let (s1_, s2_, q_) = (
        &mut sc.s1[from..to],
        &mut sc.s2[from..to],
        &mut sc.q[from..to],
    );
    // A grain's reads for the part (a part is at most PART frames).
    let mut run = [[0.0f32; 2]; PART];
    let mut i = 0;
    while i < *active {
        let g = &mut grains[i];
        let window = &windows[usize::from(g.win)];
        let m = ((g.len - g.age) as usize).min(n);
        let (mut pos, mut age) = (g.pos, g.age);
        let (lvl, pl, pr, ph0, cross) = (g.lvl, g.pl, g.pr, g.phase0, g.cross);
        // The source reads the part's frames (`GrainSource::read_run`):
        // grains are kept inside the span, which never starts below frame
        // 0, so a frame is its position truncated (no libm call), through
        // an `i32` below 2^31 frames (`buffer::SMALL_FRAMES`: 13 hours at
        // 44.1 kHz, so every sample and nearly every live buffer).
        // One frame: read, window, and add to the sums (the grain's own
        // power too, in a measured part).
        macro_rules! frame {
            ($k:expr, $read:expr, $measure:expr) => {{
                let [a_l, a_r] = $read;
                let a = window.at(age as f32 * g.dphase + ph0) * lvl;
                let (vl, vr) = (a_l * a * pl, a_r * a * pr);
                sl_[$k] += vl;
                sr_[$k] += vr;
                if LEVEL {
                    s1_[$k] += a;
                    s2_[$k] += a * a;
                    if $measure {
                        q_[$k] += vl * vl + vr * vr;
                    }
                }
                pos += g.inc;
                age += 1;
            }};
        }
        let aim = g.aim;
        // A filtered grain (step C4) runs its read through its filter,
        // before the window; the rest read as they always did.
        let mut svf = g.svf;
        macro_rules! plain {
            ($x:expr) => {
                $x
            };
        }
        macro_rules! filtered {
            ($x:expr) => {
                svf.tick($x)
            };
        }
        macro_rules! reads {
            ($through:ident) => {{
                // The part's frames in one call: band-limited for a grain
                // the source aimed clean, Hermite for the rest.
                let run = &mut run[..m];
                if aim.clean {
                    src.read_aimed_run(pos, g.inc, aim, run);
                } else {
                    src.read_run(pos, g.inc, run);
                }
                // Width (step 21): each side gives `cross` of the
                // difference to the other, only for a grain not as recorded.
                if cross != 0.0 {
                    for x in run.iter_mut() {
                        let d = cross * (x[1] - x[0]);
                        *x = [x[0] + d, x[1] - d];
                    }
                }
                if measure {
                    for (k, x) in run.iter().enumerate() {
                        frame!(k, $through!(*x), true);
                    }
                } else {
                    for (k, x) in run.iter().enumerate() {
                        frame!(k, $through!(*x), false);
                    }
                }
            }};
        }
        if g.filtered {
            reads!(filtered);
            g.svf = svf;
        } else {
            reads!(plain);
        }
        g.pos = pos;
        g.age = age;
        if g.age >= g.len {
            budget.live = budget.live.saturating_sub(1);
            let u = &mut users[usize::from(g.win)];
            *u = u.saturating_sub(1);
            *active -= 1;
            grains[i] = grains[*active];
        } else {
            i += 1;
        }
    }
}

/// `x` folded back into 0 to `len` at both ends, as a mirror would.
fn fold(x: f64, len: f64) -> f64 {
    let m = x.rem_euclid(2.0 * len);
    if m > len {
        2.0 * len - m
    } else {
        m
    }
}

/// The nearest allowed semitone to `semis`. `mask` bit n allows semitone n
/// of every octave (bit 0 is the original pitch). Ties go down. A mask with
/// no bits set returns `semis` unchanged.
pub fn quantise(semis: f32, mask: u16) -> f32 {
    if mask & 0xFFF == 0 {
        return semis;
    }
    let mut best = semis;
    let mut dist = f32::INFINITY;
    let lo = semis.floor() as i32 - 12;
    for n in lo..=lo + 25 {
        if mask & (1 << n.rem_euclid(12)) != 0 {
            let d = (n as f32 - semis).abs();
            if d < dist {
                dist = d;
                best = n as f32;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Clip;

    /// Each table counts the grains reading it, playing and fading.
    fn counts_match(v: &GrainVoice) {
        let mut n = [0u16; WINDOWS];
        for g in v.grains[..v.active].iter().chain(&v.fading[..v.fading_n]) {
            n[usize::from(g.win)] += 1;
        }
        assert_eq!(n, v.users);
    }

    /// The shape of the table each grain reads, playing then fading.
    fn heard(v: &GrainVoice) -> Vec<Window> {
        v.grains[..v.active]
            .iter()
            .chain(&v.fading[..v.fading_n])
            .map(|g| v.windows[usize::from(g.win)].shape())
            .collect()
    }

    #[test]
    fn no_table_a_grain_reads_is_written_over() {
        // Hits far enough apart for whole grains between them.
        let hits = [100_000u64, 250_000, 400_000];
        let data: Vec<f32> = (0..480_000)
            .map(|i| ((i % 977) as f32 / 977.0) - 0.5)
            .collect();
        let src = Clip::new(&data, 1, 48_000).unwrap().with_hits(&hits);
        let mut v = GrainVoice::new(48_000, 5);
        let p = Params {
            scan: 1.0,
            size_ms: 1_500.0,
            density: 30.0,
            ..Params::default()
        };
        v.set_params(p);
        v.start();
        let mut budget = Budget::new(256);
        let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
        for k in 0..3_000u32 {
            let was = heard(&v);
            let shape = (k % 37) as f32 / 36.0;
            v.set_params(Params {
                window: Window::Shape { shape },
                ..p
            });
            assert_eq!(heard(&v), was, "period {k}");
            v.render(&src, &mut budget, u64::from(k) * 128, &mut l, &mut r);
            counts_match(&v);
        }
        assert!(v.stats().window_waits > 0);
        v.kill(&mut budget);
        counts_match(&v);
        assert_eq!(budget.live(), 0);
    }
}
