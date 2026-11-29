//! Prints and fits against a real transport: a loop recorded at one tempo
//! plays at another with its pitch kept once its print is in, stops
//! playing it when its layers change, joins up at its loop point, fits
//! itself to the tempo when overdubbed (undone and redone with a dip), and
//! gives the same output for any period size. On time (a loop's Tempo,
//! audio tracks phase 5d.4), a print comes in at the loop's loop point,
//! and an overdub lets it in at once; the other tests keep the pitch, so a
//! print comes in as soon as it is handed in.
//!
//! 22.05 kHz at 240 BPM in 4/4 makes a bar exactly 22 050 frames (1 s); at
//! 200 BPM it is 26 460.

use mpfree_looper::print::{frames_at, print};
use mpfree_looper::{
    Command as L, Edit, LayerCommand as Lc, LoopTempo, Looper, Phase, Print, Step, TempoFollow,
    FADE,
};
use mpfree_transport::{Block, Command as T, Transport};

const RATE: u32 = 22_050;
const BAR: usize = 22_050;
const BAR_TICKS: i64 = 3_840;
const SLOW_BAR: usize = 26_460;

struct Rig {
    t: Transport,
    l: Looper,
    b: Block,
    period: usize,
    frame: u64,
    input: Vec<f32>,
    mix: Vec<f32>,
    out: Vec<f32>,
}

impl Rig {
    fn new(period: usize) -> Rig {
        Rig {
            t: Transport::new(RATE, 240.0).unwrap(),
            l: Looper::new(RATE, 20),
            b: Block::new(),
            period,
            frame: 0,
            input: vec![0.0; 2 * period],
            mix: vec![0.0; 2 * period],
            out: Vec::new(),
        }
    }

    fn cmd(&mut self, c: L) {
        assert!(self.l.command(c));
    }

    fn run(&mut self, to: u64, input: &dyn Fn(u64) -> [f32; 2]) {
        while self.frame < to {
            let n = (self.period as u64).min(to - self.frame) as usize;
            for i in 0..n {
                let x = input(self.frame + i as u64);
                self.input[2 * i] = x[0];
                self.input[2 * i + 1] = x[1];
            }
            self.mix[..2 * n].fill(0.0);
            assert!(self.t.process(n as u32, &mut self.b));
            self.l
                .process(&self.b, &self.input[..2 * n], &mut self.mix[..2 * n]);
            self.out.extend_from_slice(&self.mix[..2 * n]);
            self.frame += n as u64;
        }
    }

    fn left(&self, f: u64) -> f32 {
        self.out[2 * f as usize]
    }

    /// Cycles a second of the left channel in `a..b` (rising zero
    /// crossings).
    fn pitch(&self, a: u64, b: u64) -> f64 {
        let ups = (a + 1..b)
            .filter(|&f| self.left(f - 1) < 0.0 && self.left(f) >= 0.0)
            .count();
        ups as f64 * f64::from(RATE) / (b - a) as f64
    }

    /// The biggest jump between neighbouring output frames in `a..b`.
    fn max_step(&self, a: u64, b: u64) -> f32 {
        (a + 1..b)
            .map(|f| {
                let (l0, l1) = (self.out[2 * (f - 1) as usize], self.out[2 * f as usize]);
                let (r0, r1) = (
                    self.out[2 * (f - 1) as usize + 1],
                    self.out[2 * f as usize + 1],
                );
                (l1 - l0).abs().max((r1 - r0).abs())
            })
            .fold(0.0, f32::max)
    }

    /// Bounce loop 0 for a print and make it for `bpm`.
    fn make_print(&mut self, bpm: f64) -> Print {
        let s = self.l.loop_status(0).unwrap();
        self.l
            .bounce_print(0, Vec::with_capacity(2 * s.frames))
            .unwrap();
        let to = self.frame + s.frames as u64;
        while self.l.bounce_progress().is_some_and(|p| p < 1.0) && self.frame < to {
            let f = self.frame + self.period as u64;
            self.run(f, &silence);
        }
        let b = self.l.take_bounce().expect("bounced");
        assert!(b.dry && b.complete);
        assert_eq!(b.version, s.version);
        assert_eq!(b.rate, s.rate);
        print(&b, RATE, frames_at(s.ticks, bpm, RATE)).unwrap()
    }
}

/// 441 Hz, 50 frames a cycle: a bar holds 441 whole cycles.
fn sine(f: u64) -> [f32; 2] {
    let x = 0.5 * (f as f64 * std::f64::consts::TAU / 50.0).sin() as f32;
    [x, x]
}

fn silence(_: u64) -> [f32; 2] {
    [0.0; 2]
}

fn noise(f: u64) -> [f32; 2] {
    let h = |s: u64| {
        let mut x = f.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(s);
        x ^= x >> 29;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 32;
        (x % 10_000) as f32 / 10_000.0 - 0.5
    };
    [0.2 * h(1), 0.2 * h(2)]
}

/// A one-bar loop of the sine from bar 1, set to keep its pitch (a print
/// comes in as soon as it is handed in), then the tempo down to 200 BPM.
/// Returns the frame where the slower tempo has surely begun.
fn recorded(r: &mut Rig) -> u64 {
    recorded_keeping(r, true)
}

/// [`recorded`], keeping its pitch or (`false`) on time, as a new loop is.
fn recorded_keeping(r: &mut Rig, keep_pitch: bool) -> u64 {
    r.cmd(L::SetBars(Some(1)));
    r.cmd(L::Record);
    assert!(r.t.command(0, T::Play));
    r.run(BAR as u64 + 512, &sine);
    assert_eq!(r.l.status().phase, Phase::Playing);
    assert_eq!(r.l.status().frames, BAR);
    assert_eq!(
        r.l.status().tempo,
        LoopTempo::default(),
        "a new loop: Stretch, on time"
    );
    if keep_pitch {
        r.cmd(L::SetTempo(LoopTempo {
            follow: TempoFollow::Stretch,
            keep_pitch: true,
        }));
    }
    assert!(r.t.command(r.frame, T::SetTempo(200.0)));
    r.run(r.frame + 4096, &silence);
    r.frame
}

#[test]
fn a_print_plays_at_another_tempo_with_its_pitch_kept() {
    let mut r = Rig::new(128);
    let slow = recorded(&mut r);
    // Like tape until the print is in: 441 Hz at 200/240 of the speed.
    r.run(slow + 8192, &silence);
    let tape = r.pitch(slow, slow + 8192);
    assert!((tape - 367.5).abs() < 4.0, "tape {tape}");
    assert!(!r.l.status().printed);
    let p = r.make_print(200.0);
    assert_eq!(p.frames, SLOW_BAR);
    r.l.print(0, Some(p)).unwrap();
    let from = r.frame + 2 * FADE as u64;
    r.run(from + 2 * SLOW_BAR as u64, &silence);
    assert!(r.l.status().printed);
    let kept = r.pitch(from, from + SLOW_BAR as u64);
    assert!((kept - 441.0).abs() < 3.0, "print {kept}");
    // It loops every 26 460 frames, sample for sample, and joins up with
    // no click at its loop point.
    for f in from..from + 2000 {
        let (a, b) = (r.left(f), r.left(f + SLOW_BAR as u64));
        assert!((a - b).abs() < 1e-4, "{f}: {a} then {b}");
    }
    let step = r.max_step(from, from + 2 * SLOW_BAR as u64);
    assert!(step < 0.08, "biggest step {step}");
    // Taking it away fades back to tape; the old one waits to be dropped.
    r.l.print(0, None).unwrap();
    r.run(r.frame + 2 * FADE as u64 + 128, &silence);
    assert!(!r.l.status().printed);
    assert!(r.l.take_print(0).is_some());
}

#[test]
fn a_change_to_the_layers_stops_the_print() {
    let mut r = Rig::new(64);
    recorded(&mut r);
    let p = r.make_print(200.0);
    r.l.print(0, Some(p)).unwrap();
    r.run(r.frame + 4 * FADE as u64, &silence);
    assert!(r.l.status().printed);
    let v = r.l.status().version;
    // The loop's level and mute leave the layers as they are.
    r.cmd(L::SetLevel(0.5));
    r.run(r.frame + 64, &silence);
    assert_eq!(r.l.status().version, v);
    assert!(r.l.status().printed);
    // A layer's level does not.
    r.l.layer_command(0, Lc::Level(0.8));
    r.run(r.frame + 2 * FADE as u64 + 64, &silence);
    assert_ne!(r.l.status().version, v);
    assert!(!r.l.status().printed);
    // A print from before is no use; one made now plays.
    let p = r.make_print(200.0);
    r.l.print(0, Some(p)).unwrap();
    r.run(r.frame + 4 * FADE as u64, &silence);
    assert!(r.l.status().printed);
    assert!(
        r.l.take_print(0).is_some(),
        "the stale one waits to be dropped"
    );
}

/// The fit scenario at one period size: print in, Overdub (which fits the
/// loop, then records a bar of noise), then Undo, Undo (the fit), Redo.
fn fit_session(period: usize) -> (Rig, Vec<u64>) {
    let mut r = Rig::new(period);
    recorded(&mut r);
    let first = r.l.layer_info(0).unwrap().born;
    // Commands go in on frames every period size here divides.
    let next = |f: u64| f.div_ceil(4096) * 4096;
    let p = r.make_print(200.0);
    let f = next(r.frame);
    r.run(f, &silence);
    r.l.print(0, Some(p)).unwrap();
    let mut marks = Vec::new();
    let f = next(r.frame + 2 * SLOW_BAR as u64);
    r.run(f, &silence);
    assert!(r.l.status().printed);
    marks.push(r.frame);
    r.cmd(L::Overdub);
    if period < 400 {
        let f = r.frame + period as u64;
        r.run(f, &silence);
        let s = r.l.status();
        assert!(s.fitting.is_some() && s.overdub_next, "{s:?}");
    }
    // The fit copies at 64x: done in about 414 frames.
    let f = next(r.frame + 1024);
    r.run(f, &silence);
    let s = r.l.status();
    assert_eq!(s.fitting, None);
    assert_eq!(s.phase, Phase::Overdubbing);
    assert_eq!(s.frames, SLOW_BAR);
    // The fitted layer names the layer it was made from (audio tracks
    // phase 4c.5).
    let fitted = r.l.layer_from(0, 0).unwrap();
    assert_eq!((fitted[0], fitted[1]), (first, 0), "{fitted:?}");
    marks.push(r.frame);
    let f = next(r.frame + SLOW_BAR as u64);
    r.run(f, &noise);
    r.cmd(L::Overdub);
    let f = next(r.frame + 4 * FADE as u64);
    r.run(f, &silence);
    let h = r.l.history();
    assert!(
        // Keep pitch, set as the loop was recorded, is a step too.
        matches!(h.done(), [Step::Tempo(_), Step::Fit(_), Step::Overdub(_)]),
        "{h:?}"
    );
    marks.push(r.frame);
    // Undo the overdub, then the fit: the loop dips and is back as it was.
    r.cmd(L::Undo);
    let f = next(r.frame + 4 * FADE as u64);
    r.run(f, &silence);
    r.cmd(L::Undo);
    let f = next(r.frame + 4 * FADE as u64);
    r.run(f, &silence);
    let s = r.l.status();
    assert_eq!(s.frames, BAR);
    assert_eq!(s.layers, 1);
    assert!(!s.printed, "the print was for the loop before the fit");
    marks.push(r.frame);
    r.cmd(L::Redo);
    let f = next(r.frame + 4 * FADE as u64);
    r.run(f, &silence);
    assert_eq!(r.l.status().frames, SLOW_BAR);
    marks.push(r.frame);
    (r, marks)
}

#[test]
fn overdub_over_a_print_fits_the_loop_first_and_undo_takes_the_fit_back() {
    let (mut r, m) = fit_session(128);
    // No click where the fitted layer takes over from the print (they are
    // the same audio) or where the overdub starts.
    let step = r.max_step(m[0], m[1]);
    assert!(step < 0.08, "biggest step {step}");
    // After Redo the fitted layer plays the print's 441 Hz again, sample
    // for sample (the bar of noise stays undone).
    r.run(r.frame + 8192, &silence);
    let kept = r.pitch(m[4], m[4] + 8192);
    assert!((kept - 441.0).abs() < 3.0, "fitted {kept}");
}

#[test]
fn prints_and_fits_give_the_same_output_for_any_period_size() {
    let (want, wm) = fit_session(1);
    for period in [64, 128, 1024] {
        let (got, gm) = fit_session(period);
        assert_eq!(gm, wm, "period {period}");
        assert_eq!(got.out.len(), want.out.len());
        for (i, (a, b)) in got.out.iter().zip(&want.out).enumerate() {
            assert_eq!(a.to_bits(), b.to_bits(), "period {period}, sample {i}");
        }
    }
}

#[test]
fn a_print_can_only_be_handed_in_once_the_last_one_took_over() {
    let mut r = Rig::new(128);
    recorded(&mut r);
    let p = r.make_print(200.0);
    let q = Print {
        audio: p.audio.clone(),
        frames: p.frames,
        ticks: p.ticks,
        origin: p.origin,
        version: p.version,
    };
    r.l.print(0, Some(p)).unwrap();
    // Still waiting for the next period: the second comes back.
    assert!(r.l.print(0, Some(q)).is_err());
    let bad = Print {
        audio: vec![0.0; 10],
        frames: 100,
        ticks: BAR_TICKS,
        origin: 0,
        version: 0,
    };
    r.run(r.frame + 128, &silence);
    assert!(r.l.print(0, Some(bad)).is_err(), "shorter than its frames");
    assert!(r.l.print(9, None).is_err());
}

/// A one-bar loop of the sine from bar 1, at 240 BPM throughout.
fn recorded_at_tempo(r: &mut Rig) {
    r.cmd(L::SetBars(Some(1)));
    r.cmd(L::Record);
    assert!(r.t.command(0, T::Play));
    r.run(BAR as u64 + 512, &sine);
    assert_eq!(r.l.status().phase, Phase::Playing);
    assert_eq!(r.l.status().frames, BAR);
}

#[test]
fn half_speed_plays_an_octave_down_over_twice_the_bars_and_undo_takes_it_back() {
    let mut r = Rig::new(128);
    recorded_at_tempo(&mut r);
    r.cmd(L::Edit(Edit::Speed(-1)));
    r.run(r.frame + 4 * FADE as u64, &silence);
    let s = r.l.status();
    assert_eq!((s.speed, s.rate), (-1, -1));
    assert_eq!(
        (s.frames, s.ticks),
        (BAR, 2 * BAR_TICKS),
        "the same audio over 2 bars"
    );
    // Like tape until its print is in: 441 Hz an octave down.
    let a = r.frame;
    r.run(a + 8192, &silence);
    let tape = r.pitch(a, a + 8192);
    assert!((tape - 220.5).abs() < 3.0, "tape {tape}");
    // The print at that speed is the audio resampled an octave: twice the
    // frames, the same pitch, and it loops every two bars with no click.
    let p = r.make_print(240.0);
    assert_eq!(p.frames, 2 * BAR);
    r.l.print(0, Some(p)).unwrap();
    let from = r.frame + 2 * FADE as u64;
    r.run(from + 4 * BAR as u64, &silence);
    assert!(r.l.status().printed);
    let printed = r.pitch(from, from + 2 * BAR as u64);
    assert!((printed - 220.5).abs() < 2.0, "print {printed}");
    for f in from..from + 2000 {
        let (a, b) = (r.left(f), r.left(f + 2 * BAR as u64));
        assert!((a - b).abs() < 1e-4, "{f}: {a} then {b}");
    }
    let step = r.max_step(from, from + 4 * BAR as u64);
    assert!(step < 0.04, "biggest step {step}");
    // Undo: as recorded, and the print (for 2 bars) plays no more.
    r.cmd(L::Undo);
    r.run(r.frame + 4 * FADE as u64, &silence);
    let s = r.l.status();
    assert_eq!((s.speed, s.rate, s.ticks), (0, 0, BAR_TICKS));
    assert!(!s.printed);
    let a = r.frame;
    r.run(a + 8192, &silence);
    let back = r.pitch(a, a + 8192);
    assert!((back - 441.0).abs() < 3.0, "back {back}");
    assert!(matches!(
        r.l.history().redo(),
        [Step::Edit(Edit::Speed(-1))]
    ));
}

#[test]
fn double_speed_is_an_octave_up_over_half_the_bars_and_the_speeds_go_both_ways() {
    let mut r = Rig::new(128);
    recorded_at_tempo(&mut r);
    r.cmd(L::Edit(Edit::Speed(1)));
    r.run(r.frame + 4 * FADE as u64, &silence);
    let s = r.l.status();
    assert_eq!((s.speed, s.rate, s.ticks), (1, 1, BAR_TICKS / 2));
    let p = r.make_print(240.0);
    assert_eq!(p.frames, BAR / 2);
    r.l.print(0, Some(p)).unwrap();
    let from = r.frame + 2 * FADE as u64;
    r.run(from + 2 * BAR as u64, &silence);
    let up = r.pitch(from, from + BAR as u64);
    assert!((up - 882.0).abs() < 4.0, "print {up}");
    // From double straight to half: two octaves, four times the ticks.
    r.cmd(L::Edit(Edit::Speed(-1)));
    r.run(r.frame + 4 * FADE as u64, &silence);
    let s = r.l.status();
    assert_eq!((s.speed, s.rate, s.ticks), (-1, -1, 2 * BAR_TICKS));
    // The speed it already has, or past the ends, is refused.
    let refused = r.l.stats().refused;
    r.cmd(L::Edit(Edit::Speed(-1)));
    r.run(r.frame + 256, &silence);
    assert_eq!(r.l.stats().refused, refused + 1);
    assert_eq!(r.l.status().ticks, 2 * BAR_TICKS);
}

#[test]
fn half_speed_at_another_tempo_keeps_the_octave() {
    let mut r = Rig::new(128);
    let slow = recorded(&mut r);
    r.run(slow + 1024, &silence);
    r.cmd(L::Edit(Edit::Speed(-1)));
    r.run(r.frame + 4 * FADE as u64, &silence);
    // At 200 BPM two bars are 52 920 frames: the print is the octave down,
    // stretched to them with its pitch kept.
    let p = r.make_print(200.0);
    assert_eq!(p.frames, 2 * SLOW_BAR);
    r.l.print(0, Some(p)).unwrap();
    let from = r.frame + 2 * FADE as u64;
    r.run(from + 2 * SLOW_BAR as u64, &silence);
    let kept = r.pitch(from, from + 2 * SLOW_BAR as u64);
    assert!((kept - 220.5).abs() < 2.0, "print {kept}");
}

#[test]
fn overdub_at_another_speed_waits_for_its_print_then_fits_and_undo_takes_it_all_back() {
    let mut r = Rig::new(128);
    recorded_at_tempo(&mut r);
    r.cmd(L::Edit(Edit::Speed(-1)));
    r.run(r.frame + 4 * FADE as u64, &silence);
    // Overdub before the print: it waits (a second press calls it off).
    r.cmd(L::Overdub);
    r.run(r.frame + 1024, &silence);
    let s = r.l.status();
    assert_eq!(s.phase, Phase::Playing);
    assert!(s.overdub_next && s.fitting.is_none(), "{s:?}");
    r.cmd(L::Overdub);
    r.run(r.frame + 256, &silence);
    assert!(!r.l.status().overdub_next, "called off");
    r.cmd(L::Overdub);
    r.run(r.frame + 256, &silence);
    assert!(r.l.status().overdub_next);
    // The print comes: the loop fits to it, then the overdub starts.
    let p = r.make_print(240.0);
    r.l.print(0, Some(p)).unwrap();
    r.run(r.frame + 4 * FADE as u64 + 2048, &silence);
    let s = r.l.status();
    assert_eq!(s.phase, Phase::Overdubbing, "{s:?}");
    assert_eq!((s.frames, s.ticks), (2 * BAR, 2 * BAR_TICKS));
    assert_eq!(
        (s.speed, s.rate),
        (-1, 0),
        "the fitted audio plays as it is"
    );
    r.run(r.frame + BAR as u64, &noise);
    r.cmd(L::Overdub);
    r.run(r.frame + 4 * FADE as u64, &silence);
    let h = r.l.history();
    assert!(
        matches!(
            h.done(),
            [Step::Edit(Edit::Speed(-1)), Step::Fit(_), Step::Overdub(_)]
        ),
        "{h:?}"
    );
    // Undo the overdub and the fit: half speed on the first pass again.
    r.cmd(L::Undo);
    r.run(r.frame + 4 * FADE as u64, &silence);
    r.cmd(L::Undo);
    r.run(r.frame + 8 * FADE as u64, &silence);
    let s = r.l.status();
    assert_eq!((s.frames, s.speed, s.rate, s.layers), (BAR, -1, -1, 1));
    // Back to as recorded: no print needed, so an overdub starts at once.
    r.cmd(L::Edit(Edit::Speed(0)));
    r.run(r.frame + 4 * FADE as u64, &silence);
    r.cmd(L::Overdub);
    r.run(r.frame + 256, &silence);
    assert_eq!(r.l.status().phase, Phase::Overdubbing);
}

/// Runs on, a period at a time, until loop 0 comes round to its loop
/// point; the frame of the period it came round in.
fn to_loop_point(r: &mut Rig) -> u64 {
    let mut last = r.l.status().position;
    loop {
        let from = r.frame;
        r.run(from + r.period as u64, &silence);
        let now = r.l.status().position;
        if now < last {
            return from;
        }
        last = now;
    }
}

#[test]
fn on_time_a_print_comes_in_at_the_loop_point() {
    let mut r = Rig::new(128);
    recorded_keeping(&mut r, false);
    let p = r.make_print(200.0);
    // Handed in early in a pass, it waits: the loop plays as tape.
    while r.l.status().position > 0.2 {
        r.run(r.frame + 128, &silence);
    }
    r.l.print(0, Some(p)).unwrap();
    let handed = r.frame;
    let wrap = to_loop_point(&mut r);
    assert!(
        wrap - handed > SLOW_BAR as u64 / 2,
        "a pass on: {}",
        wrap - handed
    );
    let tape = r.pitch(handed + 2 * FADE as u64, wrap);
    assert!(
        (tape - 367.5).abs() < 4.0,
        "tape until the loop point: {tape}"
    );
    // From the loop point (a period, and its fade), its own pitch.
    let from = wrap + 128 + 2 * FADE as u64;
    r.run(from + SLOW_BAR as u64, &silence);
    assert!(r.l.status().printed);
    let kept = r.pitch(from, from + SLOW_BAR as u64 - 512);
    assert!((kept - 441.0).abs() < 3.0, "print {kept}");
    // Taken away, it goes back to tape at the loop point too.
    while r.l.status().position > 0.2 {
        r.run(r.frame + 128, &silence);
    }
    r.l.print(0, None).unwrap();
    r.run(r.frame + 4 * FADE as u64, &silence);
    assert!(r.l.status().printed, "until the loop point");
    to_loop_point(&mut r);
    r.run(r.frame + 128 + 2 * FADE as u64, &silence);
    assert!(!r.l.status().printed);
}

#[test]
fn on_time_an_overdub_lets_a_waiting_print_in_and_fits_to_it() {
    let mut r = Rig::new(128);
    recorded_keeping(&mut r, false);
    let p = r.make_print(200.0);
    while r.l.status().position > 0.2 {
        r.run(r.frame + 128, &silence);
    }
    r.l.print(0, Some(p)).unwrap();
    r.run(r.frame + 256, &silence);
    assert!(!r.l.status().printed);
    // Overdub: the print comes in now, and the loop fits to it first.
    r.cmd(L::Overdub);
    r.run(r.frame + 4 * FADE as u64 + 512, &silence);
    // Well before the loop point it is fitted (its length the print's,
    // at 200) and overdubbing.
    let s = r.l.status();
    assert!(
        s.position < 0.6,
        "well before the loop point: {}",
        s.position
    );
    assert_eq!(s.frames, SLOW_BAR, "fitted: {s:?}");
    assert_eq!(s.phase, Phase::Overdubbing);
    r.run(r.frame + SLOW_BAR as u64, &noise);
    assert_eq!(r.l.status().frames, SLOW_BAR);
}

#[test]
fn keep_pitch_and_repitch_are_the_loops_and_a_new_first_pass_forgets_them() {
    let mut r = Rig::new(128);
    recorded_keeping(&mut r, false);
    let rep = LoopTempo {
        follow: TempoFollow::Repitch,
        keep_pitch: true,
    };
    let v = r.l.status().version;
    r.cmd(L::SetTempo(rep));
    r.run(r.frame + 128, &silence);
    assert_eq!(r.l.status().tempo, rep);
    assert_eq!(r.l.status().version, v, "the sound is as it was");
    // Cleared and recorded again: a new loop keeps its pitch, on time.
    r.cmd(L::Clear);
    r.run(r.frame + 4 * FADE as u64, &silence);
    r.cmd(L::Record);
    r.run(r.frame + 3 * SLOW_BAR as u64, &sine);
    assert_eq!(r.l.status().phase, Phase::Playing);
    assert_eq!(r.l.status().tempo, LoopTempo::default());
}

/// The tempo setting is a step on the loop's history (5d.4b, board 5a's
/// "one step UNDO takes back"): Undo puts the setting before it back,
/// Redo the one it set, and the sound and layers stay. The same setting
/// again makes no step; an empty loop only keeps it.
#[test]
fn the_tempo_setting_is_a_step_undo_takes_back() {
    let mut r = Rig::new(128);
    let rep = LoopTempo {
        follow: TempoFollow::Repitch,
        keep_pitch: false,
    };
    // Empty: kept, no step.
    r.cmd(L::SetTempo(rep));
    r.run(r.frame + 128, &silence);
    assert_eq!(r.l.history().done(), &[]);
    recorded_keeping(&mut r, false);
    let (v, layers) = (r.l.status().version, r.l.status().layers);
    let steps = r.l.history().done().len();
    r.cmd(L::SetTempo(rep));
    r.run(r.frame + 128, &silence);
    let h = r.l.history();
    assert_eq!(h.done().len(), steps + 1);
    assert_eq!(h.done().last(), Some(&Step::Tempo(rep)));
    assert_eq!(r.l.status().tempo, rep);
    // The same again: no step.
    r.cmd(L::SetTempo(rep));
    r.run(r.frame + 128, &silence);
    assert_eq!(r.l.history().done().len(), steps + 1);
    // It is on the one UNDO across the engines, with its transaction.
    let (mut done, mut redo) = (Vec::new(), Vec::new());
    r.l.loop_steps(0, &mut done, &mut redo);
    let last = done.last().copied().unwrap();
    assert_eq!(last.step, Some(Step::Tempo(rep)));
    assert!(last.txn.is_some());
    r.cmd(L::Undo);
    r.run(r.frame + 4 * FADE as u64, &silence);
    let s = r.l.status();
    assert_eq!(s.tempo, LoopTempo::default());
    assert_eq!((s.version, s.layers), (v, layers), "the sound is as it was");
    assert_eq!(r.l.history().redo(), &[Step::Tempo(rep)]);
    r.cmd(L::Redo);
    r.run(r.frame + 4 * FADE as u64, &silence);
    assert_eq!(r.l.status().tempo, rep);
    r.l.loop_steps(0, &mut done, &mut redo);
    assert_eq!(
        done.last().unwrap().txn,
        last.txn,
        "Redo keeps its transaction"
    );
    // While the loop is bounced for a print (which holds every other
    // command back), its Undo and Redo go at once: they change no audio.
    let frames = r.l.loop_status(0).unwrap().frames;
    r.l.bounce_print(0, Vec::with_capacity(2 * frames)).unwrap();
    r.cmd(L::Undo);
    r.run(r.frame + 128, &silence);
    assert!(
        r.l.bounce_progress().is_some_and(|p| p < 1.0),
        "still bouncing"
    );
    assert_eq!(r.l.status().tempo, LoopTempo::default());
    r.cmd(L::Redo);
    r.run(r.frame + 128, &silence);
    assert!(
        r.l.bounce_progress().is_some_and(|p| p < 1.0),
        "still bouncing"
    );
    assert_eq!(r.l.status().tempo, rep);
    while r.l.bounce_progress().is_some_and(|p| p < 1.0) {
        let f = r.frame + r.period as u64;
        r.run(f, &silence);
    }
    assert_eq!(r.l.take_bounce().expect("bounced").version, v);
    // Undo twice: back past it to the layers' steps, the tempo before.
    r.cmd(L::Undo);
    r.run(r.frame + 4 * FADE as u64, &silence);
    assert_eq!(r.l.status().tempo, LoopTempo::default());
}
