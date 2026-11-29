//! Slip (the audio tracks rethink, phase 6.1): the audio moves inside a
//! region, the region stays where it is. A slip by a beat and back plays
//! sample for sample as before; audio slipped past the recording's start
//! plays silence there; regions at different tempos move the same
//! musical amount; a slipped region split in two still meets itself
//! straight; one UNDO takes a slip back; the reading's words.
//!
//! The takes have a click on every beat (a narrow pulse at its own
//! level), so where a beat lands shows to the frame.

use mpfree_audiotracks::save::{TakeFile, TrackFile};
use mpfree_audiotracks::{
    AudioTracks, Command as A, FollowTempo, Input, Monitor, RecordingId, Region, Slip,
};
use mpfree_transport::time::{TempoMap, PPQ};
use mpfree_transport::{Block, Command as T, Transport};

const RATE: u32 = 22_050;
const BEAT: i64 = PPQ as i64;
const BAR: i64 = 4 * BEAT;
const START: u64 = 10_000;

fn beat_frames(bpm: f64) -> f64 {
    60.0 * f64::from(RATE) / bpm
}

/// A take of `beats` beats made at `bpm`, a click on every beat (the
/// first at frame 0), each beat's click a little louder than the last.
fn clicks(id: u16, bpm: f64, beats: usize) -> TakeFile {
    let per = beat_frames(bpm);
    let frames = (beats as f64 * per).ceil() as usize + 64;
    let audio = (0..frames)
        .map(|j| {
            let b = (j as f64 / per).round();
            let d = (j as f64 - b * per) / 2.0;
            (0.3 + 0.02 * b) as f32 * (-0.5 * d * d).exp() as f32
        })
        .collect();
    TakeFile {
        prov: None,
        id,
        rec: RecordingId(700 + u128::from(id)),
        track: 0,
        group: id,
        pass: 0,
        bpm,
        varied: false,
        stretched: None,
        anchor: 0.0,
        frames,
        channels: 1,
        file: String::new(),
        path: None,
        audio,
    }
}

fn region(take: u16, start: i64, end: i64, follow: FollowTempo, bpm: f64) -> Region {
    Region {
        follow,
        ..Region::of(start, end, take, (0, 0.0), bpm)
    }
}

struct Rig {
    t: Transport,
    a: AudioTracks,
    b: Block,
    frame: u64,
    out: Vec<f32>,
}

impl Rig {
    fn new(bpm: f64, takes: Vec<TakeFile>, regions: Vec<Region>) -> Rig {
        let mut r = Rig {
            t: Transport::new(RATE, bpm).unwrap(),
            a: AudioTracks::new(RATE, 30),
            b: Block::new(),
            frame: 0,
            out: Vec::new(),
        };
        for tk in takes {
            assert!(r.a.load_take(tk).is_ok());
        }
        assert!(r.a.load_track(&TrackFile {
            index: 0,
            id: 0,
            input: Input::Left,
            monitor: Monitor::Auto,
            from: String::new(),
            regions,
        }));
        r.run(START);
        assert_eq!(r.a.loading(), 0, "the takes copy in before START");
        r
    }

    fn map(&self) -> TempoMap {
        *self.t.tempo_map()
    }

    /// Send `c` and let a period apply it, stopped.
    fn edit(&mut self, c: A) {
        assert!(self.a.command(c));
        let to = self.frame + 256;
        self.run(to);
    }

    fn run(&mut self, frame: u64) {
        let period = 256;
        let inp = vec![0.0f32; 2 * period];
        let mut mix = vec![0.0f32; 2 * period];
        while self.frame < frame {
            let n = (period as u64).min(frame - self.frame) as usize;
            assert!(self.t.process(n as u32, &mut self.b));
            mix[..2 * n].fill(0.0);
            let map = *self.t.tempo_map();
            self.a
                .process(&self.b, &map, &inp[..2 * n], &mut mix[..2 * n]);
            self.out.extend_from_slice(&mix[..2 * n]);
            self.frame += n as u64;
        }
    }

    /// Play from the song's start for `frames`, and give the left channel
    /// from the start.
    fn play(&mut self, frames: u64) -> Vec<f32> {
        let at = self.frame;
        assert!(self.t.command(at, T::PlayStart));
        self.run(at + frames);
        self.out[2 * at as usize..]
            .iter()
            .step_by(2)
            .copied()
            .collect()
    }
}

#[test]
fn a_slip_by_a_beat_moves_the_audio_not_the_region_and_back_plays_as_before() {
    let len = (8.0 * beat_frames(120.0)) as u64;
    let plain = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 0, 2 * BAR, FollowTempo::Off, 120.0)],
    )
    .play(len);

    // A beat later: the region stays on 0..2 bars, the first beat is
    // silent (before the recording's start) and beat 1 plays the click
    // beat 0 played.
    let mut r = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 0, 2 * BAR, FollowTempo::Off, 120.0)],
    );
    r.edit(A::Slip {
        track: 0,
        at: BEAT,
        by: Slip::Ticks(BEAT),
    });
    let g = r.a.regions(0)[0];
    assert_eq!((g.start, g.end, g.src), (0, 2 * BAR, -11_025));
    assert_eq!(g.slip, 11_025.0);
    assert_eq!(g.slip_words(&r.map(), RATE), "+1 beat");
    let later = r.play(len);
    let beat = beat_frames(120.0) as usize;
    assert!(
        later[..beat - 4].iter().all(|&v| v == 0.0),
        "silence before the recording's start"
    );
    assert!(
        later[beat..beat + 8].iter().any(|&v| v > 0.25),
        "beat 0's click on beat 1"
    );
    assert_eq!(
        &later[2 * beat..3 * beat],
        &plain[beat..2 * beat],
        "a beat later, frame for frame"
    );

    // And back: sample for sample as it was.
    let mut r = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 0, 2 * BAR, FollowTempo::Off, 120.0)],
    );
    r.edit(A::Slip {
        track: 0,
        at: BEAT,
        by: Slip::Ticks(BEAT),
    });
    r.edit(A::Slip {
        track: 0,
        at: BEAT,
        by: Slip::Ticks(-BEAT),
    });
    let g = r.a.regions(0)[0];
    assert_eq!((g.src, g.phase, g.slip), (0, 0.0, 0.0));
    assert_eq!(g.slip_words(&r.map(), RATE), "0");
    assert_eq!(r.play(len), plain, "a slip and back plays as before");
}

#[test]
fn one_undo_takes_a_slip_back() {
    let mut r = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 0, 2 * BAR, FollowTempo::Off, 120.0)],
    );
    let before = r.a.regions(0)[0];
    r.edit(A::Slip {
        track: 0,
        at: 0,
        by: Slip::Ms(250.0),
    });
    assert_ne!(r.a.regions(0)[0], before);
    r.edit(A::Undo);
    assert_eq!(r.a.regions(0)[0], before);
    r.edit(A::Redo);
    assert_eq!(r.a.regions(0)[0].slip, 250.0 * f64::from(RATE) / 1000.0);
}

#[test]
fn regions_at_different_tempos_slip_the_same_musical_amount() {
    // Made at 120 and at 100, both following the song's tempo (Repitch):
    // a beat is 11 025 frames of one and 13 230 of the other.
    let mut r = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16), clicks(1, 100.0, 16)],
        vec![
            region(0, 0, BAR, FollowTempo::Repitch, 120.0),
            region(1, BAR, 2 * BAR, FollowTempo::Repitch, 100.0),
        ],
    );
    r.edit(A::Slip {
        track: 0,
        at: 0,
        by: Slip::Ticks(BEAT),
    });
    r.edit(A::Slip {
        track: 0,
        at: BAR,
        by: Slip::Ticks(BEAT),
    });
    let map = r.map();
    let [a, b] = [r.a.regions(0)[0], r.a.regions(0)[1]];
    assert_eq!((a.slip, b.slip), (11_025.0, 13_230.0));
    assert_eq!(
        (a.slip_words(&map, RATE), b.slip_words(&map, RATE)),
        ("+1 beat".to_string(), "+1 beat".to_string())
    );
    // Off, a beat is the song's: at 90 BPM, 14 700 frames.
    let mut r = Rig::new(
        90.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 0, BAR, FollowTempo::Off, 120.0)],
    );
    r.edit(A::Slip {
        track: 0,
        at: 0,
        by: Slip::Ticks(-BEAT / 4 * 3),
    });
    let g = r.a.regions(0)[0];
    assert_eq!(g.slip, -11_025.0);
    assert_eq!(g.slip_words(&r.map(), RATE), "\u{2013}3/16");
}

#[test]
fn the_reading_says_beats_for_whole_sixteenths_else_ms() {
    let map = TempoMap::constant(120.0).unwrap();
    let mut g = region(0, 0, BAR, FollowTempo::Off, 120.0);
    let words = |g: &Region| g.slip_words(&map, RATE);
    g.slip_by(g.slip_frames(Slip::Ticks(2 * BEAT), &map, RATE));
    assert_eq!(words(&g), "+2 beats");
    g.slip_by(g.slip_frames(Slip::Ticks(BEAT / 4), &map, RATE));
    assert_eq!(words(&g), "+9/16");
    g.slip_by(g.slip_frames(Slip::Ms(1.0), &map, RATE));
    assert_eq!(
        words(&g),
        "+1126 ms",
        "a 16th is 125 ms; once SHIFT has stepped it, ms"
    );
    let mut h = region(0, 0, BAR, FollowTempo::Off, 120.0);
    h.slip_by(h.slip_frames(Slip::Ms(-12.0), &map, RATE));
    assert_eq!(words(&h), "\u{2013}12 ms");
    // The fraction stays in its phase, so twelve 1 ms steps and back land
    // exactly where it started.
    for _ in 0..12 {
        h.slip_by(h.slip_frames(Slip::Ms(1.0), &map, RATE));
    }
    assert_eq!((h.src, h.slip), (0, 0.0));
    assert!(h.phase.abs() < 1e-3, "{}", h.phase);
}

#[test]
fn a_slipped_region_split_in_two_keeps_its_slip_and_meets_itself_straight() {
    let mut r = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 0, 2 * BAR, FollowTempo::Off, 120.0)],
    );
    r.edit(A::Slip {
        track: 0,
        at: 0,
        by: Slip::Ms(10.0),
    });
    r.edit(A::Split { track: 0, at: BAR });
    let map = r.map();
    let [a, b] = [r.a.regions(0)[0], r.a.regions(0)[1]];
    assert_eq!((a.slip, b.slip), (220.5, 220.5));
    assert_eq!(
        (a.slip_words(&map, RATE), b.slip_words(&map, RATE)),
        ("+10 ms".into(), "+10 ms".into())
    );
    let len_a = a.frames_to(&map, a.start as f64, a.end as f64, RATE);
    assert_eq!(
        b.src,
        a.src + a.src_len(len_a, RATE),
        "the parts meet straight"
    );
}
