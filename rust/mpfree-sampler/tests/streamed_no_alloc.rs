//! Voices playing from the stick (sampler plan step 22b) never allocate or
//! free on the sound thread: the per-part gather, the reads on the
//! voices' own thread (here and on a lane), hits past the streamed voice
//! limit, loops let go, a cold stick's gaps and the player's period round
//! it. A counting global allocator watches the test's own thread.
//!
//! This test file is its own program, so its global allocator (the only
//! unsafe code here, a pass-through to the system allocator) does not
//! affect the library, which forbids unsafe code.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use mpfree_lanes::Config as LaneConfig;
use mpfree_sampler::engine::{Engine, EngineView, Event, PadOut, StreamLayer};
use mpfree_sampler::model::*;
use mpfree_stream::coord::Plan;
use mpfree_stream::msg::SAMPLER_SOURCES;
use mpfree_stream::player::Config;
use mpfree_stream::testkit::{float_wav, folder, Rig};

struct Counting;
thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
}
static CALLS: AtomicUsize = AtomicUsize::new(0);

fn count() {
    if WATCH.with(Cell::get) {
        CALLS.fetch_add(1, Ordering::Relaxed);
    }
}
fn watch(on: bool) {
    WATCH.with(|w| w.set(on));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count();
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const RATE: u32 = 44_100;
const BLOCK: usize = 128;

struct Channels(Vec<[Vec<f32>; 2]>);

impl PadOut for Channels {
    fn pad(&mut self, _kit: usize, pad: usize) -> Option<(&mut [f32], &mut [f32])> {
        let [l, r] = self.0.get_mut(pad)?;
        Some((&mut l[..], &mut r[..]))
    }
}

#[test]
fn voices_from_the_stick_never_allocate_on_the_sound_thread() {
    let frames = 200_000usize;
    let data: Vec<f32> = (0..frames * 2)
        .map(|i| ((i as f32) * 0.001).sin() * 0.5)
        .collect();
    let path = folder("sampler-streamed-noalloc").join("long.wav");
    float_wav(&path, RATE, 2, &data);
    let s = Source::new("long", RATE, 2, data).unwrap();
    let mut p = Project::new();
    p.add_source(s.clone());
    // A one-shot, one tuned down, one up, a forward loop, a gate.
    let mut regions = vec![Region::whole(&s); 5];
    regions[1].tune_cents = -700;
    regions[2].tune_cents = 900;
    regions[3].mode = PlayMode::Loop;
    regions[3].sustain_loop = Some(Loop {
        start: 10_000,
        end: 14_000,
        crossfade: 0,
        mode: LoopMode::Forward,
    });
    regions[4].mode = PlayMode::Gate;
    for (pad, r) in regions.into_iter().enumerate() {
        p.set_pad(pad, Some(Pad::new("x", Layer::new(r))), None)
            .unwrap();
    }
    let mut view = EngineView::build(&p, RATE);
    let source = SAMPLER_SOURCES.start as u16;
    for (pad, top) in [1.0, 1.0, 1.8, 1.0, 1.0].into_iter().enumerate() {
        assert!(view.set_stream(pad, 0, Some(StreamLayer { source, top })));
    }
    for split in [false, true] {
        // A cold stick each time.
        let mut rig = Rig::new(
            Config {
                slots: 48,
                ..Config::default()
            },
            Plan::default(),
        );
        rig.c.new_project();
        rig.c.open(source, &path).expect("opens");
        let mut e = Engine::new(RATE, 12);
        e.set_view(view.clone());
        e.enable_streams();
        e.set_stream_limit(4);
        if split {
            e.split(LaneConfig {
                name: "noalloc-lane".into(),
                threaded: true,
                ..LaneConfig::default()
            })
            .unwrap();
        }
        let mut ch = Channels(
            (0..8)
                .map(|_| [vec![0.0; BLOCK], vec![0.0; BLOCK]])
                .collect(),
        );
        let deadline = Duration::from_secs(5);
        for b in 0..1_500usize {
            let far = Instant::now() + deadline;
            // Watched: the events, the player's period and the render.
            watch(true);
            if b % 37 == 0 {
                e.schedule(
                    (b % BLOCK) as u32,
                    Event::NoteOn {
                        pad: (b / 37 % 5) as u8,
                        velocity: 100,
                    },
                );
            }
            if b % 301 == 150 {
                e.schedule(3, Event::NoteOff { pad: 3 });
                e.schedule(4, Event::NoteOff { pad: 4 });
            }
            for c in &mut ch.0 {
                c[0].fill(0.0);
                c[1].fill(0.0);
            }
            rig.p.begin();
            e.render_routed_with(BLOCK, &mut ch, far, &mut rig.p);
            rig.p.end(BLOCK as u32);
            let _ = (e.stats(), e.streamed_voices(), e.playheads().count());
            watch(false);
            assert_eq!(CALLS.load(Ordering::Relaxed), 0, "block {b}, split {split}");
            rig.c.step();
        }
        let st = e.stats();
        assert!(st.stream_steals > 0, "past the limit: {st:?}");
        assert!(st.stream_missed > 0, "a cold stick: {st:?}");
    }
}
