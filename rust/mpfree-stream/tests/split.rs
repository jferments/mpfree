//! A cursor's read split at its seam (sampler plan step 22b): the sound
//! thread gathers a period's frames ([`Cursor::gather`]) and another
//! thread reads them ([`Cursor::read_ahead`], [`Cursor::move_on`]) at
//! speeds that may change within the period. It plays what
//! [`Cursor::play`] plays, passes only frames it gathered, and counts a
//! missing frame once a read passes it.

use mpfree_stream::coord::Plan;
use mpfree_stream::cursor::{Cursor, Read, PASS};
use mpfree_stream::player::{Config, DECLICK};
use mpfree_stream::testkit::{folder, played, wav, Rig, Store};

fn small() -> Config {
    Config {
        slots: 64,
        ..Config::default()
    }
}

/// A rig with one marked float file of `frames` frames open as source 0.
fn rig_with(name: &str, frames: u64, marker: u32) -> Rig {
    let path = folder("split").join(format!("{name}.wav"));
    wav(&path, Store::Float, 2, frames, marker);
    let mut rig = Rig::new(small(), Plan::default());
    rig.c.new_project();
    rig.c.open(0, &path).expect("opens");
    rig
}

/// One period of `n` frames: `a` plays as the audio tracks play it, `b`
/// is gathered for `top` and read in chunks of 16 frames at
/// `speed(chunk)`. Gives b's output and the frames b's reads found
/// missing.
fn period(
    rig: &mut Rig,
    a: Option<(&mut Cursor, &mut [f32])>,
    b: &mut Cursor,
    out: &mut [f32],
    top: f64,
    speed: impl Fn(usize) -> f64,
) -> u64 {
    let n = out.len() / 2;
    rig.p.begin();
    if let Some((a, aout)) = a {
        a.play(&mut rig.p, aout);
    }
    let mut missed = 0;
    let mut part0 = 0;
    while part0 < n {
        let part = (n - part0).min(PASS);
        b.gather(&mut rig.p, part, top);
        let mut done = 0;
        while done < part {
            let m = (part - done).min(16);
            let s = speed((part0 + done) / 16);
            let at = (part0 + done) * 2;
            b.read_ahead(s, &mut out[at..at + m * 2]);
            missed += b.move_on(m, s);
            done += m;
        }
        part0 += part;
    }
    rig.p.count_missed(b.take_missed());
    rig.p.end(n as u32);
    rig.c.step();
    missed
}

/// Warm both cursors where they are (the rig's own warm, which puts them
/// back).
fn warm(rig: &mut Rig, ks: &mut [&mut Cursor]) {
    rig.warm(ks, 400);
}

#[test]
fn a_read_split_at_its_seam_plays_what_play_plays() {
    // Speeds a binary fraction, so both ways add up the same place.
    for (read, speed, looping) in [
        (Read::Sinc8, 1.0, None),
        (Read::Sinc8, 1.5, Some((7_000u64, 9_500u64))),
        (Read::Near, 0.75, Some((7_000, 7_300))),
        (Read::Near, 1.0, Some((7_000, 9_500))),
        (Read::Sinc16, 2.0, None),
        (Read::Sinc8, 0.5, None),
    ] {
        let mut rig = rig_with("same", 80_000, 3);
        let (mut a, mut b) = (Cursor::new(0, 0), Cursor::new(0, 1));
        for k in [&mut a, &mut b] {
            k.seek(5_000);
            k.set_read(read);
            k.set_speed(speed);
            k.set_loop(looping);
            k.set_end(Some(70_000));
        }
        warm(&mut rig, &mut [&mut a, &mut b]);
        for round in 0..60 {
            // Periods of all sizes, one past a pass.
            let n = [256usize, 1, 333, 1024, 1500, 64][round % 6];
            let (mut ao, mut bo) = (vec![0.0f32; n * 2], vec![0.0f32; n * 2]);
            let missed = period(
                &mut rig,
                Some((&mut a, &mut ao)),
                &mut b,
                &mut bo,
                2.0,
                |_| speed,
            );
            assert_eq!(missed, 0, "{read:?} at {speed}: warmed");
            assert_eq!(ao, bo, "{read:?} at {speed}, round {round}");
            assert_eq!(a.position(), b.position(), "{read:?} at {speed}");
        }
    }
}

#[test]
fn a_speed_that_moves_within_a_period_lands_on_its_frames() {
    let frames = 60_000u64;
    let mut rig = rig_with("moving", frames, 5);
    let at = |f: u64| [played(5, f, 0), played(5, f, 1)];
    let mut k = Cursor::new(0, 0);
    k.seek(1_000);
    warm(&mut rig, &mut [&mut k]);
    // Chunks at 1, 2 and a half in turn, under a top of 2: each chunk
    // starts on a whole frame (16 frames at these speeds move whole
    // frames), where the read gives the frame's own sample at 1 and a
    // half, and within half a frame's step at 2 (the band-limited read).
    let speeds = [1.0, 2.0, 0.5];
    let tol = 0.5 / 8_388_608.0;
    let mut place = 1_000u64;
    for _ in 0..40 {
        let mut out = vec![0.0f32; 256 * 2];
        let missed = period(&mut rig, None, &mut k, &mut out, 2.0, |c| speeds[c % 3]);
        assert_eq!(missed, 0);
        for c in 0..16 {
            let s = speeds[c % 3];
            for j in 0..16 {
                let x = j as f64 * s;
                if x.fract() != 0.0 {
                    continue;
                }
                let want = at(place + x as u64);
                let got = [out[(c * 16 + j) * 2], out[(c * 16 + j) * 2 + 1]];
                assert!(
                    (got[0] - want[0]).abs() <= tol && (got[1] - want[1]).abs() <= tol,
                    "frame {}: {got:?}, not {want:?}",
                    place + x as u64
                );
            }
            place += (16.0 * s) as u64;
        }
        assert_eq!(k.frame(), place);
    }
}

#[test]
fn a_missing_frame_is_silent_faded_and_counted_once_passed() {
    let frames = 80_000u64;
    let mut rig = rig_with("cold", frames, 4);
    let at = |f: u64| [played(4, f, 0), played(4, f, 1)];
    let mut k = Cursor::new(0, 0);
    // Gathered for four times the speed it reads at: the frames gathered
    // but never passed are never counted.
    let (mut missed, mut silent) = (0, 0);
    // Each output frame: Some(true) whole, Some(false) faded, None silent.
    let mut heard: Vec<Option<bool>> = Vec::new();
    for round in 0..200u64 {
        let mut out = vec![0.0f32; 512];
        missed += period(&mut rig, None, &mut k, &mut out, 4.0, |_| 1.0);
        for j in 0..256u64 {
            let f = round * 256 + j;
            let got = [out[j as usize * 2], out[j as usize * 2 + 1]];
            if got == [0.0, 0.0] {
                silent += 1;
                heard.push(None);
            } else {
                // Its own sample, or faded towards a gap: never another
                // frame's.
                let want = at(f);
                let g = got[1] / want[1];
                assert!(
                    got == want || (g > 0.0 && g < 1.0 && (got[0] - want[0] * g).abs() < 1e-6),
                    "frame {f}: {got:?}, not {want:?}"
                );
                heard.push(Some(got == want));
            }
        }
    }
    assert!(missed > 0, "the start can't be ready at once");
    assert_eq!(missed, silent, "each silent frame is counted, once");
    assert_eq!(rig.p.stats().missed, missed);
    // A frame faded, not played whole, lies within the declick of a gap.
    let mut faded = 0;
    for i in 0..heard.len() {
        if heard[i] == Some(false) {
            faded += 1;
            let (lo, hi) = (
                i.saturating_sub(DECLICK),
                (i + DECLICK + 1).min(heard.len()),
            );
            assert!(
                heard[lo..hi].contains(&None),
                "frame {i} faded with no gap near"
            );
        }
    }
    assert!(faded > 0, "the sound fades in after the gap");
}

#[test]
fn reads_keep_to_what_was_gathered() {
    let mut rig = rig_with("held", 40_000, 6);
    let at = |f: u64| [played(6, f, 0), played(6, f, 1)];
    let mut k = Cursor::new(0, 0);
    k.seek(2_000);
    warm(&mut rig, &mut [&mut k]);
    rig.p.begin();
    // Gathered for 64 frames at 1: a read at 2 is held to 1, and the 64
    // frames after the 64 gathered are silence, counted as missed.
    k.gather(&mut rig.p, 64, 1.0);
    let mut out = vec![0.0f32; 256];
    k.read_ahead(2.0, &mut out[..128]);
    assert_eq!(k.move_on(64, 2.0), 0);
    for j in 0..64 {
        assert_eq!([out[j * 2], out[j * 2 + 1]], at(2_000 + j as u64));
    }
    k.read_ahead(1.0, &mut out[128..]);
    assert!(out[128..].iter().all(|&x| x == 0.0));
    assert_eq!(k.move_on(64, 1.0), 64);
    assert_eq!(k.frame(), 2_128);
    // A seek forgets the gather: silence, nothing counted, until the next.
    k.seek(3_000);
    k.read_ahead(1.0, &mut out);
    assert!(out.iter().all(|&x| x == 0.0));
    assert_eq!(k.move_on(128, 1.0), 0);
    // A gather longer than a pass gathers a pass.
    k.gather(&mut rig.p, PASS * 4, 1.0);
    let mut long = vec![0.0f32; PASS * 4];
    k.read_ahead(1.0, &mut long);
    assert_eq!(k.move_on(PASS * 2, 1.0), PASS as u64);
    assert_eq!(
        [long[0], long[1]],
        at(3_128),
        "from where the cursor had got to"
    );
    assert!(long[PASS * 2..].iter().all(|&x| x == 0.0));
    rig.p.count_missed(k.take_missed());
    assert_eq!(k.take_missed(), 0, "taken once");
    rig.p.end(64);
    // A source not open gathers nothing and misses nothing.
    let mut none = Cursor::new(9, 2);
    rig.p.begin();
    none.gather(&mut rig.p, 64, 1.0);
    none.read_ahead(1.0, &mut out[..128]);
    assert!(out[..128].iter().all(|&x| x == 0.0));
    assert_eq!(none.move_on(64, 1.0), 0);
    rig.p.end(64);
}
