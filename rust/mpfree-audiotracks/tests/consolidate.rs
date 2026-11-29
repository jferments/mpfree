//! Consolidate (the audio tracks rethink, phase 6.1.3): a run of regions
//! played into one recording, on the worker, and committed as one undo
//! step. A run of a song lane plays sample for sample what it played,
//! away from the two edges where it meets the rest (and there within a
//! rounding: its fades are worked out in another order); UNDO brings its
//! regions back; a run following the tempo fits a region made at another
//! tempo to its own; a take clip of 16 regions comes back as one that
//! plays what it played; a run whose track changes under it commits
//! nothing; a run that can't be one is refused in words.

use std::time::{Duration, Instant};

use mpfree_audiotracks::clips::{ClipPlay, ClipRegion};
use mpfree_audiotracks::host::{AudioHost, RenderOutcome, RunRefused};
use mpfree_audiotracks::render::{Dep, Range, Source};
use mpfree_audiotracks::save::{TakeFile, TrackFile};
use mpfree_audiotracks::{
    Answer, Change, Command as A, FollowTempo, Input, Monitor, Plays, RecordingId, Region, FADE,
    READ_VERSION,
};
use mpfree_stretch::sched::{Config, Sched};
use mpfree_transport::time::PPQ;
use mpfree_transport::{Block, Command as T, Transport};

const RATE: u32 = 22_050;
const P: usize = 256;
const BEAT: i64 = PPQ as i64;
const BAR: i64 = 4 * BEAT;
/// A bar at 240 BPM, in frames.
const BAR_F: usize = RATE as usize;

fn rec(id: u16) -> RecordingId {
    RecordingId(0x6c13_0000_0000_0000_0000_0000_0000_0000 + u128::from(id))
}

/// A mono take of `frames` of a tone at `hz` and `amp`, made at `bpm`.
fn tone(id: u16, hz: f64, amp: f64, bpm: f64, frames: usize) -> TakeFile {
    TakeFile {
        id,
        rec: rec(id),
        track: 0,
        group: id + 1,
        pass: 0,
        bpm,
        varied: false,
        stretched: None,
        anchor: 0.0,
        frames,
        channels: 1,
        file: String::new(),
        path: None,
        audio: (0..frames)
            .map(|g| (amp * (std::f64::consts::TAU * hz * g as f64 / f64::from(RATE)).sin()) as f32)
            .collect(),
        prov: None,
    }
}

/// A host at 240 BPM with `takes` and track 0 (lasting number 9) playing
/// `regions`, files on in its own work folder, its renders on a scheduler
/// the test steps.
struct Rig {
    t: Transport,
    h: AudioHost,
    s: Sched,
    b: Block,
    frame: u64,
    work: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

impl Rig {
    fn new(name: &str, takes: Vec<TakeFile>, regions: Vec<Region>) -> Rig {
        let work =
            std::env::temp_dir().join(format!("mpfree-consolidate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        let s = Sched::manual(Config::default());
        let mut h = AudioHost::new(RATE, 20);
        h.copies_on(s.clone());
        assert!(h.record_to(work.clone(), Default::default()).is_ok());
        for k in takes {
            assert!(h.tracks.load_take(k).is_ok());
        }
        assert!(h.tracks.load_track(&TrackFile {
            index: 0,
            id: 9,
            input: Input::Left,
            monitor: Monitor::Auto,
            from: String::new(),
            regions,
        }));
        let mut r = Rig {
            t: Transport::new(RATE, 240.0).unwrap(),
            h,
            s,
            b: Block::new(),
            frame: 0,
            work,
        };
        r.h.set_track_id(0, 9);
        r.until(|r| r.h.tracks.loading() == 0);
        r
    }

    fn period_with(&mut self, answers: &[Answer]) -> Vec<f32> {
        let (inp, mut mix) = ([0.0f32; 2 * P], [0.0f32; 2 * P]);
        self.t.process(P as u32, &mut self.b);
        let map = *self.t.tempo_map();
        self.h.period_with(&self.b, &map, &inp, &mut mix, answers);
        self.frame += P as u64;
        mix.to_vec()
    }

    fn period(&mut self) -> Vec<f32> {
        self.period_with(&[])
    }

    #[track_caller]
    fn until(&mut self, mut done: impl FnMut(&mut Rig) -> bool) {
        let t0 = Instant::now();
        while !done(self) {
            assert!(t0.elapsed() < Duration::from_secs(60), "timed out");
            self.period();
            self.s.step();
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// The song from bar 1 for `frames`: the left side.
    fn play(&mut self, frames: usize) -> Vec<f32> {
        self.t.command(self.frame, T::Locate(0));
        self.t.command(self.frame, T::PlayStart);
        let mut out = Vec::new();
        while out.len() < 2 * frames {
            out.extend(self.period());
        }
        self.t.command(self.frame, T::Stop);
        self.period();
        out.iter().step_by(2).copied().take(frames).collect()
    }

    /// Clip `c` launched on track 0 from bar 1, for `frames`: the left side.
    fn play_clip(&mut self, c: ClipPlay<'static>, frames: usize) -> Vec<f32> {
        self.t.command(self.frame, T::Locate(0));
        self.t.command(self.frame, T::PlayStart);
        let mut out = Vec::new();
        let mut first = true;
        while out.len() < 2 * frames {
            let changes = [Change {
                frame: 0,
                tick: 0.0,
                plays: Plays::Clip(c),
                muted: false,
                ring: false,
            }];
            let answer = [Answer {
                start: if first {
                    Plays::Nothing
                } else {
                    Plays::Clip(c)
                },
                muted: false,
                changes: if first { &changes } else { &[] },
                superseded: 0,
            }];
            first = false;
            out.extend(self.period_with(&answer));
        }
        self.t.command(self.frame, T::Stop);
        self.period();
        out.iter().step_by(2).copied().take(frames).collect()
    }

    /// What came of the render, its progress only ever going up to 0.9
    /// until then (its reading, the longest part, the first 0.6).
    fn outcome(&mut self) -> RenderOutcome {
        let (mut got, mut last) = (None, 0.0f32);
        self.until(|r| {
            if let Some(p) = r.h.render_progress() {
                assert!((last..=0.9).contains(&p), "progress {p} after {last}");
                last = p;
            }
            got = r.h.render_outcome();
            got.is_some()
        });
        assert!(last >= 0.5, "its progress got to {last}");
        got.unwrap()
    }
}

/// The largest difference between two runs of samples, and where.
fn worst(a: &[f32], b: &[f32]) -> (f32, usize) {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .enumerate()
        .map(|(i, (x, y))| ((x - y).abs(), i))
        .fold((0.0, 0), |m, d| if d.0 > m.0 { d } else { m })
}

/// Four Off regions at 240 BPM: a comp of two takes over bars 1 to 3
/// (the first faded in and quieter, the second played backwards, the
/// third slipped), then one more in bar 4 that isn't in the run.
fn comp() -> (Vec<TakeFile>, Vec<Region>) {
    let takes = vec![
        tone(0, 441.0, 0.5, 240.0, 4 * BAR_F),
        tone(1, 330.0, 0.4, 240.0, 4 * BAR_F),
    ];
    let map = mpfree_transport::time::TempoMap::constant(240.0).unwrap();
    let mut r0 = Region::of(0, BAR, 0, (0, 0.0), 240.0);
    (r0.gain, r0.fade_in) = (0.8, 300);
    let mut r1 = Region::of(BAR, 2 * BAR, 1, (5_000, 0.0), 240.0);
    r1.reverse_it(&map, RATE);
    let r2 = Region::of(2 * BAR, 3 * BAR, 0, (2 * BAR_F as i64 + 777, 0.0), 240.0);
    let r3 = Region::of(3 * BAR, 4 * BAR, 1, (3 * BAR_F as i64, 0.0), 240.0);
    (takes, vec![r0, r1, r2, r3])
}

#[test]
fn a_consolidated_run_on_the_song_plays_what_it_played_and_one_undo_brings_it_back() {
    let (takes, regions) = comp();
    let mut r = Rig::new("song", takes, regions.clone());
    let span = 4 * BAR_F + 2_000;
    let before = r.play(span);
    let (job, desc) = r.h.consolidate_run(0, 0, 3 * BAR).unwrap();
    assert_eq!(job.regions, regions[..3].to_vec());
    assert_eq!(
        (job.made.follow, job.made.bpm, job.fitted),
        (FollowTempo::Off, 240.0, 0)
    );
    assert_eq!((job.channels, job.frames), (1, 3 * BAR_F + FADE));
    assert_eq!(desc.source, Source::Regions(9));
    assert!(
        matches!(desc.range, Range::Song { from, to, .. } if from == 0.0 && to == (3 * BAR) as f64)
    );
    assert_eq!(desc.check(), Ok(()));
    assert!(r.h.consolidate(job, desc, 1_764_200_000).is_ok());
    assert!(r.h.rendering());
    let got = r.outcome();
    let RenderOutcome::Consolidated { take, rec, song } = got else {
        panic!("not consolidated: {got:?}");
    };
    assert!(song);
    r.period();
    // One region where the run was, from the render's first frame; the
    // one after it as it was.
    let now = r.h.tracks.regions(0).to_vec();
    assert_eq!(now.len(), 2, "{now:?}");
    assert_eq!(
        (now[0].start, now[0].end, now[0].take, now[0].src),
        (0, 3 * BAR, take, 0)
    );
    assert_eq!((now[0].gain, now[0].fade_in, now[0].fade_out), (1.0, 0, 0));
    assert_eq!(now[1], regions[3]);
    let info = r.h.tracks.take(take).unwrap();
    assert_eq!(
        (info.rec, info.channels, info.frames),
        (rec, 1, 3 * BAR_F + FADE)
    );
    assert!(
        info.group > 2,
        "a recording of its own, not one of the comp's takes"
    );
    // It plays what the run played: sample for sample away from where it
    // meets the rest, and there within a rounding.
    let after = r.play(span);
    let (d, at) = worst(&before, &after);
    assert!(d < 1e-6, "{d} at frame {at}");
    let edge = |f: usize| f < FADE || (3 * BAR_F - FADE..3 * BAR_F + FADE).contains(&f);
    for (f, (x, y)) in before.iter().zip(&after).enumerate() {
        assert!(edge(f) || x == y, "frame {f}: {x} and {y}");
    }
    // Where it came from: every recording it read.
    assert!(r.h.save());
    let mut saved = None;
    r.until(|r| {
        saved = r.h.take_saved();
        saved.is_some()
    });
    let saved = saved.unwrap();
    let k = saved.takes.iter().find(|k| k.id == take).unwrap();
    let p = k.prov.as_ref().expect("its provenance");
    let mut from: Vec<RecordingId> = p.sources().map(|s| s.0).collect();
    from.sort();
    assert_eq!(from, vec![rec_of(0), rec_of(1)]);
    // One UNDO brings the run back, and it plays as it did.
    r.h.command(A::Undo);
    r.period();
    assert_eq!(r.h.tracks.regions(0).to_vec(), regions);
    assert_eq!(r.play(span), before);
}

fn rec_of(id: u16) -> RecordingId {
    rec(id)
}

#[test]
fn a_run_following_the_tempo_fits_a_region_made_at_another_tempo_to_its_own() {
    // At 240 BPM: a region made at 240, then one made at 120 on Repitch
    // (played twice as fast), consolidated at the first's tempo.
    let takes = vec![
        tone(0, 441.0, 0.5, 240.0, 2 * BAR_F),
        tone(1, 220.0, 0.4, 120.0, 4 * BAR_F),
    ];
    let mut r0 = Region::of(0, BAR, 0, (0, 0.0), 240.0);
    r0.follow = FollowTempo::Repitch;
    let mut r1 = Region::of(BAR, 2 * BAR, 1, (BAR_F as i64, 0.0), 120.0);
    r1.follow = FollowTempo::Repitch;
    let mut r = Rig::new("fit", takes, vec![r0, r1]);
    let span = 2 * BAR_F + 1_000;
    let before = r.play(span);
    let (job, desc) = r.h.consolidate_run(0, 0, 2 * BAR).unwrap();
    assert_eq!(
        (job.made.follow, job.made.bpm, job.fitted),
        (FollowTempo::Repitch, 240.0, 1)
    );
    assert_eq!(desc.quality.interp, READ_VERSION);
    assert!(r.h.consolidate(job, desc, 0).is_ok());
    assert!(matches!(
        r.outcome(),
        RenderOutcome::Consolidated { song: true, .. }
    ));
    r.period();
    let now = r.h.tracks.regions(0).to_vec();
    assert_eq!(now.len(), 1);
    assert_eq!((now[0].follow, now[0].bpm), (FollowTempo::Repitch, 240.0));
    // At its own tempo it plays its frames: what the two played.
    let after = r.play(span);
    let (d, at) = worst(&before, &after);
    assert!(d < 1e-5, "{d} at frame {at}");
}

#[test]
fn a_take_clip_of_16_regions_comes_back_as_one_that_plays_what_it_played() {
    // Sixteen slices of two takes over a 4-bar clip, each at its own
    // gain, every other one slipped.
    let takes = vec![
        tone(0, 441.0, 0.5, 240.0, 5 * BAR_F),
        tone(1, 330.0, 0.4, 240.0, 5 * BAR_F),
    ];
    let mut r = Rig::new("clip", takes, vec![]);
    let step = BAR / 4;
    let regions: Vec<ClipRegion> = (0..16)
        .map(|i| ClipRegion {
            start: i * step,
            end: (i + 1) * step,
            rec: rec((i % 2) as u16),
            src: i * BAR_F as i64 / 4 + if i % 2 == 1 { 333 } else { 0 },
            phase: 0.0,
            gain: 0.5 + 0.03 * i as f32,
            fade_in: 0,
            fade_out: 0,
            into: 0,
            left: 0,
            follow: FollowTempo::Off,
            keep_pitch: false,
            bpm: 0.0,
            reverse: false,
        })
        .collect();
    let len = 4 * BAR;
    let last = regions[15];
    // A quarter bar is 5,512.5 frames, which the last slice holds as
    // 5,513: it rings on 3,000 frames past them.
    let last_frame = last.src + BAR_F as i64 / 4 + 1 + 3_000;
    let play = |regions: Vec<ClipRegion>, last_frame: i64, stamp: u64| -> ClipPlay<'static> {
        ClipPlay {
            regions: Box::leak(regions.into_boxed_slice()),
            origin: 0.0,
            len,
            last_frame,
            gain: 1.0,
            clip: 7,
            stamp,
        }
    };
    let span = 2 * 4 * BAR_F;
    let before = r.play_clip(play(regions.clone(), last_frame, 1), span);
    let (job, desc) =
        r.h.consolidate_clip(0, &regions, len, 240.0, last_frame, 7, 42)
            .unwrap();
    assert!(!job.song);
    assert_eq!(job.regions.len(), 16);
    assert_eq!(job.frames, 4 * BAR_F + 3_000, "its ring as the clip's");
    assert_eq!(desc.source, Source::Clip(7));
    assert!(desc
        .reads
        .iter()
        .any(|d| d.dep == Dep::Clip(7) && d.rev == 42));
    assert!(r.h.consolidate(job, desc, 0).is_ok());
    let got = r.outcome();
    let RenderOutcome::Consolidated {
        take,
        rec: made,
        song,
    } = got
    else {
        panic!("not consolidated: {got:?}");
    };
    assert!(!song);
    r.period();
    assert!(r.h.tracks.regions(0).is_empty(), "the song isn't touched");
    assert_eq!(
        r.h.tracks.take(take).map(|t| t.frames),
        Some(4 * BAR_F + 3_000)
    );
    // The clip as the app puts it: one region of the render, under
    // MAX_CLIP_REGIONS, ringing on as far.
    let one = vec![ClipRegion {
        start: 0,
        end: len,
        rec: made,
        src: 0,
        gain: 1.0,
        ..regions[0]
    }];
    let after = r.play_clip(play(one, 4 * BAR_F as i64 + 3_000, 2), span);
    let (d, at) = worst(&before, &after);
    assert!(d < 1e-6, "{d} at frame {at}");
}

#[test]
fn a_run_whose_track_changes_under_it_commits_nothing() {
    let (takes, regions) = comp();
    let mut r = Rig::new("changed", takes, regions.clone());
    let (job, desc) = r.h.consolidate_run(0, 0, 3 * BAR).unwrap();
    assert!(r.h.consolidate(job, desc, 0).is_ok());
    r.h.command(A::SetGain {
        track: 0,
        at: 3 * BAR + 10,
        gain: 0.5,
    });
    assert_eq!(r.outcome(), RenderOutcome::Changed(Dep::Track(9)));
    r.period();
    assert_eq!(r.h.tracks.regions(0).len(), 4, "nothing committed");
}

#[test]
fn a_run_that_cant_be_one_is_refused_in_words() {
    let (takes, mut regions) = comp();
    regions[1].follow = FollowTempo::Repitch;
    let r = Rig::new("refused", takes, regions);
    let no = |from, to| r.h.consolidate_run(0, from, to).err();
    assert_eq!(no(BAR / 2, 3 * BAR), Some(RunRefused::Straddles));
    assert_eq!(no(5 * BAR, 6 * BAR), Some(RunRefused::Empty));
    assert_eq!(no(0, 3 * BAR), Some(RunRefused::Mixed));
    assert_eq!(
        no(0, BAR).map(RunRefused::words),
        None,
        "one Off region alone is fine"
    );
    // On Stretch, made at another tempo than the run's.
    let takes = vec![
        tone(0, 441.0, 0.5, 240.0, BAR_F),
        tone(1, 220.0, 0.4, 120.0, BAR_F),
    ];
    let mut a = Region::of(0, BAR / 2, 0, (0, 0.0), 240.0);
    let mut b = Region::of(BAR / 2, BAR, 1, (0, 0.0), 120.0);
    (a.follow, b.follow) = (FollowTempo::Stretch, FollowTempo::Stretch);
    let r = Rig::new("stretch", takes, vec![a, b]);
    let why = r.h.consolidate_run(0, 0, BAR).err();
    assert_eq!(why, Some(RunRefused::StretchFit));
    assert_eq!(
        why.unwrap().words(),
        "a region on Stretch was made at another tempo: commit its stretch first"
    );
}

/// Overdub's pass (audio tracks 6.2): a take clip's steady pass, as the
/// player plays it on every pass after its first, is what
/// `AudioHost::overdub_pass` renders, at the clip's gain: sample for
/// sample (within a rounding) for a clip of 16 slices of two takes
/// (joined to the next pass with a ramp), one region whose recording
/// runs on past the pass (its ring laid onto the next pass's start,
/// ramped), and one whose recording ends right at the pass end (straight
/// on). No recording is made.
#[test]
fn an_overdub_pass_is_what_a_take_clip_plays_on_each_pass_after_its_first() {
    let takes = vec![
        tone(0, 441.0, 0.5, 240.0, 5 * BAR_F),
        tone(1, 330.0, 0.4, 240.0, 5 * BAR_F),
        tone(2, 523.0, 0.6, 240.0, 2 * BAR_F),
    ];
    let mut r = Rig::new("pass", takes, vec![]);
    let step = BAR / 4;
    let slices: Vec<ClipRegion> = (0..16)
        .map(|i| ClipRegion {
            start: i * step,
            end: (i + 1) * step,
            rec: rec((i % 2) as u16),
            src: i * BAR_F as i64 / 4 + if i % 2 == 1 { 333 } else { 0 },
            phase: 0.0,
            gain: 0.5 + 0.03 * i as f32,
            fade_in: 0,
            fade_out: 0,
            into: 0,
            left: 0,
            follow: FollowTempo::Off,
            keep_pitch: false,
            bpm: 0.0,
            reverse: false,
        })
        .collect();
    let one = |take: u16, len: i64, gain: f32, fade_in: u32| ClipRegion {
        start: 0,
        end: len,
        rec: rec(take),
        src: 0,
        gain,
        fade_in,
        ..slices[0]
    };
    let cases = [
        ("16 slices", slices.clone(), 4 * BAR, 0.8f32, 0usize),
        (
            "rings on",
            vec![one(0, 2 * BAR, 0.7, 300)],
            2 * BAR,
            1.0,
            FADE,
        ),
        ("ends there", vec![one(2, 2 * BAR, 1.0, 0)], 2 * BAR, 0.5, 0),
    ];
    for (k, (name, regions, len, gain, ring)) in cases.into_iter().enumerate() {
        let frames = len as usize * BAR_F / BAR as usize;
        let play = ClipPlay {
            regions: Box::leak(regions.clone().into_boxed_slice()),
            origin: 0.0,
            len,
            last_frame: 5 * BAR_F as i64,
            gain,
            clip: 7,
            stamp: k as u64 + 1,
        };
        let heard = r.play_clip(play, 4 * frames);
        let (job, desc) =
            r.h.overdub_pass(0, &regions, len, 240.0, gain, 7, 42)
                .unwrap();
        let ring = if name == "16 slices" { FADE } else { ring };
        assert_eq!(job.frames, frames + ring, "{name}: its pass, then its ring");
        assert!(r.h.consolidate(job, desc, 0).is_ok(), "{name}");
        let (mut got, mut last) = (None, 0.0f32);
        r.until(|r| {
            if let Some(p) = r.h.render_progress() {
                assert!(p >= last, "{name}: progress {p} after {last}");
                last = p;
            }
            got = r.h.render_outcome();
            got.is_some()
        });
        assert_eq!(got, Some(RenderOutcome::Pass { frames }), "{name}");
        let pass = r.h.take_pass().expect("its audio");
        assert_eq!(pass.len(), 2 * frames, "{name}: stereo, one pass");
        assert!(r.h.take_pass().is_none(), "taken once");
        let left: Vec<f32> = pass.iter().step_by(2).copied().collect();
        for p in 1..4 {
            let (d, at) = worst(&heard[p * frames..(p + 1) * frames], &left);
            assert!(d < 1e-5, "{name}, pass {}: {d} at frame {at}", p + 1);
        }
        assert!(left.iter().any(|v| v.abs() > 0.1), "{name}: it sounds");
        r.period();
        assert!(
            r.h.tracks.regions(0).is_empty(),
            "{name}: the song isn't touched"
        );
    }
}
