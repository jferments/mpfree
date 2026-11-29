//! Behaviour of the grain engine, checked against the signal.

use mpfree_grain::window::{value, TABLE};
use mpfree_grain::*;

const RATE: u32 = 48_000;

/// Renders `frames` in periods of `block`, starting at transport frame `t0`.
fn run<S: GrainSource>(
    v: &mut GrainVoice,
    src: &S,
    budget: &mut Budget,
    t0: u64,
    frames: usize,
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; frames];
    let mut r = vec![0.0; frames];
    let mut at = 0;
    while at < frames {
        let n = block.min(frames - at);
        v.render(
            src,
            budget,
            t0 + at as u64,
            &mut l[at..at + n],
            &mut r[at..at + n],
        );
        at += n;
    }
    (l, r)
}

/// Start frames of bursts: the first non-zero frame after a silent one.
fn bursts(x: &[f32]) -> Vec<usize> {
    (0..x.len())
        .filter(|&i| x[i] != 0.0 && (i == 0 || x[i - 1] == 0.0))
        .collect()
}

fn ramp(frames: usize) -> Vec<f32> {
    (0..frames).map(|i| i as f32 * 1e-4).collect()
}

#[test]
fn windows_are_zero_at_the_ends_and_shaped_right() {
    let shapes = [
        Window::Hann,
        Window::Tukey { taper: 0.3 },
        Window::Trapezoid { ramp: 0.1 },
        Window::Exponential { decay: 6.0 },
        Window::Shape { shape: 0.0 },
        Window::Shape { shape: 0.3 },
        Window::Shape { shape: 0.5 },
        Window::Shape { shape: 0.7 },
        Window::Shape { shape: 0.9 },
        Window::Shape { shape: 1.0 },
    ];
    for s in shapes {
        let t = WindowTable::new(s);
        assert!(t.at(0.0).abs() < 1e-6, "{s:?} start");
        assert!(t.at(1.0).abs() < 1e-6, "{s:?} end");
        for i in 0..=200 {
            let x = i as f32 / 200.0;
            let w = t.at(x);
            assert!((0.0..=1.0 + 1e-6).contains(&w));
            // The table matches the formula to within interpolation error,
            // which is largest at the sharp corners (the 2 % attack).
            assert!((w - value(s, x)).abs() < 0.03, "{s:?} at {x}");
        }
    }
    let hann = WindowTable::new(Window::Hann);
    assert!((hann.at(0.5) - 1.0).abs() < 1e-6);
    for i in 0..TABLE {
        let x = i as f32 / TABLE as f32;
        assert!((hann.at(x) - hann.at(1.0 - x)).abs() < 1e-5, "symmetric");
    }
    // Tukey with a full taper is Hann; a short taper is flat in the middle.
    for i in 0..=100 {
        let x = i as f32 / 100.0;
        assert!((value(Window::Tukey { taper: 1.0 }, x) - value(Window::Hann, x)).abs() < 1e-5);
    }
    assert_eq!(value(Window::Tukey { taper: 0.2 }, 0.5), 1.0);
    assert_eq!(value(Window::Trapezoid { ramp: 0.25 }, 0.125), 0.5);
    // Exponential peaks early.
    let e = WindowTable::new(Window::Exponential { decay: 6.0 });
    assert!(
        value(Window::Exponential { decay: 6.0 }, 0.02) > 0.999
            && e.at(0.03) > 0.9
            && e.at(0.5) < 0.1
    );
}

#[test]
fn the_shape_knob_goes_from_square_to_hann_to_swell_and_pluck() {
    let at = |shape: f32, x: f32| value(Window::Shape { shape }, x);
    let peak = |shape: f32| {
        (0..=1000)
            .map(|i| i as f32 / 1000.0)
            .fold((0.0, 0.0), |(px, pw), x| {
                let w = at(shape, x);
                if w > pw {
                    (x, w)
                } else {
                    (px, pw)
                }
            })
            .0
    };
    for i in 0..=100 {
        let x = i as f32 / 100.0;
        // Square: full but for 1 % fades. Triangle at 40 %, Hann at 60 %.
        if (0.01..=0.99).contains(&x) {
            assert!((at(0.0, x) - 1.0).abs() < 1e-5, "square at {x}");
        }
        assert!((at(0.4, x) - (1.0 - (2.0 * x - 1.0).abs())).abs() < 1e-5);
        assert!((at(0.6, x) - value(Window::Hann, x)).abs() < 1e-5);
    }
    // It never jumps as the knob turns: a 1 % turn moves the window by
    // under 5 % of its height on average (the pluck sweep moves most).
    for k in 0..100 {
        let s = k as f32 / 100.0;
        let moved: f32 = (0..=1000)
            .map(|i| (at(s, i as f32 / 1000.0) - at(s + 0.01, i as f32 / 1000.0)).abs())
            .sum::<f32>()
            / 1001.0;
        assert!(moved < 0.05, "{s}: {moved}");
    }
    // The swell peaks late, the pluck early.
    assert!((peak(0.8) - 0.92).abs() < 0.005, "{}", peak(0.8));
    assert!((peak(1.0) - 0.04).abs() < 0.005, "{}", peak(1.0));
    // Where the older windows sit on the knob.
    assert_eq!(Window::Hann.shape_value(), 0.6);
    assert!((Window::Trapezoid { ramp: 0.5 }.shape_value() - 0.4).abs() < 1e-6);
    assert_eq!(Window::Trapezoid { ramp: 0.01 }.shape_value(), 0.0);
    assert_eq!(Window::Tukey { taper: 1.0 }.shape_value(), 0.6);
    assert_eq!(Window::Exponential { decay: 6.0 }.shape_value(), 1.0);
    assert_eq!(Window::Shape { shape: f32::NAN }.shape_value(), 0.6);
}

#[test]
fn one_grain_is_the_source_times_the_window() {
    let data = ramp(48_000);
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 1);
    v.set_params(Params {
        position: 0.25,
        size_ms: 10.0,
        density: 1.0,
        ..Params::default()
    });
    v.start();
    let mut b = Budget::new(256);
    let (l, r) = run(&mut v, &src, &mut b, 0, 2000, 128);
    assert_eq!(v.stats().spawned, 1);
    let size = 480;
    let w = WindowTable::new(Window::Hann);
    for k in 0..size {
        let want = (12_000 + k) as f32 * 1e-4 * w.at(k as f32 / (size - 1) as f32);
        assert!((l[k] - want).abs() < 1e-5, "frame {k}: {} vs {want}", l[k]);
        assert_eq!(l[k], r[k]);
    }
    assert!(l[size..].iter().all(|&x| x == 0.0));
    assert!(!v.is_active() || v.is_spawning());
}

#[test]
fn width_narrows_or_widens_a_stereo_grain_and_leaves_mono_alone() {
    // Left a rising ramp, right a falling one half as steep: one grain,
    // centred, so each side is its channel times the window.
    let frames = 48_000;
    let stereo: Vec<f32> = (0..frames)
        .flat_map(|i| [i as f32 * 1e-4, -(i as f32) * 0.5e-4])
        .collect();
    let mono = ramp(frames);
    let size = 480;
    let w = WindowTable::new(Window::Hann);
    let grain = |data: &[f32], ch: usize, width: f32| {
        let src = Clip::new(data, ch, RATE).unwrap();
        let mut v = GrainVoice::new(RATE, 1);
        v.set_params(Params {
            position: 0.25,
            size_ms: 10.0,
            density: 1.0,
            width,
            ..Params::default()
        });
        v.start();
        let mut b = Budget::new(256);
        let out = run(&mut v, &src, &mut b, 0, 2000, 128);
        assert_eq!(v.stats().spawned, 1);
        out
    };
    for width in [1.0, 0.0, 0.5, 2.0] {
        let (l, r) = grain(&stereo, 2, width);
        for k in 0..size {
            let (a, b) = ((12_000 + k) as f32 * 1e-4, -((12_000 + k) as f32) * 0.5e-4);
            let (mid, side) = ((a + b) / 2.0, width * (a - b) / 2.0);
            let win = w.at(k as f32 / (size - 1) as f32);
            let (want_l, want_r) = ((mid + side) * win, (mid - side) * win);
            assert!(
                (l[k] - want_l).abs() < 1e-4,
                "width {width}, frame {k}: {} vs {want_l}",
                l[k]
            );
            assert!(
                (r[k] - want_r).abs() < 1e-4,
                "width {width}, frame {k}: {} vs {want_r}",
                r[k]
            );
        }
        if width == 0.0 {
            assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6), "mono");
        }
    }
    // A mono sound has no width: every value plays it the same.
    let (l1, r1) = grain(&mono, 1, 1.0);
    for width in [0.0, 2.0] {
        let (l, r) = grain(&mono, 1, width);
        assert_eq!((&l, &r), (&l1, &r1), "width {width}");
    }
}

#[test]
fn pitch_and_reverse_change_the_read_speed() {
    let data = ramp(48_000);
    let src = Clip::new(&data, 1, RATE).unwrap();
    let w = WindowTable::new(Window::Hann);
    for (pitch, reverse, inc) in [
        (12.0, 0.0, 2.0f64),
        (-12.0, 0.0, 0.5),
        (0.0, 1.0, -1.0),
        (7.0, 1.0, -(7.0f64 / 12.0).exp2()),
    ] {
        let mut v = GrainVoice::new(RATE, 3);
        v.set_params(Params {
            position: 0.5,
            size_ms: 10.0,
            density: 1.0,
            pitch,
            reverse,
            ..Params::default()
        });
        v.start();
        let (l, _) = run(&mut v, &src, &mut Budget::new(8), 0, 600, 64);
        for k in 0..480 {
            let pos = 24_000.0 + k as f64 * inc;
            let want = (pos * 1e-4) as f32 * w.at(k as f32 / 479.0);
            assert!(
                (l[k] - want).abs() < 2e-5,
                "pitch {pitch} rev {reverse} frame {k}: {} vs {want}",
                l[k]
            );
        }
    }
}

#[test]
fn the_source_rate_sets_the_pitch() {
    // A 24 kHz source played on a 48 kHz output reads half a frame per frame.
    let data = ramp(24_000);
    let src = Clip::new(&data, 1, 24_000).unwrap();
    let mut v = GrainVoice::new(RATE, 3);
    v.set_params(Params {
        position: 0.5,
        size_ms: 10.0,
        density: 1.0,
        ..Params::default()
    });
    v.start();
    let (l, _) = run(&mut v, &src, &mut Budget::new(8), 0, 480, 480);
    let w = WindowTable::new(Window::Hann);
    let want = (12_000.0 + 240.0 * 0.5) * 1e-4 * w.at(0.5 * 480.0 / 479.0);
    assert!((l[240] - want).abs() < 2e-5);
}

#[test]
fn same_seed_same_cloud_and_another_seed_differs() {
    let data: Vec<f32> = (0..96_000)
        .map(|i| ((i as f32) * 0.01).sin() * 0.5)
        .collect();
    let src = Clip::new(&data, 2, RATE).unwrap();
    let p = Params {
        spray: 0.8,
        size_ms: 40.0,
        density: 120.0,
        pitch_spray: 7.0,
        reverse: 0.3,
        spread: 1.0,
        scan: 0.5,
        ..Params::default()
    };
    let render = |seed| {
        let mut v = GrainVoice::new(RATE, seed);
        v.set_params(p);
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 48_000, 128)
    };
    let a = render(42);
    let b = render(42);
    assert!(a
        .0
        .iter()
        .zip(&b.0)
        .all(|(x, y)| x.to_bits() == y.to_bits()));
    assert!(a
        .1
        .iter()
        .zip(&b.1)
        .all(|(x, y)| x.to_bits() == y.to_bits()));
    assert_ne!(a.0, render(43).0);
    // Spread pans grains apart.
    assert_ne!(a.0, a.1);
}

#[test]
fn period_size_does_not_change_the_output() {
    let data: Vec<f32> = (0..48_000)
        .map(|i| ((i * 31) % 97) as f32 / 97.0 - 0.5)
        .collect();
    let src = Clip::new(&data, 1, RATE).unwrap();
    let p = Params {
        spray: 0.5,
        size_ms: 25.0,
        density: 90.0,
        pitch_spray: 3.0,
        scan: 1.0,
        ..Params::default()
    };
    let render = |block| {
        let mut v = GrainVoice::new(RATE, 9);
        v.set_params(p);
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 24_000, block).0
    };
    let a = render(128);
    for block in [1, 64, 333, 4096] {
        let b = render(block);
        let worst = a
            .iter()
            .zip(&b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-4, "block {block}: {worst}");
    }
}

#[test]
fn free_running_density_makes_the_right_number_of_grains() {
    let data = vec![0.5; 48_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    for density in [5.0, 50.0, 200.0] {
        let mut v = GrainVoice::new(RATE, 1);
        v.set_params(Params {
            size_ms: 5.0,
            density,
            timing: 0.0,
            ..Params::default()
        });
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 48_000, 128);
        let want = density as u64;
        assert!(
            v.stats().spawned.abs_diff(want) <= 1,
            "density {density}: {}",
            v.stats().spawned
        );
    }
}

/// Frames between the starts of the grains a voice with `p` makes over
/// `frames` (1 ms grains on a steady level, so each grain is a burst), and
/// how many grains it made.
fn gaps(p: Params, frames: usize) -> (Vec<usize>, u64) {
    let data = vec![0.5; 48_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 9);
    v.set_params(Params { size_ms: 1.0, ..p });
    v.start();
    let (l, _) = run(&mut v, &src, &mut Budget::new(256), 0, frames, 128);
    let g = bursts(&l).windows(2).map(|w| w[1] - w[0]).collect();
    (g, v.stats().spawned)
}

/// The runs of a sparse cloud's grains (start, frames, peak) on a steady
/// level: each grain is a run of non-zero frames.
fn runs(p: Params, frames: usize) -> Vec<(usize, usize, f32)> {
    let data = vec![0.5; 96_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 4);
    v.set_params(p);
    v.start();
    let (l, _) = run(&mut v, &src, &mut Budget::new(256), 0, frames, 128);
    let mut out = Vec::new();
    let mut i = 0;
    while i < l.len() {
        if l[i] == 0.0 {
            i += 1;
            continue;
        }
        let from = i;
        let mut peak = 0.0f32;
        while i < l.len() && l[i] != 0.0 {
            peak = peak.max(l[i].abs());
            i += 1;
        }
        // A run cut off by the end of the render isn't a whole grain.
        if i < l.len() {
            out.push((from, i - from, peak));
        }
    }
    out
}

#[test]
fn size_spray_varies_each_grains_length_from_half_to_double() {
    // 20 ms grains (960 frames), 5 a second, so none overlap.
    let p = Params {
        size_ms: 20.0,
        density: 5.0,
        timing: 0.0,
        ..Params::default()
    };
    let plain = runs(p, 480_000);
    assert!(plain.len() >= 45, "{}", plain.len());
    let first = plain[0].1;
    assert!(plain.iter().all(|r| r.1 == first), "{plain:?}");
    let varied = runs(
        Params {
            size_spray: 1.0,
            ..p
        },
        480_000,
    );
    assert_eq!(varied.len(), plain.len(), "the density is kept");
    let lens: Vec<usize> = varied.iter().map(|r| r.1).collect();
    let (lo, hi) = (*lens.iter().min().unwrap(), *lens.iter().max().unwrap());
    assert!(lo >= 960 / 2 - 4 && hi <= 960 * 2 + 4, "{lo} to {hi}");
    assert!(lo < 700 && hi > 1400, "{lo} to {hi}: not spread");
    // The starts don't move: the variation has its own random sequence.
    let starts = |r: &[(usize, usize, f32)]| r.iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(starts(&plain), starts(&varied));
}

#[test]
fn level_spray_varies_grain_levels_and_a_dense_cloud_keeps_its_level() {
    let p = Params {
        size_ms: 20.0,
        density: 5.0,
        timing: 0.0,
        ..Params::default()
    };
    let plain = runs(p, 480_000);
    let varied = runs(
        Params {
            level_spray: 1.0,
            ..p
        },
        480_000,
    );
    assert_eq!(plain.len(), varied.len());
    let top = plain[0].2;
    let db: Vec<f32> = varied.iter().map(|r| 20.0 * (r.2 / top).log10()).collect();
    let (lo, hi) = db
        .iter()
        .fold((0.0f32, -99.0f32), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(lo >= -24.1 && hi <= 0.01, "{lo} to {hi} dB");
    assert!(lo < -16.0 && hi > -6.0, "{lo} to {hi} dB: not spread");
    // Same grains at the same places, only their levels change.
    for (a, b) in plain.iter().zip(&varied) {
        assert_eq!((a.0, a.1), (b.0, b.1));
    }

    // A dense cloud of noise keeps its level within 1 dB.
    let mut rng = Rng::new(7);
    let data: Vec<f32> = (0..96_000).map(|_| rng.bipolar() * 0.5).collect();
    let src = Clip::new(&data, 1, RATE).unwrap();
    let rms = |level_spray: f32| {
        let mut v = GrainVoice::new(RATE, 5);
        v.set_params(Params {
            size_ms: 100.0,
            density: 80.0,
            spray: 0.5,
            position: 0.5,
            level_spray,
            ..Params::default()
        });
        v.start();
        let (l, _) = run(&mut v, &src, &mut Budget::new(256), 0, 96_000, 128);
        let tail = &l[24_000..];
        (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt()
    };
    let change = 20.0 * (rms(1.0) / rms(0.0)).log10();
    assert!(change.abs() < 1.0, "{change} dB");
}

#[test]
fn peaked_spray_keeps_most_grains_near_the_position() {
    let data = vec![0.5; 480_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let near = |spray_shape| {
        let mut v = GrainVoice::new(RATE, 3);
        v.set_params(Params {
            position: 0.5,
            spray: 1.0,
            spray_shape,
            size_ms: 50.0,
            density: 200.0,
            ..Params::default()
        });
        v.start();
        let mut b = Budget::new(256);
        let (mut close, mut all) = (0, 0);
        let mut views = [GrainView::default(); MAX_GRAINS];
        for k in 0..40 {
            run(&mut v, &src, &mut b, k * 4800, 4800, 128);
            let n = v.grains(&mut views);
            all += n;
            close += views[..n]
                .iter()
                .filter(|g| (g.position - 0.5).abs() < 0.1)
                .count();
        }
        close as f32 / all as f32
    };
    let (even, peaked) = (near(SprayShape::Even), near(SprayShape::Peaked));
    // Within a tenth of the span either side: a fifth of an even spray
    // (all of it), and |r|³ < 0.2 for 58 % of a peaked one.
    assert!((0.12..0.3).contains(&even), "even {even}");
    assert!(peaked > 0.45, "peaked {peaked}");
}

#[test]
fn regular_grains_keep_their_exact_rate_between_frames() {
    // 700 a second at 48 kHz is a grain every 68.57 frames: started on
    // whole frames each gap would round up to 69 (696 a second, 10 cents
    // flat as a tone); kept at their exact times, between frames, the
    // rate is exact.
    let data = vec![0.5; 96_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 2);
    v.set_params(Params {
        size_ms: 5.0,
        density: 700.0,
        timing: 0.0,
        ..Params::default()
    });
    v.start();
    let mut b = Budget::new(256);
    // After the running start's few, a second's grains.
    run(&mut v, &src, &mut b, 0, 4_800, 128);
    let before = v.stats().spawned;
    let (l, _) = run(&mut v, &src, &mut b, 4_800, 48_000, 128);
    let n = v.stats().spawned - before;
    assert!(n.abs_diff(700) <= 1, "{n}");
    // The cloud repeats every 48000 / 700 frames: a grain's window on a
    // steady level, so the level 7 periods on (480 frames) is the same.
    for k in 4_800..5_000 {
        assert!((l[k] - l[k + 480]).abs() < 2e-3, "frame {k}");
    }
    // Random timing still starts its grains on the frame.
    let (g, _) = gaps(
        Params {
            density: 700.0,
            timing: 0.3,
            ..Params::default()
        },
        4_800,
    );
    assert!(g.iter().all(|&x| x > 0));
}

#[test]
fn regular_timing_spaces_grains_evenly() {
    // 100 a second at 48 kHz: every 480 frames.
    let (g, _) = gaps(
        Params {
            density: 100.0,
            timing: 0.0,
            ..Params::default()
        },
        48_000,
    );
    assert!(g.len() >= 98);
    assert!(g.iter().all(|&x| x.abs_diff(480) <= 1), "{g:?}");
}

#[test]
fn random_timing_varies_the_gaps_and_keeps_the_density() {
    // Up to 0.8, so even the shortest gap (96 frames) leaves each 48-frame
    // grain its own burst.
    for timing in [0.3f32, 0.8] {
        let (g, made) = gaps(
            Params {
                density: 100.0,
                timing,
                ..Params::default()
            },
            10 * 48_000,
        );
        // Each gap is anywhere from 1 - timing to 1 + timing periods.
        let (lo, hi) = (480.0 * (1.0 - timing) - 2.0, 480.0 * (1.0 + timing) + 2.0);
        assert!(
            g.iter().all(|&x| (x as f32) >= lo && (x as f32) <= hi),
            "timing {timing}: {:?}",
            g.iter()
                .filter(|&&x| (x as f32) < lo || (x as f32) > hi)
                .collect::<Vec<_>>()
        );
        // Spread over the whole range, not bunched at one gap.
        let low = g
            .iter()
            .filter(|&&x| (x as f32) < 480.0 * (1.0 - timing / 2.0))
            .count();
        let high = g
            .iter()
            .filter(|&&x| (x as f32) > 480.0 * (1.0 + timing / 2.0))
            .count();
        assert!(
            low > g.len() / 6 && high > g.len() / 6,
            "timing {timing}: {low} low, {high} high of {}",
            g.len()
        );
        // The same density on average: 1000 grains in 10 s, within 2 %.
        // (A grain made in the last frame hasn't sounded yet.)
        assert!(made - (g.len() as u64 + 1) <= 1);
        assert!(made.abs_diff(1000) <= 20, "timing {timing}: {made} grains");
    }
}

#[test]
fn synced_grains_ignore_random_timing() {
    let sync = TempoSync {
        frames_per_beat: 24_000.0,
        grains_per_beat: Some(16.0),
        size_beats: None,
    };
    let (g, _) = gaps(
        Params {
            sync: Some(sync),
            timing: 1.0,
            ..Params::default()
        },
        30_000,
    );
    assert!(g.len() >= 18);
    assert!(g.iter().all(|&x| x == 1500), "{g:?}");
}

#[test]
fn synced_grains_land_on_the_transport_grid() {
    let data = vec![0.5; 48_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    // 120 BPM at 48 kHz: 24000 frames a beat; 16 grains a beat = every 1500 frames.
    let sync = TempoSync {
        frames_per_beat: 24_000.0,
        grains_per_beat: Some(16.0),
        size_beats: Some(1.0 / 64.0),
    };
    let mut v = GrainVoice::new(RATE, 1);
    v.set_params(Params {
        sync: Some(sync),
        ..Params::default()
    });
    v.start();
    let t0 = 1_000_100;
    let (l, _) = run(&mut v, &src, &mut Budget::new(256), t0, 30_000, 128);
    // Hann starts at 0, so each burst is audible from its second frame.
    let starts: Vec<u64> = bursts(&l).iter().map(|&i| t0 + i as u64 - 1).collect();
    assert_eq!(starts.len(), 20);
    for s in &starts {
        assert_eq!(s % 1500, 0, "grain at {s}");
    }
    // Size synced to a 64th note: 375 frames.
    let first = bursts(&l)[0];
    assert!(l[first..first + 373].iter().all(|&x| x > 0.0));
    assert_eq!(l[first + 374], 0.0);
}

#[test]
fn a_tempo_set_on_the_voice_moves_a_synced_cloud() {
    let data = vec![0.5; 96_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    // Saved at 120 BPM (24000 frames a beat at 48 kHz), played at 60.
    let sync = TempoSync {
        frames_per_beat: 24_000.0,
        grains_per_beat: Some(4.0),
        size_beats: Some(1.0 / 32.0),
    };
    let mut v = GrainVoice::new(RATE, 1);
    v.set_params(Params {
        sync: Some(sync),
        ..Params::default()
    });
    v.set_tempo(48_000.0);
    v.set_tempo(f64::NAN);
    v.set_tempo(0.5);
    v.start();
    let (l, _) = run(&mut v, &src, &mut Budget::new(256), 0, 60_000, 128);
    let starts = bursts(&l);
    assert_eq!(starts.len(), 5, "{starts:?}");
    for w in starts.windows(2) {
        assert_eq!(w[1] - w[0], 12_000, "a grain each quarter of a 60 BPM beat");
    }
    // A 32nd of a 60 BPM beat: 1500 frames.
    let first = starts[1];
    assert!(l[first..first + 1498].iter().all(|&x| x > 0.0));
    assert_eq!(l[first + 1499], 0.0);
}

#[test]
fn the_budget_caps_grains_across_voices() {
    let data = vec![0.1; 48_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut a = GrainVoice::new(RATE, 1);
    let mut b = GrainVoice::new(RATE, 2);
    let p = Params {
        size_ms: 200.0,
        density: 400.0,
        ..Params::default()
    };
    a.set_params(p);
    b.set_params(p);
    a.start();
    b.start();
    let mut budget = Budget::new(40);
    let mut l = vec![0.0; 128];
    let mut r = vec![0.0; 128];
    for _ in 0..200 {
        a.render(&src, &mut budget, 0, &mut l, &mut r);
        b.render(&src, &mut budget, 0, &mut l, &mut r);
        assert!(a.stats().active + b.stats().active <= 40);
        assert_eq!(budget.live(), a.stats().active + b.stats().active);
    }
    a.kill(&mut budget);
    assert_eq!(budget.live(), b.stats().active);
    b.stop();
    for _ in 0..100 {
        b.render(&src, &mut budget, 0, &mut l, &mut r);
    }
    assert_eq!(budget.live(), 0);
    assert!(budget.skipped > 0);
    assert_eq!(a.stats().skipped + b.stats().skipped, budget.skipped);
    // A free-running cloud that wants more grains than fit thins evenly
    // instead: it never fills its array and skips none.
    let mut c = GrainVoice::new(RATE, 3);
    c.set_params(Params {
        size_ms: 1000.0,
        density: 1000.0,
        ..Params::default()
    });
    c.start();
    run(&mut c, &src, &mut Budget::new(10_000), 0, 96_000, 128);
    assert!(c.stats().peak_active < MAX_GRAINS, "{:?}", c.stats());
    assert!(c.stats().peak_active >= 50, "{:?}", c.stats());
    assert_eq!(c.stats().skipped, 0);
    assert!(c.stats().thinned);
    // Synced grains keep the grid, so a voice on its own fills its array
    // and never exceeds it: 64 grains a beat of one-second grains.
    let mut d = GrainVoice::new(RATE, 4);
    d.set_params(Params {
        size_ms: 1000.0,
        sync: Some(TempoSync {
            frames_per_beat: 24_000.0,
            grains_per_beat: Some(64.0),
            size_beats: None,
        }),
        ..Params::default()
    });
    d.start();
    run(&mut d, &src, &mut Budget::new(10_000), 0, 48_000, 128);
    assert_eq!(d.stats().peak_active, MAX_GRAINS);
    assert!(d.stats().skipped > 0);
}

#[test]
fn a_cloud_sounds_at_once_without_a_bump() {
    // A steady source (white noise): the cloud's 10 ms levels from the
    // start, against its steady level, for short and long grains.
    let mut x = 1u32;
    let data: Vec<f32> = (0..96_000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect();
    let src = Clip::new(&data, 1, RATE).unwrap();
    for (size_ms, density) in [(200.0f32, 20.0f32), (1000.0, 10.0)] {
        let mut v = GrainVoice::new(RATE, 9);
        v.set_params(Params {
            size_ms,
            density,
            spray: 0.3,
            ..Params::default()
        });
        v.start();
        let frames = 4 * RATE as usize;
        let (l, r) = run(&mut v, &src, &mut Budget::new(1_000), 0, frames, 128);
        let level = |a: usize, b: usize| {
            let e: f32 = l[a..b].iter().chain(&r[a..b]).map(|x| x * x).sum();
            (e / (2 * (b - a)) as f32).sqrt()
        };
        let steady = level(2 * RATE as usize, frames);
        let w = RATE as usize / 100;
        let first: Vec<f32> = (0..100)
            .map(|k| level(k * w, (k + 1) * w) / steady)
            .collect();
        // Within 3 dB from the second 10 ms on (the first holds the 4 ms
        // fade-in), and never a swell or bump above it.
        assert!(first[0] > 0.5, "{size_ms} ms: {first:?}");
        assert!(
            first[1..].iter().all(|&x| x > 0.708),
            "{size_ms} ms: {first:?}"
        );
        assert!(first.iter().all(|&x| x < 1.413), "{size_ms} ms: {first:?}");
    }
}

#[test]
fn a_scanned_cloud_starts_at_its_position_without_wrapping() {
    // Noise with a silent half second at one end: a cloud scanning away
    // from that end sounds at once, its running start read from where it
    // starts rather than wrapped round to the silence.
    let mut x = 7u32;
    let noise: Vec<f32> = (0..72_000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect();
    let silence = vec![0.0f32; 24_000];
    let forward = [&noise[..], &silence[..]].concat();
    let back = [&silence[..], &noise[..]].concat();
    for (data, position, scan) in [(&forward, 0.0f32, 1.0f32), (&back, 0.999, -1.0)] {
        let src = Clip::new(data, 1, RATE).unwrap();
        let mut v = GrainVoice::new(RATE, 3);
        v.set_params(Params {
            position,
            scan,
            size_ms: 200.0,
            density: 20.0,
            ..Params::default()
        });
        v.start();
        let frames = RATE as usize;
        let (l, r) = run(&mut v, &src, &mut Budget::new(1_000), 0, frames, 128);
        let level = |a: usize, b: usize| {
            let e: f32 = l[a..b].iter().chain(&r[a..b]).map(|x| x * x).sum();
            (e / (2 * (b - a)) as f32).sqrt()
        };
        let steady = level(RATE as usize / 2, frames);
        let w = RATE as usize / 100;
        let first: Vec<f32> = (0..10)
            .map(|k| level(k * w, (k + 1) * w) / steady)
            .collect();
        assert!(first[0] > 0.5, "scan {scan}: {first:?}");
        assert!(
            first[1..].iter().all(|&x| x > 0.708),
            "scan {scan}: {first:?}"
        );
    }
}

#[test]
fn grains_stay_inside_the_region() {
    // 1.0 inside the region, 1000 outside: any read outside would show.
    let mut data = vec![1000.0f32; 20_000];
    for x in &mut data[5_000..9_000] {
        *x = 1.0;
    }
    let src = Clip::new(&data, 1, RATE).unwrap().with_range(5_000, 9_000);
    let mut v = GrainVoice::new(RATE, 5);
    // Grains far longer than the region, sprayed everywhere, pitched up and backwards.
    v.set_params(Params {
        spray: 1.0,
        size_ms: 300.0,
        density: 30.0,
        pitch_spray: 12.0,
        reverse: 0.5,
        position: 0.9,
        scan: 2.0,
        ..Params::default()
    });
    v.start();
    let (l, _) = run(&mut v, &src, &mut Budget::new(256), 0, 48_000, 128);
    assert!(v.stats().spawned > 20);
    let peak = l.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
    assert!(
        peak < 2.0 * MAX_GRAINS as f32,
        "read outside the region: {peak}"
    );
    assert!(peak > 0.1);
    // With one sparse grain at a time, each burst is a whole window: nothing cut short.
    let mut v = GrainVoice::new(RATE, 6);
    v.set_params(Params {
        spray: 1.0,
        size_ms: 20.0,
        density: 10.0,
        reverse: 0.5,
        ..Params::default()
    });
    v.start();
    let (l, _) = run(&mut v, &src, &mut Budget::new(256), 0, 48_000, 128);
    let w = WindowTable::new(Window::Hann);
    let full: f32 = (0..960).map(|k| w.at(k as f32 / 959.0)).sum();
    let got: f32 = l.iter().sum();
    let n = v.stats().spawned as f32;
    assert!(
        (got - n * full).abs() < 0.01 * n * full,
        "{got} vs {}",
        n * full
    );
}

#[test]
fn scan_moves_the_playhead_at_the_source_speed() {
    let data = vec![0.0; 48_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 1);
    v.set_params(Params {
        position: 0.1,
        scan: 1.0,
        ..Params::default()
    });
    v.start();
    run(&mut v, &src, &mut Budget::new(256), 0, 12_000, 128);
    assert!((v.playhead() - 0.35).abs() < 1e-4, "{}", v.playhead());
    v.set_params(Params {
        position: 0.1,
        scan: -0.5,
        ..Params::default()
    });
    run(&mut v, &src, &mut Budget::new(256), 0, 24_000, 128);
    assert!((v.playhead() - 0.1).abs() < 1e-4, "{}", v.playhead());
    // It wraps round the span.
    v.set_params(Params {
        position: 0.1,
        scan: -1.0,
        ..Params::default()
    });
    run(&mut v, &src, &mut Budget::new(256), 0, 9_600, 128);
    assert!((v.playhead() - 0.9).abs() < 1e-4, "{}", v.playhead());
}

#[test]
fn a_stretch_with_its_sources_tempo_keeps_time_with_the_transport() {
    let data = vec![0.0; 48_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let p = Params {
        position: 0.1,
        scan: 1.0,
        scan_tempo: Some(100.0),
        ..Params::default()
    };
    // No tempo set: the scan as it is.
    let mut v = GrainVoice::new(RATE, 1);
    v.set_params(p);
    v.start();
    run(&mut v, &src, &mut Budget::new(256), 0, 12_000, 128);
    assert!((v.playhead() - 0.35).abs() < 1e-4, "{}", v.playhead());
    // At 120 BPM a sound played at 100 moves 1.2 times as fast, and at 50
    // half as fast.
    for (bpm, moved) in [(120.0, 0.3), (50.0, 0.125)] {
        let mut v = GrainVoice::new(RATE, 1);
        v.set_params(p);
        v.set_tempo(60.0 * f64::from(RATE) / bpm);
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 12_000, 128);
        assert!(
            (v.playhead() - (0.1 + moved)).abs() < 1e-4,
            "{bpm}: {}",
            v.playhead()
        );
    }
}

#[test]
fn stop_lets_grains_finish_then_goes_quiet() {
    let data = vec![0.5; 48_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 1);
    v.set_params(Params {
        size_ms: 50.0,
        density: 100.0,
        ..Params::default()
    });
    v.start();
    let mut b = Budget::new(256);
    run(&mut v, &src, &mut b, 0, 4800, 128);
    let playing = v.stats().active;
    assert!(playing >= 4);
    v.stop();
    let (l, _) = run(&mut v, &src, &mut b, 0, 4800, 128);
    assert!(l[0] > 0.0, "grains keep playing after stop");
    assert!(!v.is_active());
    assert!(l[2400..].iter().all(|&x| x == 0.0));
    let mut views = [GrainView::default(); MAX_GRAINS];
    assert_eq!(v.grains(&mut views), 0);
}

#[test]
fn the_ui_can_see_the_cloud() {
    let data = vec![0.5; 48_000];
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 1);
    v.set_params(Params {
        position: 0.6,
        size_ms: 100.0,
        density: 50.0,
        timing: 0.0,
        ..Params::default()
    });
    v.start();
    run(&mut v, &src, &mut Budget::new(256), 0, 4800, 128);
    let mut views = [GrainView::default(); MAX_GRAINS];
    let n = v.grains(&mut views);
    assert_eq!(n, v.stats().active);
    assert!(n >= 4);
    for g in &views[..n] {
        assert!((0.6..=0.7).contains(&g.position), "{g:?}");
        assert!(g.level > 0.0 && !g.reverse);
    }
}

#[test]
fn scale_quantise_picks_the_nearest_allowed_note() {
    let major = 0b1010_1011_0101;
    assert_eq!(quantise(1.0, major), 0.0); // tie goes down
    assert_eq!(quantise(1.4, major), 2.0);
    assert_eq!(quantise(6.2, major), 7.0);
    assert_eq!(quantise(5.8, major), 5.0);
    assert_eq!(quantise(-1.2, major), -1.0); // B below
    assert_eq!(quantise(13.0, major), 12.0);
    assert_eq!(quantise(3.3, 0), 3.3);
    assert_eq!(quantise(4.0, 1), 0.0); // octaves only
    assert_eq!(quantise(7.0, 1), 12.0);
}

#[test]
fn live_buffer_keeps_the_recent_past_and_freezes() {
    let mut lb = LiveBuffer::new(2, RATE, 1000).unwrap();
    assert_eq!(lb.span(), (0, 0));
    let frames: Vec<f32> = (0..1500).flat_map(|i| [i as f32, -(i as f32)]).collect();
    lb.write(&frames[..600]); // 300 frames
    assert_eq!(lb.span(), (0, 300));
    lb.write(&frames[600..]); // 1500 frames in total
    assert_eq!(lb.written(), 1500);
    // 1000 held (500..1500), the oldest 250 reserved while writing.
    assert_eq!(lb.span(), (750, 1500));
    assert_eq!(lb.sample(0, 499), 0.0);
    assert_eq!(lb.sample(0, 500), 500.0);
    assert_eq!(lb.sample(1, 1499), -1499.0);
    assert_eq!(lb.sample(0, 1500), 0.0);
    lb.set_frozen(true);
    assert_eq!(lb.span(), (500, 1500));
    lb.write(&[9.0, 9.0]);
    lb.write_planar(&[9.0], &[9.0]);
    assert_eq!(lb.written(), 1500);
    assert_eq!(lb.sample(0, 1000), 1000.0);
    lb.set_frozen(false);
    lb.write_planar(&[7.0, 8.0], &[-7.0, -8.0]);
    assert_eq!((lb.sample(0, 1500), lb.sample(1, 1501)), (7.0, -8.0));
    // Mono stores the average of planar input.
    let mut m = LiveBuffer::new(1, RATE, 10).unwrap();
    m.write_planar(&[1.0], &[0.0]);
    assert_eq!(m.sample(5, 0), 0.5);
}

#[test]
fn live_buffer_finds_every_held_frame_after_wrapping_and_clearing() {
    // Each frame holds its own number (left) and its negative (right; mono
    // gets the number on both sides, so its average is the number too), so
    // a read from the wrong place shows. Writes come in uneven chunks, both
    // interleaved and planar, wrap many times, then start over after clear.
    for (channels, capacity) in [(1, 1), (2, 7), (1, 64), (2, 1000)] {
        let mut lb = LiveBuffer::new(channels, RATE, capacity).unwrap();
        for round in 0..2 {
            let mut written = 0i64;
            for chunk in [1usize, 5, 13, 128, 333, 999] {
                let left: Vec<f32> = (0..chunk).map(|i| (written + i as i64) as f32).collect();
                let right: Vec<f32> = if channels == 2 {
                    left.iter().map(|x| -x).collect()
                } else {
                    left.clone()
                };
                if chunk % 2 == 1 {
                    lb.write_planar(&left, &right);
                } else if channels == 2 {
                    lb.write(
                        &left
                            .iter()
                            .zip(&right)
                            .flat_map(|(l, r)| [*l, *r])
                            .collect::<Vec<f32>>(),
                    );
                } else {
                    lb.write(&left);
                }
                written += chunk as i64;
                let (from, to) = ((written - capacity as i64).max(0), written);
                assert_eq!(lb.written(), written as u64);
                assert_eq!(
                    lb.sample(0, from - 1),
                    0.0,
                    "{channels} ch, {capacity} frames: frame {} is gone",
                    from - 1
                );
                for f in from..to {
                    assert_eq!(
                        lb.sample(0, f),
                        f as f32,
                        "{channels} ch, {capacity} frames, round {round}: frame {f}"
                    );
                    assert_eq!(
                        lb.sample(1, f),
                        if channels == 2 { -(f as f32) } else { f as f32 }
                    );
                }
                // A read between frames interpolates the four around it.
                let (lo, hi) = lb.span();
                for f in lo + 1..hi - 2 {
                    let w = |k: i64| lb.sample(0, k);
                    assert_eq!(
                        lb.read(f, 0.25)[0],
                        hermite(w(f - 1), w(f), w(f + 1), w(f + 2), 0.25),
                        "frame {f}"
                    );
                }
            }
            lb.clear();
            assert_eq!((lb.written(), lb.span()), (0, (0, 0)));
        }
    }
}

#[test]
fn granular_effect_on_a_live_signal_survives_freeze() {
    // A 440 Hz sine arrives in periods; the effect reads it back as grains.
    let mut lb = LiveBuffer::new(1, RATE, RATE as usize * 4).unwrap();
    let mut v = GrainVoice::new(RATE, 11);
    v.set_params(Params {
        position: 0.8,
        spray: 0.3,
        size_ms: 60.0,
        density: 40.0,
        ..Params::default()
    });
    v.start();
    let mut budget = Budget::new(256);
    let mut out = vec![0.0f32; 128];
    let mut out_r = vec![0.0f32; 128];
    let mut t = 0u64;
    let mut energy = [0.0f64; 3];
    for period in 0..1500 {
        let sig: Vec<f32> = (0..128)
            .map(|k| ((t + k) as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin())
            .collect();
        let phase = match period {
            0..=499 => 0,
            500..=999 => 1,
            _ => 2,
        };
        if period == 500 {
            lb.set_frozen(true);
        }
        if period == 1000 {
            lb.set_frozen(false);
        }
        // Silence the input while frozen: the effect must keep sounding anyway.
        if phase == 1 {
            lb.write(&vec![0.0; 128]);
        } else {
            lb.write(&sig);
        }
        out.fill(0.0);
        out_r.fill(0.0);
        v.render(&lb, &mut budget, t, &mut out, &mut out_r);
        if period % 500 > 100 {
            energy[phase] += out.iter().map(|&x| f64::from(x * x)).sum::<f64>();
        }
        t += 128;
    }
    assert!(energy[0] > 1.0, "{energy:?}");
    // Frozen: the input is silent but the cloud plays what was held.
    assert!(energy[1] > 0.5 * energy[0], "{energy:?}");
    // Unfrozen, the buffer fills with live sine again.
    assert!(energy[2] > 0.5 * energy[0], "{energy:?}");
    assert!(out.iter().all(|x| x.abs() < 4.0));
}

/// A source that reads 0.25 plainly and 1.0 when a grain is aimed clean
/// (faster than 1.5 times its rate), and checks the aim comes back.
struct Aimed;

impl GrainSource for Aimed {
    fn rate(&self) -> u32 {
        RATE
    }
    fn channels(&self) -> usize {
        1
    }
    fn span(&self) -> (i64, i64) {
        (0, 96_000)
    }
    fn sample(&self, _ch: usize, _frame: i64) -> f32 {
        0.25
    }
    fn aim(&self, speed: f64) -> Aim {
        Aim {
            clean: speed > 1.5,
            octave: 1,
            step: 7,
            taps: 9,
        }
    }
    fn read_aimed(&self, pos: f64, aim: Aim) -> [f32; 2] {
        assert!((0.0..96_000.0).contains(&pos));
        assert_eq!((aim.clean, aim.octave, aim.step, aim.taps), (true, 1, 7, 9));
        [1.0; 2]
    }
}

#[test]
fn a_source_reads_each_grain_as_it_aimed_it() {
    // One grain at a time (overlap under 1, so the level is the read's).
    let peak = |pitch: f32| {
        let mut v = GrainVoice::new(RATE, 1);
        v.set_params(Params {
            size_ms: 20.0,
            density: 10.0,
            pitch,
            timing: 0.0,
            ..Params::default()
        });
        v.start();
        let (l, _) = run(&mut v, &Aimed, &mut Budget::new(64), 0, 9_600, 128);
        l.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    };
    assert!((peak(0.0) - 0.25).abs() < 0.01, "{}", peak(0.0));
    assert!((peak(12.0) - 1.0).abs() < 0.01, "{}", peak(12.0));
    // Pitched down the plain read again.
    assert!((peak(-12.0) - 0.25).abs() < 0.01, "{}", peak(-12.0));
}

/// Silence with 50 ms of a steady 0.5 from each of `hits`.
fn steps(frames: usize, hits: &[u64]) -> Vec<f32> {
    let mut x = vec![0.0f32; frames];
    for &h in hits {
        let h = h as usize;
        x[h..(h + 2_400).min(frames)].fill(0.5);
    }
    x
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, &b| a.max(b.abs()))
}

#[test]
fn a_stretch_plays_each_hit_once_at_its_time() {
    let hits = [12_000u64, 36_000];
    let data = steps(96_000, &hits);
    // Half speed, as the Stretch mode sets it, from the start.
    let p = Params {
        position: 0.0,
        scan: 0.5,
        size_ms: 90.0,
        density: 45.0,
        timing: 0.0,
        ..Params::default()
    };
    let play = |with: &[u64], block: usize| {
        let src = Clip::new(&data, 1, RATE).unwrap().with_hits(with);
        let mut v = GrainVoice::new(RATE, 3);
        v.set_params(p);
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 80_000, block).0
    };
    let out = play(&hits, 128);
    for &h in &hits {
        let at = 2 * h as usize;
        // Nothing of it before its time: the grains reading ahead stop
        // short of it.
        let before = peak(&out[at - 2_400..at]);
        assert!(before < 0.02, "{h}: {before} before");
        // Then the whole step at once, from the grain on the hit.
        let first = peak(&out[at..at + 2]);
        assert!(first > 0.45, "{h}: {first} at once");
    }
    // Without its hits the slowed stretch plays each step early, from
    // every grain that reads ahead.
    let plain = play(&[], 128);
    assert!(peak(&plain[24_000 - 2_400..24_000]) > 0.2);
    // However the audio is cut into periods.
    let other = play(&hits, 37);
    let d = out
        .iter()
        .zip(&other)
        .fold(0.0f32, |a, (x, y)| a.max((x - y).abs()));
    assert!(d < 1e-4, "{d}");
}

#[test]
fn a_sped_up_stretch_starts_each_hit_on_time() {
    let hits = [24_000u64, 48_000, 72_000];
    let data = steps(96_000, &hits);
    let p = Params {
        position: 0.0,
        scan: 2.0,
        size_ms: 90.0,
        density: 45.0,
        timing: 0.0,
        ..Params::default()
    };
    let play = |with: &[u64]| {
        let src = Clip::new(&data, 1, RATE).unwrap().with_hits(with);
        let mut v = GrainVoice::new(RATE, 3);
        v.set_params(p);
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 40_000, 128).0
    };
    let out = play(&hits);
    let plain = play(&[]);
    for &h in &hits {
        let at = h as usize / 2;
        assert!(peak(&out[at - 2_400..at]) < 0.02);
        assert!(peak(&out[at..at + 2]) > 0.45, "{h}");
        // Without hits, the grains reach it one by one, late.
        assert!(peak(&plain[at..at + 2]) < 0.3, "{h}");
    }
}

#[test]
fn hits_need_a_forward_scan() {
    let hits = [12_000u64, 36_000];
    let data = steps(96_000, &hits);
    for scan in [0.0, -0.5] {
        let p = Params {
            position: 0.5,
            scan,
            size_ms: 90.0,
            density: 45.0,
            ..Params::default()
        };
        let play = |with: &[u64]| {
            let src = Clip::new(&data, 1, RATE).unwrap().with_hits(with);
            let mut v = GrainVoice::new(RATE, 3);
            v.set_params(p);
            v.start();
            run(&mut v, &src, &mut Budget::new(256), 0, 48_000, 128).0
        };
        assert_eq!(play(&hits), play(&[]), "scan {scan}");
    }
}

#[test]
fn many_hits_close_together_still_play() {
    // A hit every 40 frames of a short sound, scanned 32 times as fast as
    // it plays (4 at 8 times its tempo), wrapping round again and again.
    let data: Vec<f32> = (0..4_000).map(|i| ((i % 40) as f32 / 40.0) - 0.5).collect();
    let hits: Vec<u64> = (0..100).map(|i| i * 40).collect();
    let src = Clip::new(&data, 1, RATE).unwrap().with_hits(&hits);
    let mut v = GrainVoice::new(RATE, 9);
    v.set_params(Params {
        scan: 4.0,
        scan_tempo: Some(30.0),
        size_ms: 20.0,
        density: 200.0,
        ..Params::default()
    });
    v.set_tempo(60.0 * f64::from(RATE) / 240.0);
    v.start();
    let (l, _) = run(&mut v, &src, &mut Budget::new(256), 0, 24_000, 128);
    assert!(l.iter().all(|x| x.is_finite()));
    assert!(v.stats().spawned > 100);
}

fn white(frames: usize) -> Vec<f32> {
    let mut x = 11u32;
    (0..frames)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect()
}

/// The share of a signal's power in its first difference: about 2 for
/// white noise, near 0 for a dark one.
fn brightness(x: &[f32]) -> f32 {
    let p: f32 = x.iter().map(|v| v * v).sum();
    let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    d / p.max(1e-20)
}

fn filtered(kind: FilterKind, cutoff_hz: f32, resonance: f32, spray: f32) -> GrainFilter {
    GrainFilter {
        kind,
        cutoff_hz,
        resonance,
        spray,
    }
}

#[test]
fn a_filtered_grain_starts_and_ends_at_zero() {
    let data = white(48_000);
    let src = Clip::new(&data, 1, RATE).unwrap();
    for kind in [FilterKind::Low, FilterKind::Band, FilterKind::High] {
        let mut v = GrainVoice::new(RATE, 1);
        v.set_params(Params {
            position: 0.25,
            size_ms: 10.0,
            density: 1.0,
            filter: filtered(kind, 800.0, 1.0, 0.0),
            ..Params::default()
        });
        v.start();
        let (l, _) = run(&mut v, &src, &mut Budget::new(256), 0, 2000, 128);
        assert_eq!(v.stats().spawned, 1);
        // The filter starts from silence under the window's fade-in, and
        // the grain still ends at zero.
        assert_eq!(l[0], 0.0, "{kind:?}");
        assert!(l[1..479].iter().any(|&x| x != 0.0), "{kind:?}");
        assert!(l[479].abs() < 1e-3, "{kind:?}: {}", l[479]);
        assert!(l[480..].iter().all(|&x| x == 0.0), "{kind:?}");
    }
}

#[test]
fn each_pass_colours_the_cloud_and_off_plays_as_before() {
    let data = white(96_000);
    let src = Clip::new(&data, 1, RATE).unwrap();
    let base = Params {
        spray: 0.5,
        size_ms: 60.0,
        density: 80.0,
        ..Params::default()
    };
    let render = |filter| {
        let mut v = GrainVoice::new(RATE, 7);
        v.set_params(Params { filter, ..base });
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 48_000, 128).0
    };
    let dry = render(GrainFilter::default());
    let bright = brightness(&dry[4_800..]);
    assert!(bright > 1.5, "{bright}");
    let low = brightness(&render(filtered(FilterKind::Low, 500.0, 0.0, 0.0))[4_800..]);
    let band = brightness(&render(filtered(FilterKind::Band, 2_000.0, 0.5, 0.0))[4_800..]);
    let high = brightness(&render(filtered(FilterKind::High, 8_000.0, 0.0, 0.0))[4_800..]);
    assert!(low < 0.05, "{low}");
    assert!(band > low * 4.0 && band < bright * 0.5, "{band}");
    assert!(high > bright * 1.3, "{high} against {bright}");
    // A filter that is off changes nothing, whatever its other settings.
    let off = render(filtered(FilterKind::Off, 300.0, 1.0, 1.0));
    assert!(dry
        .iter()
        .zip(&off)
        .all(|(a, b)| a.to_bits() == b.to_bits()));
    // Full resonance on a loud source stays bounded.
    let loud: Vec<f32> = data.iter().map(|x| x * 4.0).collect();
    let src = Clip::new(&loud, 1, RATE).unwrap();
    for kind in [FilterKind::Low, FilterKind::Band, FilterKind::High] {
        let mut v = GrainVoice::new(RATE, 7);
        v.set_params(Params {
            filter: filtered(kind, 20_000.0, 1.0, 1.0),
            ..base
        });
        v.start();
        let (l, r) = run(&mut v, &src, &mut Budget::new(256), 0, 24_000, 128);
        assert!(
            l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 200.0),
            "{kind:?}"
        );
    }
}

/// Each separate grain's zero crossings a millisecond: a band pass's
/// centre frequency, near enough.
fn crossings(x: &[f32], size: usize) -> Vec<f32> {
    bursts(x)
        .into_iter()
        .filter(|&s| s + size <= x.len())
        .map(|s| {
            let g = &x[s + size / 8..s + size * 7 / 8];
            let n = g
                .windows(2)
                .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
                .count();
            n as f32 / (g.len() as f32 / 48.0)
        })
        .collect()
}

#[test]
fn filter_spray_gives_each_grain_its_own_cutoff_and_nothing_else_changes() {
    let data = white(96_000);
    let src = Clip::new(&data, 1, RATE).unwrap();
    let base = Params {
        position: 0.2,
        spray: 0.5,
        size_ms: 50.0,
        density: 5.0,
        timing: 0.0,
        pitch_spray: 3.0,
        spread: 1.0,
        ..Params::default()
    };
    let render = |spray| {
        let mut v = GrainVoice::new(RATE, 3);
        v.set_params(Params {
            filter: filtered(FilterKind::Band, 1_000.0, 1.0, spray),
            ..base
        });
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 96_000, 128).0
    };
    let size = 2_400;
    let still = crossings(&render(0.0), size);
    let sprayed = crossings(&render(1.0), size);
    assert!(
        still.len() >= 9 && sprayed.len() == still.len(),
        "{} {}",
        still.len(),
        sprayed.len()
    );
    let spread = |c: &[f32]| {
        let lo = c.iter().cloned().fold(f32::INFINITY, f32::min);
        let hi = c.iter().cloned().fold(0.0, f32::max);
        hi / lo
    };
    // Unsprayed, every grain rings near the cutoff (2 crossings a cycle,
    // a little more from the noise its skirts let through).
    assert!(spread(&still) < 1.7, "{still:?}");
    assert!(still.iter().all(|&c| (1.8..3.6).contains(&c)), "{still:?}");
    // Sprayed, they land octaves apart.
    assert!(spread(&sprayed) > 6.0, "{sprayed:?}");
    // The filter draws from its own stream: the grains read, pan and
    // pitch as they would without it.
    let views = |filter| {
        let mut v = GrainVoice::new(RATE, 3);
        v.set_params(Params {
            density: 120.0,
            filter,
            ..base
        });
        v.start();
        run(&mut v, &src, &mut Budget::new(256), 0, 12_000, 128);
        let mut out = [GrainView::default(); MAX_GRAINS];
        let n = v.grains(&mut out);
        (out[..n].to_vec(), v.stats().spawned)
    };
    let (a, na) = views(GrainFilter::default());
    let (b, nb) = views(filtered(FilterKind::Low, 700.0, 0.3, 1.0));
    assert_eq!(na, nb);
    assert!(a.len() > 3);
    assert_eq!(
        a.iter().map(|g| g.position.to_bits()).collect::<Vec<_>>(),
        b.iter().map(|g| g.position.to_bits()).collect::<Vec<_>>()
    );
}

/// Two voices alike but for the Shape set at frame `at` (`a` and `b`),
/// over `src`: grains already playing keep the window they started with,
/// so for the first frames after `at` only new grains, still near the
/// start of their windows, tell the two apart.
fn shape_split<S: GrainSource>(src: &S, p: Params, at: usize, a: f32, b: f32) -> f32 {
    let play = |shape: f32| {
        let mut v = GrainVoice::new(RATE, 9);
        v.set_params(p);
        v.start();
        let mut budget = Budget::new(256);
        let (before, _) = run(&mut v, src, &mut budget, 0, at, 128);
        v.set_params(Params {
            window: Window::Shape { shape },
            ..p
        });
        let (after, _) = run(&mut v, src, &mut budget, at as u64, 32, 32);
        (before, after)
    };
    let ((x0, x), (y0, y)) = (play(a), play(b));
    assert_eq!(x0, y0);
    x.iter()
        .zip(&y)
        .fold(0.0f32, |m, (p, q)| m.max((p - q).abs()))
}

/// A low tone, so a cloud's output moves smoothly frame to frame.
fn tone(frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| 0.5 * (i as f32 * 2.0 * std::f32::consts::PI * 110.0 / RATE as f32).sin())
        .collect()
}

/// The largest step between neighbouring frames.
fn largest_step(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn a_new_shape_reaches_new_grains_only_with_no_step() {
    let data = tone(480_000);
    let src = Clip::new(&data, 1, RATE).unwrap();
    // 4 s grains, about 40 at once.
    let p = Params {
        position: 0.5,
        spray: 0.5,
        size_ms: 4_000.0,
        density: 10.0,
        spread: 1.0,
        window: Window::Shape { shape: 0.6 },
        ..Params::default()
    };
    // Square against pluck from frame 48,000: the grains playing hear
    // neither.
    let d = shape_split(&src, p, 48_000, 0.0, 1.0);
    assert!(d < 0.01, "{d}");

    // Shape swept back and forth over two seconds, a new value each
    // period: far more shapes than tables, so some wait; never a step.
    let mut v = GrainVoice::new(RATE, 9);
    v.set_params(p);
    v.start();
    let mut budget = Budget::new(256);
    let (steady, _) = run(&mut v, &src, &mut budget, 0, 48_000, 128);
    let calm = largest_step(&steady[24_000..]);
    let mut out = steady[47_000..].to_vec();
    for k in 0..750u32 {
        let t = (k % 250) as f32 / 250.0;
        let shape = if (k / 250) % 2 == 0 { t } else { 1.0 - t };
        v.set_params(Params {
            window: Window::Shape { shape },
            ..p
        });
        let at = 48_000 + u64::from(k) * 128;
        out.extend(run(&mut v, &src, &mut budget, at, 128, 128).0);
    }
    let swept = largest_step(&out);
    assert!(swept < calm * 1.5, "{swept} against {calm}");
    assert!(v.stats().window_waits > 0, "every table was in use");
}

#[test]
fn grains_fading_under_a_hit_keep_their_window() {
    // A tone with hits marked in it, read forward at its own speed, so
    // each hit starts a grain and the cloud, still sounding, fades out
    // under it.
    let hits = [24_000u64, 72_000];
    let data = tone(240_000);
    let src = Clip::new(&data, 1, RATE).unwrap().with_hits(&hits);
    // Grains reading forward end at the next hit; ones reading backward
    // play through it, fading out under it.
    let p = Params {
        position: 0.0,
        scan: 1.0,
        size_ms: 400.0,
        density: 40.0,
        timing: 0.0,
        reverse: 1.0,
        window: Window::Shape { shape: 0.6 },
        ..Params::default()
    };
    // 1 ms after the hit at 24,000: the old grains are still fading.
    let d = shape_split(&src, p, 24_048, 0.0, 1.0);
    assert!(d < 0.01, "{d}");
}

#[test]
fn a_sound_too_short_to_read_stops_and_a_filling_buffer_waits() {
    // Six frames: no grain could ever read it, so the voice ends at once
    // (it used to keep trying for as long as the pad was held).
    let data = vec![0.5f32; 6];
    let src = Clip::new(&data, 1, RATE).unwrap();
    const { assert!(MIN_SPAN > 6) };
    let mut v = GrainVoice::new(RATE, 3);
    v.set_params(Params::default());
    v.start();
    let mut budget = Budget::new(256);
    let (l, _) = run(&mut v, &src, &mut budget, 0, 1_280, 128);
    assert!(!v.is_active(), "the voice ends");
    assert!(l.iter().all(|&x| x == 0.0));
    assert_eq!(v.stats().skipped, 0);

    // A live buffer starts empty and fills: the voice waits, then plays.
    let mut buf = LiveBuffer::new(1, RATE, 48_000).unwrap();
    let mut v = GrainVoice::new(RATE, 3);
    v.set_params(Params {
        size_ms: 20.0,
        density: 100.0,
        ..Params::default()
    });
    v.start();
    run(&mut v, &buf, &mut budget, 0, 1_280, 128);
    assert!(v.is_active(), "it waits for audio");
    assert_eq!(v.stats().spawned, 0);
    buf.write(&vec![0.5f32; 24_000]);
    let (l, _) = run(&mut v, &buf, &mut budget, 1_280, 4_800, 128);
    assert!(v.stats().spawned > 0);
    assert!(l.iter().any(|&x| x != 0.0));
}

/// The grains a still cloud of `p` has after a second over `data`, as
/// positions 0 to 1 across the sound.
fn grain_places(data: &[f32], p: Params) -> Vec<GrainView> {
    let src = Clip::new(data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 11);
    v.set_params(p);
    v.start();
    run(&mut v, &src, &mut Budget::new(256), 0, 48_000, 128);
    let mut out = [GrainView::default(); MAX_GRAINS];
    let n = v.grains(&mut out);
    assert!(n > 4, "{n} grains");
    out[..n].to_vec()
}

#[test]
fn a_still_cloud_at_the_far_right_plays_the_end_of_the_sound() {
    let data = vec![0.5f32; 96_000];
    // 50 ms grains are 2,400 frames of the 96,000: 2.5 % of the sound,
    // twice that an octave up.
    let far = Params {
        position: 1.0,
        size_ms: 50.0,
        density: 200.0,
        ..Params::default()
    };
    for (pitch, reverse, reach) in [
        (0.0, 0.0, 0.026),
        (12.0, 0.0, 0.051),
        (0.0, 1.0, 0.026),
        (12.0, 1.0, 0.051),
    ] {
        let p = Params {
            pitch,
            reverse,
            ..far
        };
        for g in grain_places(&data, p) {
            assert_eq!(g.reverse, reverse > 0.0);
            assert!(
                g.position >= 1.0 - reach && g.position <= 1.0,
                "pitch {pitch} reverse {reverse}: a grain at {}",
                g.position
            );
        }
    }
    // The playhead is at the far right too.
    let src = Clip::new(&data, 1, RATE).unwrap();
    let mut v = GrainVoice::new(RATE, 11);
    v.set_params(far);
    v.start();
    run(&mut v, &src, &mut Budget::new(256), 0, 1_280, 128);
    assert_eq!(v.playhead(), 1.0);

    // Spray past the end turns back from it rather than reading the
    // sound's start.
    let sprayed = Params { spray: 0.5, ..far };
    let places = grain_places(&data, sprayed);
    assert!(places.iter().all(|g| g.position >= 0.7), "{places:?}");
    assert!(
        places.iter().any(|g| g.position < 0.9),
        "the spray spreads them"
    );

    // A scanning cloud still goes round: from the far right on to the start.
    let mut v = GrainVoice::new(RATE, 11);
    v.set_params(Params { scan: 1.0, ..far });
    v.start();
    run(&mut v, &src, &mut Budget::new(256), 0, 9_600, 128);
    let at = v.playhead();
    assert!(at > 0.05 && at < 0.15, "{at}");
}
