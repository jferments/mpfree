//! Commit stretch and Stretch from the original (the audio tracks
//! rethink, phase 6.1.4): what a region on Stretch plays at the tempo now
//! (its copy) becomes a recording made at that tempo, on the worker, as
//! one undo step. A committed song region plays what its stretch played
//! sample for sample (within 0.00001), and UNDO brings the stretch back
//! in one press; Stretch from the original goes back to the original
//! recording with the stretch, the region exactly as before the commit,
//! however the tempo has moved since, and UNDO takes that back in one
//! press too; a clip's committed take is its copy sample for sample; the
//! tempo moving while it renders commits nothing; the original stays
//! while the committed take does; a stretch that can't be committed is
//! refused in words.

use std::time::{Duration, Instant};

use mpfree_audiotracks::clips::ClipRegion;
use mpfree_audiotracks::copies::{make, CopySpec};
use mpfree_audiotracks::host::{AudioHost, RenderFailure, RenderOutcome, StretchRefused};
use mpfree_audiotracks::render::{Dep, Range, Source};
use mpfree_audiotracks::save::{TakeFile, TrackFile};
use mpfree_audiotracks::{
    Command as A, FollowTempo, Input, Monitor, RecordingId, Region, Stretched,
};
use mpfree_stretch::sched::{Config, Sched};
use mpfree_transport::time::{Segment, TempoMap, PPQ};
use mpfree_transport::{Block, Command as T, Transport};

const RATE: u32 = 22_050;
const P: usize = 256;
const BAR: i64 = 4 * PPQ as i64;
/// A bar at 120 BPM, in frames.
const BAR_120: usize = RATE as usize * 2;
const REC: RecordingId = RecordingId(0x6c14_0000_0000_0000_0000_0000_0000_0001);

/// Four bars at 120 of a 441 Hz tone rising and falling three times a
/// second, as take 0: a frame out of place shows.
fn take() -> TakeFile {
    let frames = 4 * BAR_120;
    TakeFile {
        id: 0,
        rec: REC,
        track: 0,
        group: 1,
        pass: 0,
        bpm: 120.0,
        varied: false,
        stretched: None,
        anchor: 0.0,
        frames,
        channels: 1,
        file: String::new(),
        path: None,
        audio: (0..frames)
            .map(|g| {
                let t = g as f64 / f64::from(RATE);
                let amp = 0.6 + 0.4 * (std::f64::consts::TAU * 3.0 * t).sin();
                (0.4 * amp * (std::f64::consts::TAU * 441.0 * t).sin()) as f32
            })
            .collect(),
        prov: None,
    }
}

/// A region on Stretch over bars 2 and 3, made at 120, from a bar and a
/// bit into the take and a quarter of a frame on, quieter, faded in and
/// out.
fn stretch_region() -> Region {
    let mut r = Region::of(BAR, 3 * BAR, 0, (BAR_120 as i64 + 123, 0.25), 120.0);
    r.follow = FollowTempo::Stretch;
    (r.gain, r.fade_in, r.fade_out) = (0.9, 200, 300);
    r
}

/// A host at `bpm` with the take and track 0 (lasting number 9) playing
/// `regions`, files on in its own work folder, its copies and renders on
/// a scheduler the test steps.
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
    fn new(name: &str, bpm: f64, regions: Vec<Region>) -> Rig {
        let work = std::env::temp_dir().join(format!(
            "mpfree-commit-stretch-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        let s = Sched::manual(Config::default());
        let mut h = AudioHost::new(RATE, 30);
        h.copies_on(s.clone());
        assert!(h.record_to(work.clone(), Default::default()).is_ok());
        assert!(h.tracks.load_take(take()).is_ok());
        assert!(h.tracks.load_track(&TrackFile {
            index: 0,
            id: 9,
            input: Input::Left,
            monitor: Monitor::Auto,
            from: String::new(),
            regions,
        }));
        let mut r = Rig {
            t: Transport::new(RATE, bpm).unwrap(),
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

    fn period(&mut self) -> Vec<f32> {
        let (inp, mut mix) = ([0.0f32; 2 * P], [0.0f32; 2 * P]);
        self.t.process(P as u32, &mut self.b);
        let map = *self.t.tempo_map();
        self.h.period(&self.b, &map, &inp, &mut mix);
        self.frame += P as u64;
        mix.to_vec()
    }

    #[track_caller]
    fn until(&mut self, mut done: impl FnMut(&mut Rig) -> bool) {
        let t0 = Instant::now();
        while !done(self) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out");
            self.period();
            self.s.step();
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// The copies held, once the host has made what is wanted.
    fn copies(&self) -> usize {
        self.h.copy_memory().1
    }

    /// The song from its start for `frames`: the left side.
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

    /// What came of the render, its progress only ever going up to 0.9
    /// until then.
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
        // Its commands run with the next period.
        self.period();
        got.unwrap()
    }

    /// Commit the stretch of the song region at `at`, and what came of it.
    fn commit(&mut self, at: i64) -> RenderOutcome {
        let (job, desc) = self.h.stretch_job(0, at).unwrap();
        assert!(self.h.commit_stretch(job, desc, 1_764_200_000).is_ok());
        self.outcome()
    }

    fn command(&mut self, c: A) {
        assert!(self.h.command(c));
        self.period();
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

/// The proof: a song region on Stretch at 100 BPM (made at 120) plays its
/// copy; committed, it plays a new recording made at 100, from the copy's
/// frame where it starts, and sounds the same to 0.00001 over its whole
/// length, fades and all. The new take says where it came from. One UNDO
/// brings the stretch back, sounding as before.
#[test]
fn a_committed_stretch_plays_what_the_stretch_played_and_one_undo_brings_it_back() {
    let mut r = Rig::new("plays", 100.0, vec![stretch_region()]);
    r.until(|r| r.copies() == 1);
    // Bars at 100 are 2.4 s: the region and a little after it.
    let frames = (3.2 * 2.4 * f64::from(RATE)) as usize;
    let before = r.play(frames);
    assert!(before.iter().any(|v| v.abs() > 0.2), "it sounds");
    let st = r.h.tracks.stats();
    assert!(
        st.copied > 0 && st.for_now == 0,
        "it played its copy: {st:?}"
    );

    let (job, desc) = r.h.stretch_job(0, BAR + 10).unwrap();
    assert_eq!(desc.source, Source::Regions(9));
    assert!(matches!(desc.range, Range::Song { tempo, shape: 0, .. } if tempo == 100.0));
    assert!(desc.reads.iter().any(|d| d.dep == Dep::Recording(REC)));
    assert_eq!(job.made.src, CopySpec::lead(&job.key));
    assert_eq!((job.made.bpm, job.made.phase), (100.0, 0.25));
    assert!(r.h.commit_stretch(job, desc, 1_764_200_000).is_ok());
    let RenderOutcome::Stretched { take, rec, song } = r.outcome() else {
        panic!("not committed");
    };
    assert!(song);
    let now = r.h.tracks.regions(0)[0];
    assert_eq!(
        (now.take, now.bpm, now.follow),
        (take, 100.0, FollowTempo::Stretch)
    );
    assert_eq!(
        (now.start, now.end, now.gain, now.fade_in, now.fade_out),
        (BAR, 3 * BAR, 0.9, 200, 300)
    );
    let info = r.h.tracks.take(take).unwrap();
    assert_eq!((info.rec, info.bpm), (rec, 100.0));
    let s = info.stretched.expect("where it came from");
    assert_eq!((s.from, s.bpm, s.reverse), (REC, 120.0, false));
    assert!((s.speed - 100.0 / 120.0).abs() < 1e-12);

    let after = r.play(frames);
    let (d, at) = worst(&before, &after);
    assert!(d <= 1e-5, "{d} at frame {at}");

    r.command(A::Undo);
    assert_eq!(r.h.tracks.regions(0), &[stretch_region()]);
    let undone = r.play(frames);
    let (d, at) = worst(&before, &undone);
    assert!(d <= 1e-5, "undone: {d} at frame {at}");
}

/// Stretch from the original: after a commit at 100 and the tempo moved
/// to 110, the region goes back to the original recording with the
/// stretch, exactly the region it was before the commit (a slip and a
/// reverse included), so it plays as the region did at 110; one UNDO goes
/// back to the committed region. The original stays while the committed
/// take does.
#[test]
fn stretch_from_the_original_is_the_region_before_the_commit_at_any_tempo() {
    let map = TempoMap::constant(120.0).unwrap();
    let mut orig = stretch_region();
    orig.reverse_it(&map, RATE);
    orig.slip_by(-321.0);
    let mut r = Rig::new("original", 100.0, vec![orig]);
    r.until(|r| r.copies() == 1);
    let RenderOutcome::Stretched { take, .. } = r.commit(BAR) else {
        panic!("not committed");
    };
    let committed = r.h.tracks.regions(0)[0];
    assert!(!committed.reverse, "the committed take plays forwards");
    assert!(
        r.h.tracks.in_use(0),
        "the original stays for Stretch from the original"
    );
    r.command(A::Forget(0));
    assert!(r.h.tracks.take(0).is_some(), "not forgotten");

    assert!(r.t.command(r.frame, T::SetTempo(110.0)));
    r.period();
    r.command(A::Unstretch { track: 0, at: BAR });
    let back = r.h.tracks.regions(0)[0];
    assert_eq!(back, orig, "the region as before the commit");

    // It plays as the region did at 110, from its copy for 110.
    r.until(|r| r.copies() >= 1 && r.h.copy_counts().made >= 2);
    let frames = (3.2 * 4.0 * 60.0 / 110.0 * f64::from(RATE)) as usize;
    let unstretched = r.play(frames);
    let mut fresh = Rig::new("original-fresh", 110.0, vec![orig]);
    fresh.until(|r| r.copies() == 1);
    let as_before = fresh.play(frames);
    let (d, at) = worst(&as_before, &unstretched);
    assert!(d <= 1e-5, "{d} at frame {at}");

    r.command(A::Undo);
    assert_eq!(r.h.tracks.regions(0)[0], committed);
    assert_eq!(r.h.tracks.regions(0)[0].take, take);

    // Played backwards since the commit, it is refused until Reverse is
    // off again.
    r.command(A::Reverse { track: 0, at: BAR });
    let reversed = r.h.tracks.regions(0)[0];
    assert!(reversed.reverse);
    r.command(A::Unstretch { track: 0, at: BAR });
    assert_eq!(r.h.tracks.regions(0)[0], reversed, "refused backwards");
    r.command(A::Reverse { track: 0, at: BAR });
    assert_eq!(r.h.tracks.regions(0)[0], committed);
}

/// A clip of one region on Stretch at 100 (made at 120): its committed
/// take is its copy at 100 sample for sample, made at 100, and says where
/// it came from; its new region starts on the copy's frame where the clip
/// starts. The clip is the app's to change.
#[test]
fn a_clips_committed_take_is_its_copy_sample_for_sample() {
    let mut r = Rig::new("clip", 100.0, vec![]);
    let c = ClipRegion {
        start: 0,
        end: 2 * BAR,
        rec: REC,
        src: 777,
        phase: -0.125,
        gain: 1.0,
        fade_in: 0,
        fade_out: 0,
        into: 0,
        left: 0,
        follow: FollowTempo::Stretch,
        keep_pitch: false,
        bpm: 0.0,
        reverse: false,
    };
    let last_frame = 777 + 2 * BAR_120 as i64 + 4_000;
    let (job, desc) =
        r.h.clip_stretch_job(0, &[c], 2 * BAR, last_frame, 100.0, 5, 41)
            .unwrap();
    assert_eq!(desc.source, Source::Clip(5));
    assert!(!job.song);
    let (key, made, stretched) = (job.key, job.made, job.stretched);
    assert_eq!(
        (made.src, made.phase, made.bpm),
        (CopySpec::lead(&key), -0.125, 100.0)
    );
    let x = stretched.original(made.src as f64 + f64::from(made.phase));
    assert!((x - (777.0 - 0.125)).abs() < 1e-9, "{x}");
    assert!(r.h.commit_stretch(job, desc, 1_764_200_000).is_ok());
    let RenderOutcome::Stretched { take, song, .. } = r.outcome() else {
        panic!("not committed");
    };
    assert!(!song);
    assert!(r.h.tracks.regions(0).is_empty(), "the clip is the app's");

    // The copy, made here from the same frames.
    let src = self::take().audio;
    let from = CopySpec::frames_from(&key);
    let audio: Vec<f32> = (0..CopySpec::frames_in(&key) as i64)
        .map(|i| {
            let g = from + i;
            if (0..src.len() as i64).contains(&g) {
                src[g as usize]
            } else {
                0.0
            }
        })
        .collect();
    let copy = make(CopySpec {
        key,
        channels: 1,
        audio,
        over: None,
    })
    .unwrap();
    let info = r.h.tracks.take(take).unwrap();
    assert_eq!((info.frames, info.bpm), (copy.frames(), 100.0));
    assert_eq!(info.stretched, Some(stretched));
    let mut got = vec![0.0f32; info.frames];
    assert_eq!(r.h.tracks.read_take(take, 0, &mut got), Some(info.frames));
    assert!(got[..] == copy.data[..], "the copy, sample for sample");
}

/// The tempo moving while it renders commits nothing: its take goes and
/// the region stays on its stretch.
#[test]
fn the_tempo_moving_while_it_renders_commits_nothing() {
    let mut r = Rig::new("tempo", 100.0, vec![stretch_region()]);
    let (job, desc) = r.h.stretch_job(0, BAR).unwrap();
    assert!(r.h.commit_stretch(job, desc, 0).is_ok());
    assert!(r.t.command(r.frame, T::SetTempo(105.0)));
    assert_eq!(r.outcome(), RenderOutcome::Failed(RenderFailure::Tempo));
    assert_eq!(r.h.tracks.regions(0), &[stretch_region()]);
    assert_eq!(r.h.tracks.takes().count(), 1, "its take went");
}

/// What can't be committed is refused in words: no region there; one
/// Off, or at the tempo it was made at; the tempo changing over it; a
/// tempo further than a stretch goes. Stretch from the original is
/// refused for a region whose take no stretch made.
#[test]
fn a_stretch_that_cant_be_committed_is_refused_in_words() {
    let off = Region::of(4 * BAR, 5 * BAR, 0, (0, 0.0), 120.0);
    // Made at 30 by hand: at 150 it would play five times as fast.
    let far = Region {
        follow: FollowTempo::Stretch,
        ..Region::of(6 * BAR, 7 * BAR, 0, (0, 0.0), 30.0)
    };
    let mut r = Rig::new("refused", 120.0, vec![stretch_region(), off, far]);
    let no = |r: &Rig, at: i64| r.h.stretch_job(0, at).err();
    assert_eq!(no(&r, 9 * BAR), Some(StretchRefused::NoRegion));
    assert_eq!(no(&r, 4 * BAR), Some(StretchRefused::NoStretch));
    // At 120 it plays at its own tempo: nothing to commit.
    assert_eq!(no(&r, BAR), Some(StretchRefused::NoStretch));
    let map = TempoMap::new(&[
        Segment {
            start: 0,
            bpm: 100.0,
        },
        Segment {
            start: 2 * BAR,
            bpm: 110.0,
        },
    ])
    .unwrap();
    assert!(r.t.set_tempo_map(map).is_ok());
    r.period();
    assert_eq!(no(&r, BAR), Some(StretchRefused::TempoChanges));
    assert!(r
        .t
        .set_tempo_map(TempoMap::constant(150.0).unwrap())
        .is_ok());
    r.period();
    assert_eq!(no(&r, 6 * BAR), Some(StretchRefused::TooFar));
    for why in [
        StretchRefused::NoRegion,
        StretchRefused::NoStretch,
        StretchRefused::TooFar,
        StretchRefused::TempoChanges,
        StretchRefused::NotInMemory,
        StretchRefused::NoTrack,
    ] {
        assert!(!why.words().is_empty());
    }
    // No stretch made its take: Stretch from the original changes nothing.
    let regions = r.h.tracks.regions(0).to_vec();
    r.command(A::Unstretch { track: 0, at: BAR });
    assert_eq!(r.h.tracks.regions(0), &regions[..]);
    let s = Stretched {
        from: REC,
        at: 10.0,
        speed: 0.5,
        bpm: 120.0,
        reverse: false,
    };
    assert_eq!(s.back(20, 0.25, 8.0), (20, 0.125, 4.0));
    // A region from frame 1000 and no fraction, slipped 100.3 frames,
    // committed at 100 BPM (made at 120) with the copy's lead 37, comes
    // back exactly so.
    let speed = 100.0 / 120.0;
    let s = Stretched {
        at: 1000.0 - 37.0 * speed,
        speed,
        ..s
    };
    assert_eq!(s.back(37, 0.0, 100.3 / speed), (1000, 0.0, 100.3));
    assert_eq!(Stretched::from_word(&s.word()), Some(s));
}
