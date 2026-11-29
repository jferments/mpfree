//! The loops' tempo copies (prints) on the one scheduler and in the one
//! budget for derived audio, Clear copies, and Repitch (audio tracks
//! rethink, 5d.4).

use super::*;
use mpfree_looper::{LoopTempo, TempoFollow};
use mpfree_stretch::budget::{Cache, DEFAULT_TOTAL};
use mpfree_stretch::sched::{Config, Sched};
use mpfree_transport::{Command as T, Transport};

/// A bar of 441 Hz recorded at 120 BPM, playing, on a scheduler (and
/// budget) of its own.
struct Rig {
    h: LoopHost,
    t: Transport,
    b: Block,
    f: u64,
    sched: Sched,
}

impl Rig {
    fn new(tempo: Option<LoopTempo>) -> Rig {
        let sched = Sched::new(Config::default());
        let mut h = LoopHost::new(44_100, 30);
        h.print_on(sched.clone());
        let mut r = Rig {
            h,
            t: Transport::new(44_100, 120.0).unwrap(),
            b: Block::new(),
            f: 0,
            sched,
        };
        r.h.command(Command::SetBars(Some(1)));
        r.h.command(Command::Record);
        r.t.command(0, T::Play);
        while r.h.looper.status().phase != Phase::Playing {
            r.period(true);
        }
        assert_eq!(r.h.looper.status().frames, 88_200);
        if let Some(tempo) = tempo {
            r.h.command(Command::SetTempo(tempo));
            r.period(false);
        }
        r
    }

    fn period(&mut self, rec: bool) -> [f32; PERIOD] {
        assert!(self.t.process(PERIOD as u32, &mut self.b));
        let (mut l, mut r) = ([0.0; PERIOD], [0.0; PERIOD]);
        if rec {
            for i in 0..PERIOD {
                let f = self.f + i as u64;
                l[i] = 0.5 * (f as f64 * std::f64::consts::TAU / 100.0).sin() as f32;
                r[i] = l[i];
            }
        }
        self.h.take_pads(&l, &r);
        let (mut l, mut r) = ([0.0; PERIOD], [0.0; PERIOD]);
        self.h.period(&self.b, &mut l, &mut r);
        self.f += PERIOD as u64;
        l
    }

    fn tempo(&mut self, bpm: f64) {
        self.t.command(self.t.frame(), T::SetTempo(bpm));
    }

    /// Periods, a little apart, until `done` (within two minutes).
    fn until(&mut self, what: &str, done: impl Fn(&LoopHost) -> bool) {
        let start = std::time::Instant::now();
        while !done(&self.h) {
            assert!(
                start.elapsed().as_secs() < 120,
                "{what}: {}",
                self.h.describe()
            );
            self.period(false);
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    /// The pitch of `periods` periods, from the first and last upward zero
    /// crossing.
    fn pitch(&mut self, periods: usize) -> f64 {
        let mut out = Vec::new();
        for _ in 0..periods {
            out.extend(self.period(false));
        }
        let x: Vec<usize> = (1..out.len())
            .filter(|&i| out[i - 1] < 0.0 && out[i] >= 0.0)
            .collect();
        (x.len() - 1) as f64 * 44_100.0 / (x[x.len() - 1] - x[0]) as f64
    }
}

/// Bytes of a stereo print `frames` long.
fn bytes(frames: usize) -> u64 {
    (2 * frames * 4) as u64
}

/// A loop's copy at another tempo is made on the one scheduler, beside
/// the tracks' copies and the Warps, and what it holds counts in the one
/// budget as the looper's ("Loop copies" on the Memory card); a copy
/// made again at another tempo replaces it there.
#[test]
fn a_loops_copy_is_made_on_the_one_scheduler_and_counts_in_the_budget() {
    let mut r = Rig::new(None);
    let budget = r.sched.budget();
    assert_eq!(budget.share(Cache::Looper), (0, 0));
    r.tempo(100.0);
    r.until("no print at 100 BPM", |h| h.looper.status().printed);
    assert_eq!(r.sched.counts().done, 1, "made on the rig's scheduler");
    assert_eq!(Cache::Looper.name(), "Loop copies");
    let (held, making) = budget.share(Cache::Looper);
    assert_eq!(making, 0);
    assert!(held >= bytes(105_840), "{held}");
    assert_eq!(held, r.h.looper.print_bytes() as u64);
    assert_eq!(r.h.print_counts(), (1, 0, 0, 0));
    // At 110 the copy at 100 goes once the new one has taken over.
    r.tempo(110.0);
    r.until("no print at 110 BPM", |h| {
        h.looper.print_info(0).is_some_and(|p| p.0 == 96_218) && h.looper.status().printed
    });
    for _ in 0..20 {
        r.period(false);
    }
    let held = budget.share(Cache::Looper).0;
    assert!((bytes(96_218)..bytes(105_840)).contains(&held), "{held}");
    // One print a tempo: none asked for again while one waits a pass for
    // its loop point.
    assert_eq!(r.h.print_counts(), (2, 0, 0, 0), "{}", r.h.describe());
    assert_eq!(r.sched.counts().done, 2);
    // Back at its own tempo, the loop plays its layers: no copy is held.
    r.tempo(120.0);
    r.until("the print stays at 120 BPM", |h| {
        h.looper.print_info(0).is_none() && !h.looper.status().printed
    });
    for _ in 0..20 {
        r.period(false);
    }
    assert_eq!(budget.share(Cache::Looper), (0, 0));
}

/// A copy the budget has no room for isn't made, counted once (not asked
/// for every period), and is made once room comes back; the loop plays
/// like tape meanwhile.
#[test]
fn a_loop_copy_with_no_room_in_the_budget_waits_for_room() {
    let mut r = Rig::new(None);
    let budget = r.sched.budget();
    budget.set_total(bytes(105_840) - 1);
    r.tempo(100.0);
    for _ in 0..300 {
        r.period(false);
    }
    assert!(!r.h.looper.status().printed);
    assert!(r.h.printer.doing.is_none() && !r.h.printer.asked);
    assert_eq!(r.h.print_counts(), (0, 0, 0, 1), "{}", r.h.describe());
    assert!(
        r.h.describe().contains("1 with no room"),
        "{}",
        r.h.describe()
    );
    let tape = r.pitch(30);
    assert!((tape - 367.5).abs() < 2.0, "tape {tape}");
    assert_eq!(r.sched.counts().done, 0);
    budget.set_total(DEFAULT_TOTAL);
    r.until("no print once there was room", |h| {
        h.looper.status().printed
    });
    assert_eq!(r.h.print_counts(), (1, 0, 0, 1));
    let kept = r.pitch(100);
    assert!((kept - 441.0).abs() < 2.0, "print {kept}");
}

/// Clear copies lets go of the copies of loops muted (or off), never of
/// one heard; a loop's copy that went is not made again while it is
/// silent, and is as soon as it is heard.
#[test]
fn clear_copies_lets_go_of_a_silent_loops_copy_until_it_is_heard() {
    let mut r = Rig::new(None);
    let budget = r.sched.budget();
    r.tempo(100.0);
    r.until("no print at 100 BPM", |h| h.looper.status().printed);
    assert_eq!(r.h.clear_copies(), 0, "the loop is heard");
    assert!(r.h.looper.print_info(0).is_some());
    r.h.command(Command::Mute(true));
    for _ in 0..20 {
        r.period(false);
    }
    assert_eq!(r.h.clear_copies(), 1);
    r.until("the print stays", |h| h.looper.print_info(0).is_none());
    for _ in 0..300 {
        r.period(false);
    }
    assert!(r.h.looper.print_info(0).is_none());
    assert!(r.h.printer.doing.is_none(), "made again while muted");
    assert_eq!(budget.share(Cache::Looper), (0, 0));
    assert_eq!(r.h.clear_copies(), 0, "nothing left to clear");
    r.h.command(Command::Mute(false));
    r.until("no print once heard", |h| h.looper.status().printed);
    assert_eq!(r.h.print_counts().0, 2);
}

/// A loop on Repitch plays like tape at any tempo, its pitch going with
/// it: no copy is made, and none held. At another speed it gets only
/// the octaves, at its own length, whatever the song's tempo.
#[test]
fn a_loop_on_repitch_gets_no_copy_and_its_pitch_follows_the_tempo() {
    let repitch = LoopTempo {
        follow: TempoFollow::Repitch,
        keep_pitch: false,
    };
    let mut r = Rig::new(Some(repitch));
    assert_eq!(r.h.looper.status().tempo, repitch);
    r.tempo(100.0);
    for _ in 0..300 {
        r.period(false);
    }
    assert!(!r.h.printer.asked && r.h.printer.doing.is_none());
    assert!(!r.h.looper.status().printed);
    let tape = r.pitch(30);
    assert!((tape - 367.5).abs() < 2.0, "tape {tape}");
    assert_eq!(r.sched.budget().share(Cache::Looper), (0, 0));
    // An octave down: two bars long at its own tempo (Stretch would make
    // it 211,680 frames, two bars at 100).
    r.h.command(Command::Edit(Edit::Speed(-1)));
    r.until("no print asked for at the octave", |h| {
        h.printer.doing.is_some()
    });
    assert_eq!(r.h.printer.doing.unwrap().frames, 176_400);
    // A Stretch loop at another speed asks at the tempo.
    let mut r = Rig::new(None);
    r.tempo(100.0);
    r.until("no print at 100 BPM", |h| h.looper.status().printed);
    r.h.command(Command::Edit(Edit::Speed(-1)));
    r.until("no print asked for at the octave", |h| {
        h.printer.doing.is_some_and(|d| d.frames != 105_840)
    });
    assert_eq!(r.h.printer.doing.unwrap().frames, 211_680);
}

/// A print heard goes to the scheduler as what something playing needs
/// next; one for a loop muted as one that may be wanted.
#[test]
fn a_heard_loops_copy_is_protected_and_a_muted_ones_speculative() {
    use mpfree_stretch::sched::Priority;
    let mut r = Rig::new(None);
    r.tempo(100.0);
    r.until("no print asked for", |h| h.printer.doing.is_some());
    assert_eq!(r.h.printer.doing.unwrap().priority, Priority::Protect);
    let mut r = Rig::new(None);
    r.h.command(Command::Mute(true));
    for _ in 0..20 {
        r.period(false);
    }
    r.tempo(100.0);
    r.until("no print asked for", |h| h.printer.doing.is_some());
    assert_eq!(r.h.printer.doing.unwrap().priority, Priority::Speculative);
}

/// A loop's cell on keep pitch launched at another tempo waits for its
/// copy (5d.4d): the looper lists the loop by its lasting id with the
/// tempo it was made at; its print is asked for first, at Urgent, even
/// while it is silent (once there is room), and Clear copies keeps it
/// while the launch waits;
/// the loop is ready for its launch once its print is in. Waiting no
/// more, its print goes as a silent loop's does.
#[test]
fn a_launch_waiting_for_its_loops_copy_asks_for_it_at_urgent() {
    use mpfree_stretch::sched::Priority;
    let keep = LoopTempo {
        follow: TempoFollow::Stretch,
        keep_pitch: true,
    };
    let mut r = Rig::new(Some(keep));
    r.h.set_loop_id(0, 77);
    let keeps = r.h.keeps();
    assert_eq!(keeps[0].0, 77);
    assert!((keeps[0].1 - 120.0).abs() < 0.01, "{keeps:?}");
    assert!(keeps[1..].iter().all(|k| k.0 == 0), "{keeps:?}");
    assert!(r.h.loop_ready(77), "at its own tempo it needs none");
    assert!(r.h.loop_ready(99), "a loop not here needs nothing");
    // On time, it isn't listed: its launch never waits.
    r.h.command(Command::SetTempo(LoopTempo {
        follow: TempoFollow::Stretch,
        keep_pitch: false,
    }));
    r.period(false);
    assert_eq!(r.h.keeps()[0].0, 0);
    r.h.command(Command::SetTempo(keep));
    r.h.command(Command::Mute(true));
    for _ in 0..20 {
        r.period(false);
    }
    assert_eq!(r.h.keeps()[0].0, 77, "muted, still listed");
    // No room for it at first: not ready.
    let budget = r.sched.budget();
    budget.set_total(bytes(105_840) - 1);
    r.h.launch_waits([77]);
    r.tempo(100.0);
    for _ in 0..300 {
        r.period(false);
    }
    assert!(!r.h.loop_ready(77), "no copy at 100: {}", r.h.describe());
    budget.set_total(DEFAULT_TOTAL);
    r.until("no print asked for", |h| h.printer.doing.is_some());
    assert_eq!(r.h.printer.doing.unwrap().priority, Priority::Urgent);
    r.until("no print", |h| h.looper.status().printed);
    assert!(r.h.loop_ready(77));
    assert_eq!(r.h.clear_copies(), 0, "its launch waits for it");
    assert!(r.h.looper.print_info(0).is_some());
    r.h.launch_waits([]);
    assert_eq!(r.h.clear_copies(), 1);
}
