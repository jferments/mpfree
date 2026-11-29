//! Reverse (the audio tracks rethink, phase 6.1.2): a region plays the
//! same stretch of its recording backwards, read from memory with no copy
//! made. Reverse twice is the region as it was, playing sample for sample
//! as before; a rising sweep plays falling, frame for frame; a slip and
//! then Reverse reads the slipped stretch backwards; a reversed region
//! split in two meets itself straight; following the tempo it reads
//! backwards too; a clip's region plays backwards; one UNDO takes it
//! back.

use mpfree_audiotracks::clips::ClipPlay;
use mpfree_audiotracks::save::{TakeFile, TrackFile};
use mpfree_audiotracks::{
    Answer, AudioTracks, Change, ClipRegion, Command as A, FollowTempo, Input, Monitor, Plays,
    RecordingId, Region, Slip,
};
use mpfree_transport::time::{TempoMap, PPQ};
use mpfree_transport::{Block, Command as T, Transport};

const RATE: u32 = 22_050;
const BEAT: i64 = PPQ as i64;
const BAR: i64 = 4 * BEAT;
const START: u64 = 10_000;
/// Frames clear of a region's edges, past the player's crossfades.
const EDGE: usize = 600;

fn beat_frames(bpm: f64) -> f64 {
    60.0 * f64::from(RATE) / bpm
}

fn take(id: u16, bpm: f64, audio: Vec<f32>) -> TakeFile {
    TakeFile {
        prov: None,
        id,
        rec: RecordingId(800 + u128::from(id)),
        track: 0,
        group: id,
        pass: 0,
        bpm,
        varied: false,
        stretched: None,
        anchor: 0.0,
        frames: audio.len(),
        channels: 1,
        file: String::new(),
        path: None,
        audio,
    }
}

/// A take `frames` long rising from nothing, a different value on every
/// frame.
fn sweep(id: u16, frames: usize) -> TakeFile {
    let audio = (0..frames)
        .map(|j| 0.6 * (j + 1) as f32 / frames as f32)
        .collect();
    take(id, 120.0, audio)
}

/// A take of `beats` beats made at `bpm`, a click on every beat (the first
/// at frame 0), each beat's click a little louder than the last.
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
    take(id, bpm, audio)
}

fn region(start: i64, end: i64, follow: FollowTempo, bpm: f64) -> Region {
    Region {
        follow,
        ..Region::of(start, end, 0, (0, 0.0), bpm)
    }
}

struct Rig {
    t: Transport,
    a: AudioTracks,
    b: Block,
    frame: u64,
    out: Vec<f32>,
    /// What track 0 plays from a frame on (the arranger's answer).
    plays: Vec<(u64, Plays<'static>)>,
}

impl Rig {
    fn new(bpm: f64, takes: Vec<TakeFile>, regions: Vec<Region>) -> Rig {
        let mut r = Rig {
            t: Transport::new(RATE, bpm).unwrap(),
            a: AudioTracks::new(RATE, 30),
            b: Block::new(),
            frame: 0,
            out: Vec::new(),
            plays: Vec::new(),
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
            let p0 = self.frame;
            assert!(self.t.process(n as u32, &mut self.b));
            let before = self
                .plays
                .iter()
                .rev()
                .find(|(at, _)| *at < p0)
                .map(|p| p.1);
            let b = &self.b;
            let changes: Vec<Change> = self
                .plays
                .iter()
                .filter(|(at, _)| (p0..p0 + n as u64).contains(at))
                .map(|&(at, plays)| Change {
                    frame: (at - p0) as u32,
                    tick: b
                        .spans()
                        .iter()
                        .find(|s| (at - p0) as u32 >= s.offset)
                        .map_or(0.0, |s| s.tick_at(at).round()),
                    plays,
                    muted: false,
                    ring: false,
                })
                .collect();
            let answer = [Answer {
                start: before.unwrap_or(Plays::Song),
                muted: false,
                changes: &changes,
                superseded: 0,
            }];
            mix[..2 * n].fill(0.0);
            let map = *self.t.tempo_map();
            self.a
                .process_with(&self.b, &map, &inp[..2 * n], &mut mix[..2 * n], &answer);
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
        self.left_from(at)
    }

    fn left_from(&self, at: u64) -> Vec<f32> {
        self.out[2 * at as usize..]
            .iter()
            .step_by(2)
            .copied()
            .collect()
    }
}

/// The loudest frame of `v` within `w` of frame `at`.
fn peak(v: &[f32], at: usize, w: usize) -> f32 {
    v[at.saturating_sub(w)..(at + w).min(v.len())]
        .iter()
        .fold(0.0f32, |m, x| m.max(x.abs()))
}

#[test]
fn reverse_twice_is_the_region_as_it_was_and_plays_as_before() {
    // As values: Off and following the tempo, between frames and slipped.
    let map = TempoMap::constant(120.0).unwrap();
    for follow in [FollowTempo::Off, FollowTempo::Repitch] {
        let mut g = Region {
            phase: 0.25,
            ..region(BEAT, 3 * BAR + 7, follow, 100.0)
        };
        g.slip_by(37.5);
        let before = g;
        g.reverse_it(&map, RATE);
        assert!(g.reverse);
        assert_ne!(
            (g.src, g.phase, g.slip),
            (before.src, before.phase, before.slip)
        );
        assert_eq!(
            (g.start, g.end, g.gain),
            (before.start, before.end, before.gain)
        );
        g.reverse_it(&map, RATE);
        assert_eq!(g, before, "{follow:?}");
    }

    // A project opened at another rate scales the recording's frame
    // `-1 - src`: frame 44 100 at 44.1 kHz is frame 48 000 at 48 kHz.
    let mut g = Region {
        reverse: true,
        ..Region::of(0, BAR, 0, (-44_101, 0.0), 120.0)
    };
    g.scale_src(48_000.0, 44_100.0);
    assert_eq!(g.src, -48_001);
    assert!(g.phase.abs() < 1e-6);

    // Played: sample for sample as before, and no copy made.
    let len = (8.0 * beat_frames(120.0)) as u64;
    let plain = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 2 * BAR, FollowTempo::Off, 120.0)],
    )
    .play(len);
    let mut r = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 2 * BAR, FollowTempo::Off, 120.0)],
    );
    let memory = r.a.memory();
    for _ in 0..2 {
        r.edit(A::Reverse { track: 0, at: BEAT });
    }
    assert!(!r.a.regions(0)[0].reverse);
    assert_eq!(r.play(len), plain);
    assert_eq!(r.a.copy_bytes(), (0, 0), "no copy");
    assert_eq!(r.a.memory(), memory, "nothing more in memory");
}

#[test]
fn a_rising_sweep_reversed_plays_falling_frame_for_frame() {
    // A bar at 120 BPM is 44 100 frames at 22 050 a second.
    let l = 44_100usize;
    let rig = || {
        Rig::new(
            120.0,
            vec![sweep(0, l + 2_000)],
            vec![region(0, BAR, FollowTempo::Off, 120.0)],
        )
    };
    let fwd = rig().play(l as u64 + 1_000);
    let mut r = rig();
    r.edit(A::Reverse { track: 0, at: 0 });
    let g = r.a.regions(0)[0];
    assert_eq!(
        (g.start, g.end, g.src, g.reverse),
        (0, BAR, -(l as i64), true)
    );
    let back = r.play(l as u64 + 1_000);
    assert!(fwd[EDGE] < fwd[l - EDGE], "forwards it rises");
    assert!(back[EDGE] > back[l - EDGE], "backwards it falls");
    for e in EDGE..l - EDGE {
        assert_eq!(back[e], fwd[l - 1 - e], "frame {e}");
    }
    assert_eq!(r.a.stats().missed, 0);
}

#[test]
fn a_slip_then_reverse_reads_the_slipped_stretch_backwards() {
    let l = 44_100usize;
    let beat = 11_025usize;
    let rig = || {
        Rig::new(
            120.0,
            vec![sweep(0, l + 2_000)],
            vec![region(0, BAR, FollowTempo::Off, 120.0)],
        )
    };
    let plain = rig().play(l as u64 + 1_000);
    // A beat later: it plays the recording's frames from -11 025; turned
    // round, its first frame is the recording's 33 074 and its last beat
    // is before the recording's start: silence.
    let mut r = rig();
    r.edit(A::Slip {
        track: 0,
        at: 0,
        by: Slip::Ticks(BEAT),
    });
    r.edit(A::Reverse { track: 0, at: 0 });
    let g = r.a.regions(0)[0];
    assert_eq!((g.src, g.slip), (-(l as i64) + beat as i64, -11_025.0));
    assert_eq!(g.slip_words(&r.map(), RATE), "\u{2013}1 beat");
    let back = r.play(l as u64 + 1_000);
    let last = l - beat - 1;
    for e in EDGE..last - EDGE {
        assert_eq!(back[e], plain[last - e], "frame {e}");
    }
    assert!(
        back[last + 8..l - EDGE].iter().all(|&v| v == 0.0),
        "silence where the slip reaches before the recording"
    );
}

#[test]
fn a_reversed_region_split_in_two_meets_itself_straight() {
    let len = (8.0 * beat_frames(120.0)) as u64;
    let rig = || {
        Rig::new(
            120.0,
            vec![clicks(0, 120.0, 16)],
            vec![region(0, 2 * BAR, FollowTempo::Off, 120.0)],
        )
    };
    let mut whole = rig();
    whole.edit(A::Reverse { track: 0, at: 0 });
    let want = whole.play(len);
    let mut r = rig();
    r.edit(A::Reverse { track: 0, at: 0 });
    r.edit(A::Split { track: 0, at: BAR });
    let map = r.map();
    let [a, b] = [r.a.regions(0)[0], r.a.regions(0)[1]];
    assert!(a.reverse && b.reverse);
    let len_a = a.frames_to(&map, a.start as f64, a.end as f64, RATE);
    assert_eq!(
        b.src,
        a.src + a.src_len(len_a, RATE),
        "the parts meet straight"
    );
    assert_eq!(r.play(len), want, "and play as the whole did");
    // Reversed again, each part on its own: each plays its own stretch
    // forwards, the parts swapped round.
    r.edit(A::Reverse { track: 0, at: 0 });
    r.edit(A::Reverse { track: 0, at: BAR });
    let [a2, b2] = [r.a.regions(0)[0], r.a.regions(0)[1]];
    assert_eq!((a2.src, b2.src), (88_200 / 2, 0));
}

#[test]
fn one_undo_takes_a_reverse_back() {
    let mut r = Rig::new(
        120.0,
        vec![clicks(0, 120.0, 16)],
        vec![region(0, 2 * BAR, FollowTempo::Off, 120.0)],
    );
    let before = r.a.regions(0)[0];
    r.edit(A::Reverse { track: 0, at: 0 });
    assert!(r.a.regions(0)[0].reverse);
    r.edit(A::Undo);
    assert_eq!(r.a.regions(0)[0], before);
    r.edit(A::Redo);
    assert!(r.a.regions(0)[0].reverse);
    // Nothing at that tick: refused, counted.
    let refused = r.a.stats().refused;
    r.edit(A::Reverse {
        track: 0,
        at: 5 * BAR,
    });
    assert_eq!(r.a.stats().refused, refused + 1);
}

#[test]
fn following_the_tempo_a_reversed_region_reads_backwards_too() {
    // Made at 120, played at 100 on Repitch: its four clicks a beat of the
    // song apart, louder each beat; reversed, quieter each beat.
    let rig = || {
        Rig::new(
            100.0,
            vec![clicks(0, 120.0, 8)],
            vec![region(0, BAR, FollowTempo::Repitch, 120.0)],
        )
    };
    let beat = beat_frames(100.0);
    let len = (4.0 * beat) as u64;
    let fwd = rig().play(len);
    let ups: Vec<f32> = (1..4)
        .map(|k| peak(&fwd, (k as f64 * beat) as usize, 12))
        .collect();
    assert!(ups[0] < ups[1] && ups[1] < ups[2], "{ups:?}");
    let mut r = rig();
    r.edit(A::Reverse { track: 0, at: 0 });
    let back = r.play(len);
    // The recording's beat 3 first, a frame before the song's beat 1 (the
    // recording's last frame of the bar is turned to the first).
    let downs: Vec<f32> = (1..4)
        .map(|k| peak(&back, (k as f64 * beat) as usize, 12))
        .collect();
    assert!(downs[0] > downs[1] && downs[1] > downs[2], "{downs:?}");
    for (u, d) in ups.iter().zip(downs.iter().rev()) {
        assert!((u - d).abs() < 0.01, "the same clicks: {ups:?} {downs:?}");
    }
    assert_eq!(r.a.stats().missed, 0);
}

#[test]
fn a_clips_region_played_backwards_plays_its_sweep_falling() {
    let l = 44_100usize;
    let clip = |reverse: bool| -> Plays<'static> {
        let regions: &'static [ClipRegion] = Box::leak(Box::new([ClipRegion {
            start: 0,
            end: BAR,
            rec: RecordingId(800),
            src: if reverse { -(l as i64) } else { 0 },
            phase: 0.0,
            gain: 1.0,
            fade_in: 0,
            fade_out: 0,
            into: 0,
            left: 0,
            follow: FollowTempo::Off,
            keep_pitch: false,
            bpm: 0.0,
            reverse,
        }]));
        Plays::Clip(ClipPlay {
            regions,
            origin: 0.0,
            len: BAR,
            last_frame: l as i64 + if reverse { -(l as i64) } else { 0 },
            gain: 1.0,
            clip: 1,
            stamp: 1 + u64::from(reverse),
        })
    };
    let heard = |reverse: bool| {
        let mut r = Rig::new(120.0, vec![sweep(0, l + 2_000)], vec![]);
        let at = r.frame;
        assert!(r.t.command(at, T::PlayStart));
        r.plays.push((at, clip(reverse)));
        r.run(at + l as u64 + 1_000);
        assert_eq!(r.a.stats().missed, 0);
        r.left_from(at)
    };
    let (fwd, back) = (heard(false), heard(true));
    assert!(fwd[EDGE] < fwd[l - EDGE] && back[EDGE] > back[l - EDGE]);
    for e in EDGE..l - EDGE {
        assert_eq!(back[e], fwd[l - 1 - e], "frame {e}");
    }
}
