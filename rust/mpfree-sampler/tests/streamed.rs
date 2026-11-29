//! Voices that play from the stick (sampler plan step 22b): a layer set to
//! stream ([`EngineView::set_stream`]) reads its sound through the stream
//! layer's player, gathered by the sound thread each part of the block and
//! read wherever the voice renders. It plays what the same sound in memory
//! plays; the stick late is silence, counted, never wrong sound; voices on
//! the lane read what the sound thread gathered; the streamed voice limit
//! takes the oldest; a voice faster than its promise still plays at its
//! own speed. A sound left on the stick (step 22c, [`Source::not_loaded`])
//! plays from there as it does loaded, plays nothing any other way
//! (counted, and named for loading), loads whole in place, and is never
//! written over.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mpfree_lanes::Config as LaneConfig;
use mpfree_sampler::dsp::{Ahdsr, Filter, FilterKind};
use mpfree_sampler::engine::{Engine, EngineView, Event, PadField, PadOut, StreamLayer};
use mpfree_sampler::model::*;
use mpfree_stream::coord::Plan;
use mpfree_stream::msg::SAMPLER_SOURCES;
use mpfree_stream::player::Config;
use mpfree_stream::testkit::{float_wav, folder, Rig};

const RATE: u32 = 44_100;
const BLOCK: usize = 128;
const PAIRS: usize = 8;

/// The first of the sampler's source ids.
fn source(n: usize) -> u16 {
    (SAMPLER_SOURCES.start + n) as u16
}

/// Eight pad channels, as the mixer's.
struct Channels {
    left: Vec<Vec<f32>>,
    right: Vec<Vec<f32>>,
}

impl Channels {
    fn new() -> Channels {
        Channels {
            left: vec![vec![0.0; BLOCK]; PAIRS],
            right: vec![vec![0.0; BLOCK]; PAIRS],
        }
    }

    fn clear(&mut self) {
        for c in self.left.iter_mut().chain(self.right.iter_mut()) {
            c.fill(0.0);
        }
    }

    /// Pad `pad`'s pair this block, interleaved.
    fn pad(&self, pad: usize) -> Vec<f32> {
        self.left[pad]
            .iter()
            .zip(&self.right[pad])
            .flat_map(|(l, r)| [*l, *r])
            .collect()
    }
}

impl PadOut for Channels {
    fn pad(&mut self, _kit: usize, pad: usize) -> Option<(&mut [f32], &mut [f32])> {
        (pad < PAIRS).then(|| (&mut self.left[pad][..], &mut self.right[pad][..]))
    }
}

/// A smooth stereo sound (two slow sines with a little noise, so every
/// frame differs) of `frames` frames.
fn sound(frames: usize, seed: u32) -> Vec<f32> {
    let mut x = seed;
    (0..frames)
        .flat_map(|i| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = ((x >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.01;
            let t = i as f32 / RATE as f32;
            [
                0.5 * (t * 220.0 * std::f32::consts::TAU).sin() + n,
                0.4 * (t * 331.0 * std::f32::consts::TAU).sin() - n,
            ]
        })
        .collect()
}

/// Pads 0 to 4, all on one sound: a one-shot at its own pitch, one tuned
/// down a fourth (the pads' 8-point read), a forward loop held, a gate pad
/// with an envelope and a filter, and one tuned up an octave (the
/// band-limited read).
fn kit(data: &[f32]) -> Project {
    kit_with(data, false)
}

/// [`kit`], its sound left on the stick (not in memory) if `on_stick`.
fn kit_with(data: &[f32], on_stick: bool) -> Project {
    let s = Source::new("long", RATE, 2, data.to_vec()).unwrap();
    let mut p = Project::new();
    if on_stick {
        let off = Source::not_loaded("long", s.id(), RATE, 2, s.frames()).unwrap();
        assert!(!off.loaded() && off.data().is_empty());
        assert_eq!(off.frames(), s.frames());
        p.add_source(off);
    } else {
        p.add_source(s.clone());
    }
    let one = Region::whole(&s);
    let mut down = Region::whole(&s);
    down.tune_cents = -500;
    let mut lp = Region::whole(&s);
    lp.mode = PlayMode::Loop;
    lp.sustain_loop = Some(Loop {
        start: 3_000,
        end: 7_000,
        crossfade: 0,
        mode: LoopMode::Forward,
    });
    let mut gate = Region::whole(&s);
    gate.mode = PlayMode::Gate;
    let mut up = Region::whole(&s);
    up.tune_cents = 1_200;
    p.set_pad(0, Some(Pad::new("one", Layer::new(one))), None)
        .unwrap();
    p.set_pad(1, Some(Pad::new("down", Layer::new(down))), None)
        .unwrap();
    p.set_pad(2, Some(Pad::new("loop", Layer::new(lp))), None)
        .unwrap();
    let mut pad = Pad::new("gate", Layer::new(gate));
    pad.amp = Ahdsr {
        attack_ms: 3.0,
        hold_ms: 0.0,
        decay_ms: 40.0,
        sustain: 0.5,
        release_ms: 20.0,
    };
    pad.filter = Filter {
        kind: FilterKind::LowPass,
        poles: 2,
        cutoff_hz: 2_000.0,
        resonance: 0.3,
        env_octaves: 1.0,
        drive_db: 0.0,
    };
    p.set_pad(3, Some(pad), None).unwrap();
    p.set_pad(4, Some(Pad::new("up", Layer::new(up))), None)
        .unwrap();
    // Part of the sound, faded in and out: where a voice is matters at
    // both ends, and in the middle it doesn't.
    let mut cut = Region::whole(&s);
    cut.start = 1_000;
    cut.end = 12_000;
    cut.fade_in = Fade {
        frames: 700,
        curve: FadeCurve::Log,
    };
    cut.fade_out = Fade {
        frames: 2_500,
        curve: FadeCurve::Exp,
    };
    p.set_pad(5, Some(Pad::new("cut", Layer::new(cut))), None)
        .unwrap();
    p
}

/// Each pad's top speed: its own pitch (the file at the engine's rate).
const TOPS: [f64; 6] = [1.0, 1.0, 1.0, 1.0, 2.0, 1.0];

/// An engine playing `p` from memory, or with every pad's layer from the
/// stick (source `source(0)`).
fn engine(p: &Project, streamed: bool) -> Engine {
    let mut view = EngineView::build(p, RATE);
    if streamed {
        for (pad, top) in TOPS.iter().enumerate() {
            let s = StreamLayer {
                source: source(0),
                top: *top,
            };
            assert!(view.set_stream(pad, 0, Some(s)), "pad {pad} streams");
        }
    }
    let mut e = Engine::new(RATE, 8);
    e.set_view(view);
    if streamed {
        e.enable_streams();
    }
    e
}

/// A rig with the sound held in memory on the player (no stick to wait
/// for), as source `source(0)`.
fn memory_rig(data: &[f32]) -> Rig {
    let mut rig = Rig::new(Config::default(), Plan::default());
    rig.c.new_project();
    let d: Arc<[f32]> = data.into();
    rig.c.open_memory(source(0), 2, d).expect("opens");
    // The player hears of it.
    for _ in 0..4 {
        rig.p.begin();
        rig.p.end(BLOCK as u32);
        rig.c.step();
    }
    rig
}

/// The performance: each pad hit in turn, the gate and loop let go later.
fn events(block: usize) -> Vec<(u32, Event)> {
    let on = |pad| Event::NoteOn { pad, velocity: 110 };
    match block {
        0 => vec![(0, on(0))],
        4 => vec![(17, on(1))],
        9 => vec![(64, on(2))],
        14 => vec![(5, on(3))],
        20 => vec![(99, on(4))],
        25 => vec![(41, on(5))],
        60 => vec![(30, Event::NoteOff { pad: 3 })],
        90 => vec![(1, Event::NoteOff { pad: 2 })],
        _ => Vec::new(),
    }
}

/// Every pad's pair of every block, played from memory or, with a rig,
/// from the stick (the player's period round each block).
fn perform(e: &mut Engine, rig: Option<&mut Rig>, blocks: usize) -> Vec<Vec<f32>> {
    perform_with(e, rig, blocks, events)
}

/// [`perform`] with the events `events` gives each block.
fn perform_with(
    e: &mut Engine,
    mut rig: Option<&mut Rig>,
    blocks: usize,
    events: impl Fn(usize) -> Vec<(u32, Event)>,
) -> Vec<Vec<f32>> {
    let mut pads = vec![Vec::new(); PAIRS];
    let mut ch = Channels::new();
    let far = || Instant::now() + Duration::from_secs(5);
    for b in 0..blocks {
        for (o, ev) in events(b) {
            assert!(e.schedule(o, ev));
        }
        ch.clear();
        match rig.as_deref_mut() {
            Some(r) => {
                r.p.begin();
                e.render_routed_with(BLOCK, &mut ch, far(), &mut r.p);
                r.p.end(BLOCK as u32);
                r.c.step();
            }
            None => e.render_routed_until(BLOCK, &mut ch, far()),
        }
        for (p, out) in pads.iter_mut().enumerate() {
            out.extend(ch.pad(p));
        }
    }
    pads
}

fn worst(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_pad_from_the_stick_plays_what_it_plays_from_memory() {
    let data = sound(40_000, 3);
    let p = kit(&data);
    let mut rig = memory_rig(&data);
    let mem = perform(&mut engine(&p, false), None, 200);
    let mut e = engine(&p, true);
    let stick = perform(&mut e, Some(&mut rig), 200);
    for pad in 0..6 {
        assert!(
            mem[pad].iter().any(|x| x.abs() > 0.05),
            "pad {pad} plays from memory"
        );
    }
    // At its own pitch the frames themselves, through the same gains,
    // envelope and loop: bit for bit.
    assert!(
        mem[0] == stick[0],
        "one-shot: {}",
        worst(&mem[0], &stick[0])
    );
    assert!(mem[2] == stick[2], "loop: {}", worst(&mem[2], &stick[2]));
    assert!(mem[3] == stick[3], "gate: {}", worst(&mem[3], &stick[3]));
    // Part of the sound, through its fades and to its end: bit for bit.
    assert!(mem[5] == stick[5], "cut: {}", worst(&mem[5], &stick[5]));
    // Tuned down, the pads' own 8-point read, the same weights: the same
    // but within its first few frames, where memory holds the region's
    // first frame and the stick's read finds silence before the file.
    let skip = 9 * BLOCK * 2;
    assert!(
        worst(&mem[1][skip..], &stick[1][skip..]) == 0.0,
        "tuned down: {}",
        worst(&mem[1][skip..], &stick[1][skip..])
    );
    // An octave up, both band-limited, by tables made apart: the same
    // within rounding, but within the read's reach of the sound's ends
    // (memory holds its edge frames there, the stick's read finds
    // silence). The voice starts at frame 20 * 128 + 99 and passes the
    // sound's 40,000 frames twice as fast.
    let start = 20 * BLOCK + 99;
    let (a, b) = ((start + 32) * 2, (start + 20_000 - 32) * 2);
    assert!(
        worst(&mem[4][a..b], &stick[4][a..b]) < 1e-6,
        "an octave up: {}",
        worst(&mem[4][a..b], &stick[4][a..b])
    );
    let st = e.stats();
    assert_eq!(st.stream_missed, 0, "held in memory, never late");
    assert_eq!(rig.p.stats().missed, 0);
}

#[test]
fn a_slice_and_a_keygroup_from_the_stick_play_what_they_play_from_memory() {
    let data = sound(40_000, 5);
    let s = Source::new("long", RATE, 2, data.clone()).unwrap();
    let mut p = Project::new();
    p.add_source(s.clone());
    // Pad 0: the fourth of eight slices of the sound, played forward.
    let chop = ChopSet::grid("long", &s, 8).unwrap();
    let mut sliced = Pad::new("sliced", Layer::new(chop.sliced(&s).unwrap()));
    sliced.slice = 3;
    p.set_pad(0, Some(sliced), None).unwrap();
    // Pad 1: a keygroup rooted at its top key, so no note reads faster
    // than the sound's own speed.
    let mut keys = Pad::new("keys", Layer::new(Region::whole(&s)));
    keys.keys = Some(Keys {
        lo: 48,
        hi: 60,
        root: 60,
    });
    p.set_pad(1, Some(keys), None).unwrap();
    p.set_keys_play(Some(KeysPlay::Both));
    let make = |streamed: bool| {
        let mut view = EngineView::build(&p, RATE);
        if streamed {
            for pad in 0..2 {
                let l = StreamLayer {
                    source: source(0),
                    top: 1.0,
                };
                assert!(view.set_stream(pad, 0, Some(l)), "pad {pad} streams");
            }
        }
        let mut e = Engine::new(RATE, 8);
        e.set_view(view);
        if streamed {
            e.enable_streams();
        }
        e
    };
    let key = |note| Event::Key {
        note,
        velocity: 100,
    };
    let events = |b: usize| match b {
        0 => vec![(
            7,
            Event::NoteOn {
                pad: 0,
                velocity: 100,
            },
        )],
        2 => vec![(50, key(60))],
        40 => vec![(90, key(55))],
        _ => Vec::new(),
    };
    let mut rig = memory_rig(&data);
    let mem = perform_with(&mut make(false), None, 120, events);
    let mut e = make(true);
    let stick = perform_with(&mut e, Some(&mut rig), 120, events);
    assert!(mem[0].iter().any(|x| x.abs() > 0.05), "the slice plays");
    assert!(mem[1].iter().any(|x| x.abs() > 0.05), "the keys play");
    // Both pads really play from the stick: 12 blocks in, the slice and
    // the root key are streamed voices.
    let mut early = make(true);
    let mut rig2 = memory_rig(&data);
    perform_with(&mut early, Some(&mut rig2), 12, events);
    assert_eq!(early.streamed_voices(), 2, "the slice and the key stream");
    // The slice, at its own pitch: bit for bit.
    assert!(mem[0] == stick[0], "slice: {}", worst(&mem[0], &stick[0]));
    // The root key, at its own pitch, bit for bit until the second note.
    let second = 40 * BLOCK * 2;
    assert!(
        mem[1][..second] == stick[1][..second],
        "root key: {}",
        worst(&mem[1][..second], &stick[1][..second])
    );
    // Five keys down, the pads' 8-point read: the same, but within its
    // first frames, where memory holds the sound's first frame and the
    // stick's read finds silence before the file.
    let settled = second + 2 * BLOCK * 2;
    assert!(
        worst(&mem[1][settled..], &stick[1][settled..]) == 0.0,
        "five keys down: {}",
        worst(&mem[1][settled..], &stick[1][settled..])
    );
    assert_eq!(e.stats().stream_missed, 0, "held in memory, never late");
}

/// The largest step between neighbouring frames of one channel of `x`
/// (interleaved stereo).
fn largest_step(x: &[f32]) -> f32 {
    x.chunks_exact(2)
        .zip(x.chunks_exact(2).skip(1))
        .map(|(a, b)| (b[0] - a[0]).abs().max((b[1] - a[1]).abs()))
        .fold(0.0, f32::max)
}

#[test]
fn a_pitch_that_moves_changes_read_as_from_memory_and_fades_between() {
    // A vibrato three semitones either way: the voice starts on the
    // frames themselves, moves onto the 8-point read, and past two
    // semitones up onto the band-limited one for good, fading each time.
    let data = sound(60_000, 7);
    let s = Source::new("long", RATE, 2, data.clone()).unwrap();
    let mut p = Project::new();
    p.add_source(s.clone());
    let mut pad = Pad::new("vibrato", Layer::new(Region::whole(&s)));
    pad.lfo = PadLfo {
        shape: LfoShape::Sine,
        rate_hz: 3.0,
        target: LfoTarget::Pitch,
        depth: 0.25,
        ..PadLfo::default()
    };
    p.set_pad(0, Some(pad), None).unwrap();
    let make = |streamed: bool| {
        let mut view = EngineView::build(&p, RATE);
        if streamed {
            let l = StreamLayer {
                source: source(0),
                top: (3.0f64 / 12.0).exp2() * 1.01,
            };
            assert!(view.set_stream(0, 0, Some(l)));
        }
        let mut e = Engine::new(RATE, 8);
        e.set_view(view);
        if streamed {
            e.enable_streams();
        }
        e
    };
    let events = |b: usize| match b {
        1 => vec![(
            20,
            Event::NoteOn {
                pad: 0,
                velocity: 100,
            },
        )],
        _ => Vec::new(),
    };
    let mut rig = memory_rig(&data);
    let mem = perform_with(&mut make(false), None, 300, events);
    let stick = perform_with(&mut make(true), Some(&mut rig), 300, events);
    assert!(mem[0].iter().any(|x| x.abs() > 0.05), "it plays");
    // On the 8-point read a little past its sound's speed, the stick's
    // read widens its cut with the speed and memory's doesn't: the same
    // within 1e-3. On the band-limited read, for good from about 2,000
    // frames in, the same within rounding.
    let all = worst(&mem[0], &stick[0]);
    assert!(all < 1e-3, "as from memory: {all}");
    let late = 4_096 * 2;
    let band = worst(&mem[0][late..], &stick[0][late..]);
    assert!(band < 1e-6, "on the band-limited read: {band}");
    // Each change of read fades in, as from memory: no step between
    // neighbouring frames bigger than memory's.
    let (a, b) = (largest_step(&mem[0]), largest_step(&stick[0]));
    assert!(
        b <= a * 1.01,
        "no step bigger than memory's: {b} against {a}"
    );
}

#[test]
fn the_stick_late_plays_silence_counted_never_wrong_sound() {
    let data = sound(120_000, 5);
    let path = folder("sampler-streamed").join("late.wav");
    float_wav(&path, RATE, 2, &data);
    let p = kit(&data);
    // A cold stick: nothing of the sound is in the cache when the pad is
    // hit (no start held, as 22c will hold), so its start is late.
    let mut rig = Rig::new(Config::default(), Plan::default());
    rig.c.new_project();
    rig.c.open(source(0), &path).expect("opens");
    let mem = perform(&mut engine(&p, false), None, 300);
    let mut e = engine(&p, true);
    let stick = perform(&mut e, Some(&mut rig), 300);
    // The one-shot at its own pitch: each frame what memory plays, or
    // silent, or faded towards a gap (both sides by the same gain).
    let (mut silent, mut faded) = (0, 0);
    for (j, (m, s)) in mem[0]
        .chunks_exact(2)
        .zip(stick[0].chunks_exact(2))
        .enumerate()
    {
        if m == s {
            continue;
        }
        if s == [0.0, 0.0] {
            silent += 1;
            continue;
        }
        let g = s[0] / m[0];
        assert!(
            g > 0.0 && g < 1.0 && (s[1] - m[1] * g).abs() < 1e-5,
            "frame {j}: {s:?}, memory {m:?}"
        );
        faded += 1;
    }
    let st = e.stats();
    assert!(silent > 0 && faded > 0, "{silent} silent, {faded} faded");
    assert!(st.stream_missed > 0, "{st:?}");
    // The engine's count goes to the player's, which every engine shares.
    assert_eq!(rig.p.stats().missed, st.stream_missed);
    // The stick catches up: the pad plays its sound once it's there.
    let tail = &stick[0][200 * BLOCK * 2..];
    assert!(
        tail == &mem[0][200 * BLOCK * 2..],
        "plays on once it caught up"
    );
}

#[test]
fn voices_on_the_lane_read_what_the_sound_thread_gathered() {
    let data = sound(40_000, 7);
    let p = kit(&data);
    let mut one_rig = memory_rig(&data);
    let one = perform(&mut engine(&p, true), Some(&mut one_rig), 200);
    for threaded in [false, true] {
        let mut rig = memory_rig(&data);
        let mut e = engine(&p, true);
        e.split(LaneConfig {
            name: "streamed-lane".into(),
            threaded,
            ..LaneConfig::default()
        })
        .unwrap();
        let split = perform(&mut e, Some(&mut rig), 200);
        for pad in 0..5 {
            assert!(
                worst(&one[pad], &split[pad]) < 1e-5,
                "pad {pad}, threaded {threaded}: {}",
                worst(&one[pad], &split[pad])
            );
        }
        let st = e.stats();
        assert!(st.lane_parts > 0, "the lane played its share: {st:?}");
        assert_eq!(st.stream_missed, 0);
    }
}

#[test]
fn the_streamed_voice_limit_takes_the_oldest_streamed_voice() {
    let data = sound(200_000, 9);
    let p = kit(&data);
    let mut rig = memory_rig(&data);
    let mut e = engine(&p, true);
    e.set_stream_limit(2);
    let mut ch = Channels::new();
    let far = Instant::now() + Duration::from_secs(5);
    let mut block = |e: &mut Engine, rig: &mut Rig| {
        ch.clear();
        rig.p.begin();
        e.render_routed_with(BLOCK, &mut ch, far, &mut rig.p);
        rig.p.end(BLOCK as u32);
        rig.c.step();
    };
    for pad in [0u8, 1, 4] {
        e.schedule(0, Event::NoteOn { pad, velocity: 100 });
        block(&mut e, &mut rig);
    }
    assert_eq!(e.streamed_voices(), 2);
    let st = e.stats();
    assert_eq!(st.stream_steals, 1, "{st:?}");
    // The first hit's voice went (pad 0), the later two play.
    let mut playing: Vec<u8> = e.playheads().map(|(pad, _, _)| pad).collect();
    playing.sort_unstable();
    assert_eq!(playing, vec![1, 4]);
}

#[test]
fn a_streamed_voice_faster_than_its_promise_plays_at_its_own_speed() {
    let data = sound(200_000, 11);
    let p = kit(&data);
    let mut rig = memory_rig(&data);
    // Pad 4 is an octave up (twice as fast); promised at most 1.5. Each
    // part of a block gathers for the faster of the two, so it plays at
    // its pitch (the stick may be late for it, counted).
    let mut view = EngineView::build(&p, RATE);
    let s = StreamLayer {
        source: source(0),
        top: 1.5,
    };
    assert!(view.set_stream(4, 0, Some(s)));
    let mut e = Engine::new(RATE, 8);
    e.set_view(view);
    e.enable_streams();
    e.schedule(
        0,
        Event::NoteOn {
            pad: 4,
            velocity: 100,
        },
    );
    let mut ch = Channels::new();
    let far = Instant::now() + Duration::from_secs(5);
    for _ in 0..10 {
        ch.clear();
        rig.p.begin();
        e.render_routed_with(BLOCK, &mut ch, far, &mut rig.p);
        rig.p.end(BLOCK as u32);
        rig.c.step();
    }
    let (_, _, at) = e.playheads().next().expect("it plays");
    assert_eq!(at, (10.0 * BLOCK as f64 * 2.0) as u64);
    assert_eq!(e.stats().stream_missed, 0, "held in memory, never late");
    assert_eq!(e.stats().past_promise, 1, "said once");
}

#[test]
fn a_voice_tuned_live_past_its_promise_plays_at_its_pitch() {
    let data = sound(60_000, 17);
    let p = kit(&data);
    // Pad 0 promised its own pitch, then tuned up a fifth live: as from
    // memory, both band-limited past two semitones up.
    let events = |b: usize| match b {
        0 => vec![(
            0,
            Event::PadLive {
                pad: 0,
                field: PadField::Tune,
                value: 700.0,
            },
        )],
        1 => vec![(
            3,
            Event::NoteOn {
                pad: 0,
                velocity: 100,
            },
        )],
        _ => Vec::new(),
    };
    let mem = perform_with(&mut engine(&p, false), None, 120, events);
    let mut rig = memory_rig(&data);
    let mut e = engine(&p, true);
    let stick = perform_with(&mut e, Some(&mut rig), 120, events);
    assert!(mem[0].iter().any(|x| x.abs() > 0.05), "it plays");
    // The same within rounding, but within the read's reach of the
    // sound's start (memory holds its first frame, the stick's read finds
    // silence before the file).
    let a = (BLOCK + 3 + 32) * 2;
    assert!(
        worst(&mem[0][a..], &stick[0][a..]) < 1e-6,
        "a fifth up live: {}",
        worst(&mem[0][a..], &stick[0][a..])
    );
    assert_eq!(e.stats().stream_missed, 0);
    assert_eq!(e.stats().past_promise, 1);
}

#[test]
fn a_sound_left_on_the_stick_plays_from_there_as_it_does_loaded() {
    let data = sound(40_000, 19);
    let id = Source::new("long", RATE, 2, data.clone()).unwrap().id();
    let loaded = kit_with(&data, false);
    let left = kit_with(&data, true);
    let make = |p: &Project| {
        let mut view = EngineView::build(p, RATE);
        // Every pad's layer can play from the stick, at the sound's
        // fastest: pad 4's octave up.
        // Hits start at the sound's start, pad 5's at frame 1,000, and
        // pad 2 loops back to frame 3,000.
        let plans = view.stream_plans();
        assert_eq!(plans.len(), 1);
        assert_eq!((plans[0].source, plans[0].top), (id, 2.0));
        assert_eq!(plans[0].starts, vec![0, 1_000, 3_000]);
        let n = view.set_streams(|s| (s == id).then_some(source(0)));
        assert_eq!(n, 6);
        assert!(view.needs_loading().is_empty());
        for pad in 0..6 {
            let l = view.layer(pad, 0).expect("a layer");
            assert_eq!(
                l.stream().map(|s| (s.source, s.top)),
                Some((source(0), 2.0))
            );
            assert_eq!(l.in_memory(), p.sources()[0].loaded());
        }
        let mut e = Engine::new(RATE, 8);
        e.set_view(view);
        e.enable_streams();
        e
    };
    let mut rig = memory_rig(&data);
    let from_loaded = perform(&mut make(&loaded), Some(&mut rig), 200);
    let mut rig = memory_rig(&data);
    let mut e = make(&left);
    let from_left = perform(&mut e, Some(&mut rig), 200);
    for pad in 0..6 {
        assert!(
            from_left[pad].iter().any(|x| x.abs() > 0.05),
            "pad {pad} plays"
        );
        assert!(from_left[pad] == from_loaded[pad], "pad {pad}");
    }
    assert_eq!(e.stats().not_loaded_hits, 0);
    assert_eq!(e.stats().stream_missed, 0);
    assert_eq!(
        e.stats().past_promise,
        0,
        "the sound's top covers every pad"
    );
}

#[test]
fn a_sound_left_on_the_stick_plays_nothing_any_other_way_counted() {
    let data = sound(20_000, 23);
    let p = kit_with(&data, true);
    let id = p.sources()[0].id();
    // No source on the stream layer for it: nothing to play, and named.
    let mut view = EngineView::build(&p, RATE);
    assert_eq!(view.set_streams(|_| None), 0);
    assert_eq!(view.needs_loading(), vec![id]);
    let mut e = Engine::new(RATE, 8);
    e.set_view(view.clone());
    e.enable_streams();
    let out = perform(&mut e, None, 40);
    assert!(out.iter().all(|pad| pad.iter().all(|&x| x == 0.0)));
    assert_eq!(e.stats().not_loaded_hits, 6, "each hit counted");
    // Set to the stick, but with streams off: the same.
    let n = view.set_streams(|_| Some(source(0)));
    assert_eq!(n, 6);
    let mut e = Engine::new(RATE, 8);
    e.set_view(view);
    let out = perform(&mut e, None, 40);
    assert!(out.iter().all(|pad| pad.iter().all(|&x| x == 0.0)));
    assert_eq!(e.stats().not_loaded_hits, 6);
    // Read a way the stick can't (backwards): named for loading whatever
    // the stream layer has.
    let mut p = p;
    let s = Source::new("long", RATE, 2, data.clone()).unwrap();
    let mut rev = Region::whole(&s);
    rev.reverse = true;
    p.set_pad(6, Some(Pad::new("rev", Layer::new(rev))), None)
        .unwrap();
    let mut view = EngineView::build(&p, RATE);
    assert_eq!(view.set_streams(|_| Some(source(0))), 6);
    assert_eq!(view.needs_loading(), vec![id]);
    assert_eq!(view.layer(6, 0).and_then(|l| l.stream()), None);
}

#[test]
fn a_sound_left_on_the_stick_loads_whole_in_its_place() {
    let data = sound(20_000, 29);
    let whole = Source::new("long", RATE, 2, data.clone()).unwrap();
    let mut p = kit_with(&data, true);
    p.set_memory(whole.id(), MemoryRule::Stream).unwrap();
    let rev = p.revision();
    // Not a sound in memory: nothing changes.
    let off = Source::not_loaded("x", whole.id(), RATE, 2, whole.frames()).unwrap();
    assert!(!p.load_whole(off));
    assert!(p.load_whole(whole.clone()));
    assert!(p.revision() > rev, "a new view plays it");
    let s = p.source(whole.id()).unwrap();
    assert!(s.loaded() && s.same_sound(&whole));
    assert_eq!((s.name.as_str(), s.memory), ("long", MemoryRule::Stream));
    // Loaded already: nothing to do.
    assert!(!p.load_whole(whole.clone()));
    // No undo step: undo takes back the rule, and the sound stays loaded.
    assert!(p.undo());
    let s = p.source(whole.id()).unwrap();
    assert!(s.loaded());
    assert_eq!(s.memory, MemoryRule::Automatic);
    let view = EngineView::build(&p, RATE);
    assert!(view.needs_loading().is_empty());
    let mut a = Engine::new(RATE, 8);
    a.set_view(view);
    let mut b = Engine::new(RATE, 8);
    b.set_view(EngineView::build(&kit(&data), RATE));
    assert!(perform(&mut a, None, 120) == perform(&mut b, None, 120));
}

#[test]
fn a_sound_left_on_the_stick_is_never_written_over() {
    let data = sound(2_000, 31);
    let s = Source::new("long", RATE, 2, data).unwrap();
    let off = Source::not_loaded("long", s.id(), RATE, 2, s.frames()).unwrap();
    let mut out = Vec::new();
    assert!(mpfree_sampler::wav::write(&off, &mut out).is_err());
    assert!(out.is_empty(), "nothing written");
    assert!(Source::not_loaded("x", s.id(), 1_000, 2, 10).is_err());
    assert!(Source::not_loaded("x", s.id(), RATE, 3, 10).is_err());
    assert!(Source::not_loaded("x", s.id(), RATE, 2, 0).is_err());
}

#[test]
fn a_layers_top_takes_in_everything_that_raises_its_pitch() {
    let data = sound(20_000, 37);
    let s = Source::new("long", RATE, 2, data).unwrap();
    let mut p = Project::new();
    p.add_source(s.clone());
    // A keygroup a fifth above its root at most, with an LFO on pitch a
    // quarter deep (three semitones either way).
    let mut keys = Pad::new("keys", Layer::new(Region::whole(&s)));
    keys.keys = Some(Keys {
        lo: 48,
        hi: 67,
        root: 60,
    });
    keys.lfo.target = LfoTarget::Pitch;
    keys.lfo.depth = -0.25;
    p.set_pad(0, Some(keys), None).unwrap();
    let plans = EngineView::build(&p, RATE).stream_plans();
    assert_eq!(plans.len(), 1);
    let want = (10.0f64 / 12.0).exp2();
    assert!(
        (plans[0].top - want).abs() < 1e-9,
        "{} against {want}",
        plans[0].top
    );
    // One that can reach past twice its sound's speed (an octave and a
    // fifth up, here) stays in memory: there memory reads an octave copy,
    // and the stick's band-limited read stops widening.
    let mut far = p.pad(0).unwrap().clone();
    far.keys = Some(Keys {
        lo: 48,
        hi: 79,
        root: 60,
    });
    p.set_pad(0, Some(far), None).unwrap();
    let mut view = EngineView::build(&p, RATE);
    assert!(view.stream_plans().is_empty());
    assert_eq!(view.set_streams(|_| Some(source(0))), 0);
    // So do a sliced layer and a pad whose velocity moves its start: a
    // hit could start anywhere its start isn't held.
    let mut p = Project::new();
    p.add_source(s.clone());
    let chop = ChopSet::grid("long", &s, 4).unwrap();
    let sliced = Pad::new("sliced", Layer::new(chop.sliced(&s).unwrap()));
    p.set_pad(0, Some(sliced), None).unwrap();
    let mut moved = Pad::new("moved", Layer::new(Region::whole(&s)));
    moved.vel_to_start = 0.5;
    p.set_pad(1, Some(moved), None).unwrap();
    let mut view = EngineView::build(&p, RATE);
    assert!(view.stream_plans().is_empty());
    assert_eq!(view.set_streams(|_| Some(source(0))), 0);
    assert!(view.needs_loading().is_empty(), "in memory");
}

#[test]
fn a_layer_read_any_other_way_stays_in_memory() {
    let data = sound(20_000, 13);
    let s = Source::new("long", RATE, 2, data).unwrap();
    let mut p = Project::new();
    p.add_source(s.clone());
    let mut rev = Region::whole(&s);
    rev.reverse = true;
    let mut pong = Region::whole(&s);
    pong.mode = PlayMode::Loop;
    pong.sustain_loop = Some(Loop {
        start: 100,
        end: 900,
        crossfade: 0,
        mode: LoopMode::PingPong,
    });
    let mut faded = pong.clone();
    if let Some(lp) = faded.sustain_loop.as_mut() {
        lp.mode = LoopMode::Forward;
        lp.crossfade = 50;
    }
    let mut grains = Region::whole(&s);
    grains.mode = PlayMode::Granular;
    for (pad, r) in [rev, pong, faded, grains].into_iter().enumerate() {
        p.set_pad(pad, Some(Pad::new("x", Layer::new(r))), None)
            .unwrap();
    }
    let mut view = EngineView::build(&p, RATE);
    let st = StreamLayer {
        source: source(0),
        top: 1.0,
    };
    for pad in 0..4 {
        assert!(!view.set_stream(pad, 0, Some(st)), "pad {pad} stays");
        assert_eq!(view.layer(pad, 0).and_then(|l| l.stream()), None);
    }
}
