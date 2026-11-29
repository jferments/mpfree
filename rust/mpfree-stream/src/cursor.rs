//! A cursor: one voice's place in a source. Several cursors can read one
//! source at once, sharing its cached units.
//!
//! A cursor seeks to any frame, plays at a speed (file frames moved per
//! output frame: the file's rate over the output's, times the musical
//! speed) and goes round a loop. Each period it gathers the file frames it
//! will pass, round the loop, from the [`Player`]'s cache into its own
//! buffer, with the neighbours its read looks at, then reads them
//! ([`Read`]). By default the read is band-limited, as the sampler's own
//! clean read is: a Kaiser-windowed sinc cut at the output's Nyquist
//! frequency, so a sound played faster doesn't fold back down as
//! aliasing. The sampler pads' 8-point read is the cheaper choice. At
//! speed 1 from a whole frame every read gives the file's own samples,
//! bit for bit.
//!
//! A cursor can stop at an end frame (a region that is part of a take):
//! frames from there on are silent, not counted and not read ahead. A
//! start is a seek, and a start partway into a period is a call with the
//! rest of the period's buffer.
//!
//! Output is always stereo, interleaved; a mono source plays in both.
//! Frames whose unit isn't cached play silence and are counted as missed;
//! the neighbours the interpolation looks at are not counted.
//!
//! **Read on another thread.** [`Cursor::play`] gathers and reads in one
//! call on the sound thread. A voice that renders elsewhere (the sampler's
//! lanes, sampler plan step 22) splits it at its seam: the sound thread
//! calls [`Cursor::gather`] for the period, at the fastest the voice may
//! go, and the voice's thread reads what it gathered with
//! [`Cursor::read_ahead`] and [`Cursor::move_on`], at speeds that may
//! change within the period, never touching the [`Player`].
//!
//! Nothing here allocates once the cursor is made.

use std::sync::OnceLock;

use crate::msg::Place;
use crate::player::{Gaps, Lead, Player};
use crate::resample::{near_kernel, near_sum, near_sum2, Kernel, NEAR_HALF, NEAR_TAPS};

/// The fastest a cursor moves: four file frames an output frame.
pub const MAX_SPEED: f64 = 4.0;

/// Output frames handled in one pass; longer calls go in passes.
pub const PASS: usize = 1024;

/// How a cursor reads between frames and at speeds other than 1. The
/// sampler sets it from what the sound thread can afford beside
/// everything else; it never changes by itself under load.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Read {
    /// The sampler pads' 8-point read ([`crate::resample::NearKernel`],
    /// DSP quality step 1.4): the cheapest. At the file's own speed or
    /// slower, the pads' own weights from their table, summed as they sum
    /// them; faster, the same kernel with its cut following the speed up
    /// to twice ([`MAX_STRETCH`]), 10 to 16 taps a frame. Measured with
    /// every other read in `mpfree_fxlab::readers` against the pitched
    /// reads standard (`docs/dev/design/pitched-reads.md`): images,
    /// passband and loop wraps met wherever the pads meet them. It misses
    /// one row: read faster, what lies just past the output's top folds
    /// back less cut than the band-limited reads cut it (an 18 kHz tone a
    /// fifth up, −31 dB, against −55 for [`Read::Sinc8`] and −50 the
    /// standard). Like the pads' read, tones at the top of a sound read an
    /// octave or a fifth down still fold (DSP quality step 3.3). Hermite,
    /// the cheap read before it, let all but 12 dB of a fold through.
    Near,
    /// Band-limited, 8 zero crossings a side: the sampler's own clean
    /// read. Its cut follows the speed up to twice ([`MAX_STRETCH`]);
    /// faster than that it filters a little less. 16 to 32 taps a frame.
    #[default]
    Sinc8,
    /// The same with 16 crossings a side: a sharper cut for twice the
    /// work.
    Sinc16,
}

/// The most a band-limited read stretches its sinc: past twice the speed
/// it stays there, so a read never costs more than twice its taps at
/// speed 1.
pub const MAX_STRETCH: f64 = 2.0;

/// Table steps per crossing of the voice reads' kernels.
const STEPS: usize = 128;

/// A read's one-sided table, for the sum that stretches it
/// ([`Cursor::sinc`]); the 8-point read at the file's speed or slower
/// reads its rows instead ([`near_kernel`]).
fn kernel(read: Read) -> &'static Kernel {
    static K4: OnceLock<Kernel> = OnceLock::new();
    static K8: OnceLock<Kernel> = OnceLock::new();
    static K16: OnceLock<Kernel> = OnceLock::new();
    match read {
        Read::Near => K4.get_or_init(|| Kernel::near(STEPS)),
        Read::Sinc8 => K8.get_or_init(|| Kernel::new(8, 5.0, STEPS)),
        Read::Sinc16 => K16.get_or_init(|| Kernel::new(16, 6.0, STEPS)),
    }
}

/// Frames the widest read looks at on each side.
const MAX_REACH: usize = 16 * MAX_STRETCH as usize;

/// File frames gathered for one pass, at most: the frames passed and the
/// read's neighbours on each side.
const GATHER: usize = (PASS as f64 * MAX_SPEED) as usize + 2 * MAX_REACH + 4;

pub struct Cursor {
    source: u16,
    id: u16,
    /// The file frame it plays next, with its fraction.
    pos: u64,
    frac: f64,
    speed: f64,
    looping: Option<(u64, u64)>,
    end: Option<u64>,
    read: Read,
    /// Gathered frames, interleaved in the source's channels.
    gathered: Box<[f32]>,
    /// What [`Cursor::gather`] gathered for the reads on another thread.
    span: Span,
    /// Frames those reads passed missing, not yet taken
    /// ([`Cursor::take_missed`]).
    missed: u64,
    /// The last frame they passed was missing: what comes back fades in.
    quiet: bool,
}

/// What [`Cursor::gather`] left in the cursor's buffer for
/// [`Cursor::read_ahead`] and [`Cursor::move_on`]: `lead` frames before
/// the place it gathered from, `span` frames from there that the reads
/// may pass, then `tail` neighbours.
#[derive(Clone, Copy, Debug, Default)]
struct Span {
    /// The source's channels; 0 when nothing was gathered (a source not
    /// open, or no gather yet), and the reads play silence.
    ch: usize,
    lead: usize,
    span: usize,
    tail: usize,
    /// Whole frames the reads have moved on since.
    moved: usize,
    /// The fastest the reads may go.
    top: f64,
    /// Where frames were missing, counted from the place gathered from.
    gaps: Gaps,
}

impl Cursor {
    /// A cursor on `source` at frame 0, at speed 1, with no loop. `id`
    /// must be unique among the cursors playing at once and below
    /// [`crate::msg::MAX_CURSORS`]; it is how the coordinator tells two
    /// cursors on one source apart. Allocates its buffer: make cursors off
    /// the sound thread.
    pub fn new(source: u16, id: u16) -> Cursor {
        // Make the reads' tables here, never on the sound thread.
        prepare_reads();
        Cursor {
            source,
            id,
            pos: 0,
            frac: 0.0,
            speed: 1.0,
            looping: None,
            end: None,
            read: Read::default(),
            gathered: vec![0.0; GATHER * 2].into_boxed_slice(),
            span: Span::default(),
            missed: 0,
            quiet: false,
        }
    }

    pub fn source(&self) -> u16 {
        self.source
    }

    pub fn id(&self) -> u16 {
        self.id
    }

    /// Point it at another source (or the same one again) at frame 0.
    pub fn set_source(&mut self, source: u16) {
        self.source = source;
        self.seek(0);
    }

    /// The whole file frame it plays next.
    pub fn frame(&self) -> u64 {
        self.pos
    }

    /// Whether it plays next from a whole frame (no fraction): at speed 1
    /// its reads are then the frames themselves.
    pub fn on_frame(&self) -> bool {
        self.frac == 0.0
    }

    /// Where it plays next, with the fraction.
    pub fn position(&self) -> f64 {
        self.pos as f64 + self.frac
    }

    /// Play from `frame` next, exactly. What [`Cursor::gather`] gathered
    /// is forgotten: the reads play silence until the next gather.
    pub fn seek(&mut self, frame: u64) {
        self.pos = frame;
        self.frac = 0.0;
        self.span = Span::default();
        self.quiet = false;
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// File frames moved per output frame, above 0 and at most
    /// [`MAX_SPEED`]; anything else (0, negative, not a number) is 1.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = if speed.is_finite() && speed > 0.0 {
            speed.min(MAX_SPEED)
        } else {
            1.0
        };
    }

    pub fn read(&self) -> Read {
        self.read
    }

    /// How it reads between frames ([`Read`]).
    pub fn set_read(&mut self, read: Read) {
        self.read = read;
    }

    pub fn looping(&self) -> Option<(u64, u64)> {
        self.looping
    }

    /// Go round frames `start..end` once the cursor is inside them (a
    /// cursor before the loop plays into it; one past its end plays on).
    /// An empty loop is no loop.
    pub fn set_loop(&mut self, looping: Option<(u64, u64)>) {
        self.looping = looping.filter(|&(s, e)| e > s);
    }

    pub fn end(&self) -> Option<u64> {
        self.end
    }

    /// Stop at file frame `end`: from there on it plays silence, not
    /// counted as missed, and nothing past it is read ahead.
    pub fn set_end(&mut self, end: Option<u64>) {
        self.end = end;
    }

    /// Where it plays and how it moves, as posted to the coordinator.
    pub fn place(&self) -> Place {
        Place {
            frame: self.pos,
            speed: self.speed,
            looping: self.looping,
            end: self.end,
        }
    }

    /// The file frame that `frame` (counted on from the cursor without
    /// wrapping) lands on, round the loop if the cursor is inside it.
    fn wrap(&self, frame: u64) -> u64 {
        match self.looping {
            Some((s, e)) if self.pos < e && frame >= e => s + (frame - e) % (e - s),
            _ => frame,
        }
    }

    /// Gather file frames `first..first + n` (round the loop) into the
    /// buffer from `at` (frames), counting what's missed only if `count`.
    fn gather_run(&mut self, p: &mut Player, first: u64, n: usize, at: usize, count: bool) -> u64 {
        self.gather_frames(
            p,
            first,
            n,
            at,
            if count { Note::Count } else { Note::Peek },
        )
    }

    /// [`Cursor::gather_run`], noting what's missed as `note` says.
    fn gather_frames(
        &mut self,
        p: &mut Player,
        first: u64,
        n: usize,
        at: usize,
        mut note: Note,
    ) -> u64 {
        let ch = match p.shape(self.source) {
            Some((c, _)) => usize::from(c),
            None => return 0,
        };
        let mut missed = 0;
        let mut k = 0;
        while k < n {
            let f = self.wrap(first + k as u64);
            // A run of frames that follow each other in the file: up to the
            // loop's end when the cursor goes round it.
            let run_end = match self.looping {
                Some((_, e)) if self.pos < e && f < e => e - f,
                _ => u64::MAX,
            };
            let mut run = (n - k).min(usize::try_from(run_end).unwrap_or(usize::MAX));
            let stop = self.end.unwrap_or(u64::MAX);
            if f >= stop {
                // Past the end: silence, the rest of this run too.
                self.gathered[(at + k) * ch..(at + k + run) * ch].fill(0.0);
                k += run;
                continue;
            }
            run = run.min(usize::try_from(stop - f).unwrap_or(usize::MAX));
            let out = &mut self.gathered[(at + k) * ch..(at + k + run) * ch];
            missed += match &mut note {
                Note::Count => p.read(self.source, f, out),
                Note::Peek => p.peek(self.source, f, out),
                Note::Gaps(g) => p.peek_gaps(self.source, f, out, g, k),
            };
            k += run;
        }
        missed
    }

    /// Play `out.len() / 2` frames into `out` (stereo, interleaved), and
    /// note where the cursor plays for the coordinator. A source not open
    /// plays silence. Gives the file frames missed.
    pub fn play(&mut self, p: &mut Player, out: &mut [f32]) -> u64 {
        let Some((channels, _)) = p.shape(self.source) else {
            out.fill(0.0);
            return 0;
        };
        p.playing(self.source, self.id, self.place());
        if out.len() % 2 == 1 {
            out[out.len() - 1] = 0.0;
        }
        let ch = usize::from(channels);
        let mut missed = 0;
        for part in out.chunks_mut(PASS * 2) {
            let n = part.len() / 2;
            // Frames passed this pass: from pos to the last one read.
            let last = self.frac + (n.saturating_sub(1)) as f64 * self.speed;
            let span = last.floor() as usize + 1;
            // Neighbours the read looks at before pos and after the last.
            let r = reach(kernel(self.read), self.speed);
            let (lead, tail) = (r, r + 1);
            self.gather_before(p, lead);
            missed += self.gather_run(p, self.pos, span, lead, true);
            self.gather_run(p, self.pos + span as u64, tail, lead + span, false);
            let g = &self.gathered[..(lead + span + tail) * ch];
            read_gathered(self.read, g, ch, lead, self.frac, self.speed, part);
            // Move on.
            let moved = self.frac + n as f64 * self.speed;
            let whole = moved.floor();
            self.frac = moved - whole;
            self.pos = self.wrap(self.pos + whole as u64);
        }
        missed
    }

    /// The sound thread's half of [`Cursor::play`], for a voice read on
    /// another thread: note where the cursor plays (for the coordinator)
    /// and gather the file frames its next `frames` output frames (at
    /// most [`PASS`]) pass at any speed up to `top` (at most
    /// [`MAX_SPEED`]; anything else is that), round the loop, with the
    /// neighbours its read looks at at that speed. Frames whose unit isn't
    /// cached are silence, faded at the gap's edges ([`Gaps::smooth`]),
    /// and count as missed only once a read passes them
    /// ([`Cursor::move_on`]). A source not open gathers nothing, and the
    /// reads play silence. Never allocates.
    pub fn gather(&mut self, p: &mut Player, frames: usize, top: f64) {
        self.span = Span::default();
        let Some((channels, _)) = p.shape(self.source) else {
            return;
        };
        if p.source(self.source).is_none_or(|(_, open)| !open) {
            return;
        }
        p.playing(self.source, self.id, self.place());
        let ch = usize::from(channels);
        let top = if top.is_finite() && top > 0.0 {
            top.min(MAX_SPEED)
        } else {
            MAX_SPEED
        };
        let frames = frames.min(PASS);
        let last = self.frac + frames.saturating_sub(1) as f64 * top;
        let span = last.floor() as usize + 1;
        let r = reach(kernel(self.read), top);
        let (lead, tail) = (r, r + 1);
        self.gather_before(p, lead);
        let mut gaps = Gaps::default();
        self.gather_frames(p, self.pos, span, lead, Note::Gaps(&mut gaps));
        self.gather_run(p, self.pos + span as u64, tail, lead + span, false);
        // Sound going missing and coming back fades rather than clicks,
        // from what played just before (the frame before the place).
        let before = if self.quiet {
            Lead::Quiet
        } else if lead > 0 {
            let f = &self.gathered[(lead - 1) * ch..lead * ch];
            Lead::Sound([f[0], f[ch - 1]])
        } else {
            Lead::Clear
        };
        gaps.smooth(
            &mut self.gathered[lead * ch..(lead + span) * ch],
            ch,
            before,
        );
        self.span = Span {
            ch,
            lead,
            span,
            tail,
            moved: 0,
            top,
            gaps,
        };
    }

    /// `out.len() / 2` frames (stereo, interleaved) read from the place at
    /// `speed`, from what [`Cursor::gather`] gathered, without moving on:
    /// on any thread, never touching the [`Player`]. `speed` is held to
    /// the top the gather was for (and above 0); frames past what it
    /// gathered are silence. With nothing gathered, all silence. At speed
    /// 1 from a whole frame it is the source's frames, bit for bit; any
    /// other way, as [`Cursor::play`] reads them. Never allocates.
    pub fn read_ahead(&self, speed: f64, out: &mut [f32]) {
        self.read_ahead_as(self.read, speed, out);
    }

    /// [`Cursor::read_ahead`] with another read than the cursor's own: for
    /// a voice that changes read as its speed moves, and fades from one to
    /// the other. `read` must reach no further either side than the read
    /// the frames were gathered for ([`reach_of`]); one that does reads
    /// silence past them. Never allocates.
    pub fn read_ahead_as(&self, read: Read, speed: f64, out: &mut [f32]) {
        if out.len() % 2 == 1 {
            let n = out.len();
            out[n - 1] = 0.0;
        }
        let s = &self.span;
        if s.ch == 0 {
            out.fill(0.0);
            return;
        }
        let n = out.len() / 2;
        let speed = held(speed, s.top);
        let ok = within(self.frac, speed, s.span.saturating_sub(s.moved), n);
        let g = &self.gathered[..(s.lead + s.span + s.tail) * s.ch];
        let (read_out, rest) = out.split_at_mut(2 * ok);
        // The frames it looks at either side, against what was gathered
        // either side for the cursor's own read at the top speed.
        let (before, after) = reach_of(read, speed);
        if before > s.lead || after > s.tail {
            out.fill(0.0);
            return;
        }
        read_gathered(read, g, s.ch, s.lead + s.moved, self.frac, speed, read_out);
        rest.fill(0.0);
    }

    /// Move on `frames` output frames at `speed`, as [`Cursor::read_ahead`]
    /// read them (held the same way), round the loop. Gives the frames
    /// passed that were missing (silence): those the gather found
    /// missing, and any past what it gathered. They are counted for
    /// [`Cursor::take_missed`] too. With nothing gathered (a source not
    /// open), nothing is missed. Never allocates.
    pub fn move_on(&mut self, frames: usize, speed: f64) -> u64 {
        let s = self.span;
        let speed = held(speed, if s.ch == 0 { MAX_SPEED } else { s.top });
        let passed = if frames == 0 {
            0
        } else {
            (self.frac + (frames - 1) as f64 * speed) as usize + 1
        };
        let mut missed = 0;
        if s.ch > 0 && passed > 0 {
            let (lo, hi) = (s.moved, s.moved + passed);
            let mut last_missed = false;
            for &(a, c) in s.gaps.runs() {
                let (from, to) = (a.max(lo), (a + c).min(hi));
                if from < to {
                    missed += (to - from) as u64;
                }
                last_missed |= a < hi && hi <= a + c;
            }
            // Frames past the span were never gathered: silence.
            let past = hi.saturating_sub(s.span);
            missed += past as u64;
            self.quiet = last_missed || past > 0;
        }
        let moved = self.frac + frames as f64 * speed;
        let whole = moved.floor();
        self.frac = moved - whole;
        self.pos = self.wrap(self.pos + whole as u64);
        self.span.moved = s.moved.saturating_add(whole as usize);
        self.missed += missed;
        missed
    }

    /// The file frame the `j`th output frame from the place reads at when
    /// read at `speed` (held as [`Cursor::read_ahead`] holds it), round
    /// the loop: the frame its read is centred on, worked out as the read
    /// works it out. For a voice that keeps to a region's end or fades by
    /// where it is.
    pub fn frame_at(&self, j: usize, speed: f64) -> u64 {
        let top = if self.span.ch == 0 {
            MAX_SPEED
        } else {
            self.span.top
        };
        let x = self.frac + j as f64 * held(speed, top);
        self.wrap(self.pos + x as u64)
    }

    /// The first and last file frames the next `n` output frames read at
    /// when read at `speed` (held as [`Cursor::read_ahead`] holds it), if
    /// they go straight from one to the other without going round the
    /// loop: then every frame between is read in order, and a voice that
    /// keeps to a region or fades by where it is can look at the two ends
    /// instead of at each frame ([`Cursor::frame_at`]). None if they go
    /// round, or for no frames.
    pub fn straight(&self, n: usize, speed: f64) -> Option<(u64, u64)> {
        let top = if self.span.ch == 0 {
            MAX_SPEED
        } else {
            self.span.top
        };
        let last = n.checked_sub(1)?;
        let (a, b) = (
            self.pos + self.frac as u64,
            self.pos + (self.frac + last as f64 * held(speed, top)) as u64,
        );
        (self.wrap(b) == b).then_some((a, b))
    }

    /// The frames [`Cursor::move_on`] found missing since the last take,
    /// for the player's count on the sound thread
    /// ([`Player::count_missed`]).
    pub fn take_missed(&mut self) -> u64 {
        std::mem::take(&mut self.missed)
    }

    fn gather_one(&mut self, p: &mut Player, frame: u64, at: usize) {
        let ch = match p.shape(self.source) {
            Some((c, _)) => usize::from(c),
            None => return,
        };
        let out = &mut self.gathered[at * ch..(at + 1) * ch];
        p.peek(self.source, frame, out);
    }

    /// The `lead` frames played just before pos, into the buffer's first
    /// `lead` places: silence before the file's start and past its end.
    /// Inside a loop, frames before its start come from its end, as if
    /// the cursor had come round (the first time in, that's a few
    /// neighbours' worth of the loop's end instead of what led into it).
    fn gather_before(&mut self, p: &mut Player, lead: usize) {
        let ch = match p.shape(self.source) {
            Some((c, _)) => usize::from(c),
            None => return,
        };
        let inside = self.looping.filter(|&(s, e)| self.pos >= s && self.pos < e);
        let plain = match inside {
            Some((s, _)) => self.pos - s >= lead as u64,
            None => self.pos >= lead as u64,
        };
        if plain && self.end.is_none_or(|e| self.pos <= e) {
            // Frames pos - lead..pos, all before pos: no wrapping.
            let first = self.pos - lead as u64;
            for k in 0..lead {
                self.gather_one(p, first + k as u64, k);
            }
            return;
        }
        for k in 0..lead {
            let back = (lead - k) as u64;
            let frame = match inside {
                Some((s, e)) if back > self.pos - s => {
                    Some(e - 1 - (back - (self.pos - s) - 1) % (e - s))
                }
                _ => self.pos.checked_sub(back),
            };
            match frame {
                Some(f) if self.end.is_none_or(|e| f < e) => self.gather_one(p, f, k),
                _ => self.gathered[k * ch..(k + 1) * ch].fill(0.0),
            }
        }
    }
}

/// How [`Cursor::gather_frames`] notes the frames it finds missing.
enum Note<'a> {
    /// Counted as missed (the player's count).
    Count,
    /// Not counted: neighbours a read looks at.
    Peek,
    /// Not counted yet; where they lie, from the run's first frame.
    Gaps(&'a mut Gaps),
}

/// A read's `speed` held above 0 and to `top`.
fn held(speed: f64, top: f64) -> f64 {
    if speed.is_finite() && speed > 0.0 {
        speed.min(top)
    } else {
        top.min(1.0)
    }
}

/// How many of `n` frames read from `frac` at `speed` pass only frames
/// inside the first `room`: the most `m` with the last one's place, worked
/// out as [`read_gathered`] works it out, before frame `room`.
fn within(frac: f64, speed: f64, room: usize, n: usize) -> usize {
    let fits = |m: usize| m == 0 || ((frac + (m - 1) as f64 * speed) as usize) < room;
    if fits(n) {
        return n;
    }
    // A first guess from the division, then put right by a frame or two
    // where it rounded the wrong way.
    let mut m = (((room as f64 - frac) / speed).ceil().max(0.0) as usize).min(n);
    while m > 0 && !fits(m) {
        m -= 1;
    }
    while m < n && fits(m + 1) {
        m += 1;
    }
    m
}

/// Reads `out.len() / 2` frames into `out` (stereo, interleaved) from
/// `frames`, file frames gathered by the caller (interleaved in
/// `channels`), the way a cursor reads what it gathers: the first read's
/// place is `frac` (0 to 1) past frame `lead`, and each next one `speed`
/// frames on. `frames` holds the [`reach`] a read looks at either side:
/// `lead` frames before the first place (at least [`reach_of`]'s first)
/// and its second after the last frame passed. At speed 1 from a whole
/// frame it is the frames themselves, bit for bit; `Read::Near` at speed
/// 1 or under reads the pads' table; any other read is band-limited
/// ([`Read`]). For a track that gathers from its own memory as well as
/// a file (the audio tracks' Repitch, phase 5a). Never allocates once
/// [`prepare_reads`] has run.
pub fn read_gathered(
    read: Read,
    frames: &[f32],
    channels: usize,
    lead: usize,
    frac: f64,
    speed: f64,
    out: &mut [f32],
) {
    match read {
        _ if speed == 1.0 && frac == 0.0 => copy(frames, channels, lead, out),
        Read::Near if speed <= 1.0 => near(frames, channels, lead, frac, speed, out),
        read => sinc(kernel(read), frames, channels, lead, frac, speed, out),
    }
}

/// The frames [`read_gathered`] looks at before its first place and after
/// the last frame it passes, reading `read` at `speed`.
pub fn reach_of(read: Read, speed: f64) -> (usize, usize) {
    let r = reach(kernel(read), speed);
    (r, r + 1)
}

/// Makes the reads' tables, so that [`read_gathered`] and [`reach_of`]
/// never make one on the sound thread: call it off the sound thread
/// before either (a [`Cursor::new`] does too).
pub fn prepare_reads() {
    near_kernel();
    kernel(Read::Near);
    kernel(Read::Sinc8);
    kernel(Read::Sinc16);
}

/// At speed 1 from a whole frame: the gathered frames themselves.
fn copy(g: &[f32], ch: usize, lead: usize, out: &mut [f32]) {
    for (j, o) in out.chunks_exact_mut(2).enumerate() {
        for (c, slot) in o.iter_mut().enumerate() {
            *slot = g[(lead + j) * ch + c.min(ch - 1)];
        }
    }
}

/// The 8-point read of the gathered frames (pos is at `lead`, at
/// least [`NEAR_HALF`]) into `out`, stereo, at the file's own speed or
/// slower: each frame from the 8 round its place, with the weights the
/// sampler's pads take from the same table for the same fraction
/// ([`near_kernel`], a 32-bit fraction), summed the same way: a mono
/// sound as the pads sum one channel ([`near_sum`]), a stereo one as they
/// sum two at once ([`near_sum2`]), so a voice reading from the stick
/// plays bit for bit what it plays from memory (sampler plan step 22b).
fn near(g: &[f32], ch: usize, lead: usize, frac: f64, speed: f64, out: &mut [f32]) {
    // A source is mono or stereo: the coordinator, the formats and the
    // recorder refuse anything else.
    debug_assert!(ch <= 2, "{ch} channels");
    let k = near_kernel();
    for (j, o) in out.chunks_exact_mut(2).enumerate() {
        // The same sum as `last` in play, so it never reads past it.
        let x = frac + j as f64 * speed;
        let i = x as usize;
        let c = k.weights(((x - i as f64) * 4_294_967_296.0) as u32);
        // Frames i - 3 to i + 4.
        let at = lead + i + 1 - NEAR_HALF;
        if ch == 2 {
            let w: &[f32; 2 * NEAR_TAPS] =
                g[2 * at..2 * (at + NEAR_TAPS)].try_into().expect("taps");
            (o[0], o[1]) = near_sum2(&c, w);
        } else {
            let mut a = [0.0f32; NEAR_TAPS];
            for (m, x) in a.iter_mut().enumerate() {
                *x = g[(at + m) * ch];
            }
            let v = near_sum(&c, &a);
            (o[0], o[1]) = (v, v);
        }
    }
}

/// The band-limited read of the gathered frames (pos is at `lead`)
/// into `out`, stereo: each frame a sum of its neighbours weighted by
/// the kernel `k`, stretched by the speed (up to [`MAX_STRETCH`]) so it
/// cuts at the output's Nyquist frequency (the 8-point read's a little
/// under), and weights summed to 1. The taps walk the table in fixed
/// point, half a side at a time.
#[allow(clippy::too_many_arguments)]
fn sinc(k: &Kernel, g: &[f32], ch: usize, lead: usize, frac: f64, speed: f64, out: &mut [f32]) {
    const ONE: f64 = (1u64 << 16) as f64;
    const INV: f32 = 1.0 / (1u32 << 16) as f32;
    let tab = k.table();
    let mask = tab.len() - 1;
    let stretch = speed.clamp(1.0, MAX_STRETCH);
    let r = reach(k, speed);
    // Table steps between neighbouring frames, in fixed point.
    let per = k.steps() as f64 / stretch;
    let step = (per * ONE) as u32;
    let last = ch - 1;
    let tap = |pos: u32| {
        let i = (pos >> 16) as usize;
        let a = tab[i & mask];
        a + (pos & 0xFFFF) as f32 * INV * (tab[(i + 1) & mask] - a)
    };
    for (j, o) in out.chunks_exact_mut(2).enumerate() {
        let x = frac + j as f64 * speed;
        let i = x as usize;
        let t = x - i as f64;
        // The frames round the place: r before it and up to it, then r
        // after.
        let at = (lead + i + 1 - r) * ch;
        let win = &g[at..at + 2 * r * ch];
        let (before, after) = win.split_at(r * ch);
        let (mut a, mut b, mut total) = (0.0f32, 0.0f32, 0.0f32);
        // Frame i, i - 1, ...: t, t + 1, ... frames from the place.
        let mut pos = (t * per * ONE) as u32;
        for f in before.chunks_exact(ch).rev() {
            let w = tap(pos);
            a += w * f[0];
            b += w * f[last];
            total += w;
            pos += step;
        }
        // Frame i + 1, i + 2, ...: 1 - t, 2 - t, ... frames from it.
        let mut pos = ((1.0 - t) * per * ONE) as u32;
        for f in after.chunks_exact(ch) {
            let w = tap(pos);
            a += w * f[0];
            b += w * f[last];
            total += w;
            pos += step;
        }
        let norm = if total == 0.0 { 0.0 } else { 1.0 / total };
        o[0] = a * norm;
        o[1] = b * norm;
    }
}

/// Frames a band-limited read looks at on each side at `speed`.
fn reach(k: &Kernel, speed: f64) -> usize {
    (k.zeros() as f64 * speed.clamp(1.0, MAX_STRETCH)).ceil() as usize
}
