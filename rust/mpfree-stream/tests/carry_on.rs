//! A take whose drive goes while it records carries on in a folder on
//! another drive (the SD card plan's B2c, docs/dev/design/recording-files.md):
//! what it committed stays where it was, everything after goes into new
//! files under the same name, which hold zeros where the committed frames
//! would be, and a hole record says what is missing and from where. Against
//! two model drives: the card pulled, the stick fine (or failing, then
//! fine), and a cut on the stick after every step, recovered.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mpfree_stream::crc32c;
use mpfree_stream::format;
use mpfree_stream::fsio::Fs;
use mpfree_stream::rec::{
    card_parts, checkpoint_path, final_path, forget_part, hole_path, join, joined_path,
    recording_path, stem, CardParts, Hole, Joined, Meta, RecFormat, RecId, Take, TakeState, Why,
    DATA_AT, HOLE_PATH_MAX,
};
use mpfree_stream::recover::{check_whole, checked, recover, recover_leaving, Found};
use mpfree_stream::testkit::{played, Cut, Damage, FakeClock, ModelStick, Names};
use mpfree_stream::writer::{Gate, TakeNo, Writer, WriterConfig};

const STEREO_FLOAT: RecFormat = RecFormat {
    float: true,
    channels: 2,
    rate: 48_000,
};
const MONO_24: RecFormat = RecFormat {
    float: false,
    channels: 1,
    rate: 44_100,
};
const CARD_ID: [u8; 16] = *b"card-marker-id-1";
const SERIAL: u32 = 0x1234_ABCD;

fn card() -> PathBuf {
    PathBuf::from("/card/MPFree/.work/audiotracks")
}

fn stick() -> PathBuf {
    PathBuf::from("/stick/library/.work/audiotracks")
}

fn take_id() -> RecId {
    RecId::parse("0123456789abcdef0123456789abcdef").unwrap()
}

fn name() -> String {
    stem("Take 3", &take_id())
}

/// Frames `from..from+n` of the reference audio, interleaved.
fn audio(fmt: RecFormat, from: u64, n: u64) -> Vec<f32> {
    let ch = usize::from(fmt.channels);
    (0..n as usize * ch)
        .map(|i| played(1, from + (i / ch) as u64, i % ch))
        .collect()
}

/// The bytes a take stores for `samples`.
fn stored(fmt: RecFormat, samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::new();
    for &x in samples {
        if fmt.float {
            out.extend_from_slice(&x.to_le_bytes());
        } else {
            let v = (f64::from(x) * 8_388_608.0)
                .round()
                .clamp(-8_388_608.0, 8_388_607.0) as i32;
            out.extend_from_slice(&v.to_le_bytes()[..3]);
        }
    }
    out
}

/// The card and the stick: each path goes to the drive it is on. The card
/// can be pulled after its `pull_after`th operation.
#[derive(Clone, Debug, Default)]
struct Drives {
    card: ModelStick,
    stick: ModelStick,
    pull_after: Option<u64>,
    /// Reads of the card allowed before it is pulled.
    card_reads: Option<u64>,
}

impl Drives {
    fn on(&mut self, path: &Path) -> &mut ModelStick {
        if path.starts_with("/card") {
            if self.pull_after.is_some_and(|n| self.card.ops >= n) {
                self.card.pulled = true;
            }
            &mut self.card
        } else {
            &mut self.stick
        }
    }
}

impl Fs for Drives {
    fn create(&mut self, path: &Path, new_only: bool) -> io::Result<()> {
        self.on(path).create(path, new_only)
    }
    fn write_at(&mut self, path: &Path, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.on(path).write_at(path, at, bytes)
    }
    fn read_at(&mut self, path: &Path, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        if path.starts_with("/card") {
            match &mut self.card_reads {
                Some(0) => self.card.pulled = true,
                Some(n) => *n -= 1,
                None => {}
            }
        }
        self.on(path).read_at(path, at, buf)
    }
    fn len(&mut self, path: &Path) -> io::Result<u64> {
        self.on(path).len(path)
    }
    fn set_len(&mut self, path: &Path, len: u64) -> io::Result<()> {
        self.on(path).set_len(path, len)
    }
    fn sync(&mut self, path: &Path) -> io::Result<()> {
        self.on(path).sync(path)
    }
    fn sync_dir(&mut self, dir: &Path) -> io::Result<()> {
        self.on(dir).sync_dir(dir)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.on(from).rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.on(path).remove(path)
    }
    fn list(&mut self, dir: &Path) -> io::Result<Vec<String>> {
        self.on(dir).list(dir)
    }
    fn exists(&mut self, path: &Path) -> bool {
        self.on(path).exists(path)
    }
}

/// [`Drives`] shared between a writer and the test.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Drives>>);

impl Shared {
    fn with<R>(&self, f: impl FnOnce(&mut Drives) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }
}

impl Fs for Shared {
    fn create(&mut self, path: &Path, new_only: bool) -> io::Result<()> {
        self.with(|d| d.create(path, new_only))
    }
    fn write_at(&mut self, path: &Path, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.with(|d| d.write_at(path, at, bytes))
    }
    fn read_at(&mut self, path: &Path, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.with(|d| d.read_at(path, at, buf))
    }
    fn len(&mut self, path: &Path) -> io::Result<u64> {
        self.with(|d| d.len(path))
    }
    fn set_len(&mut self, path: &Path, len: u64) -> io::Result<()> {
        self.with(|d| d.set_len(path, len))
    }
    fn sync(&mut self, path: &Path) -> io::Result<()> {
        self.with(|d| d.sync(path))
    }
    fn sync_dir(&mut self, dir: &Path) -> io::Result<()> {
        self.with(|d| d.sync_dir(dir))
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.with(|d| d.rename(from, to))
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.with(|d| d.remove(path))
    }
    fn list(&mut self, dir: &Path) -> io::Result<Vec<String>> {
        self.with(|d| d.list(dir))
    }
    fn exists(&mut self, path: &Path) -> bool {
        self.with(|d| d.exists(path))
    }
}

/// The audio of a WAV, as mpfree-stream's reader sees it.
fn read_wav(fs: &mut dyn Fs, path: &Path) -> (format::Layout, Vec<f32>) {
    let len = fs.len(path).unwrap() as usize;
    let mut bytes = vec![0u8; len];
    assert_eq!(fs.read_at(path, 0, &mut bytes).unwrap(), len);
    let l = format::layout(&mut io::Cursor::new(&bytes)).expect("readable WAV");
    let from = l.data_at as usize;
    let mut out = vec![0.0f32; l.frames as usize * usize::from(l.channels)];
    format::decode(
        l.sample,
        l.endian,
        &bytes[from..from + l.frames as usize * l.block_align()],
        &mut out,
    );
    (l, out)
}

fn read_hole(fs: &mut dyn Fs) -> Hole {
    let mut b = vec![0u8; 4096];
    let p = hole_path(&stick(), &name());
    assert_eq!(fs.read_at(&p, 0, &mut b).unwrap(), 4096);
    Hole::decode(&b).expect("a hole record")
}

/// Frames in one of a take's write units.
fn unit(fmt: RecFormat) -> u64 {
    (fmt.unit_bytes() / fmt.block_align()) as u64
}

/// Arm on the card, record `before` frames there with a checkpoint after
/// each write unit, then pull the card and record a unit more: the take
/// is at risk, its memory holding what wasn't committed.
fn pulled_mid_take(d: &mut Drives, fmt: RecFormat, before: u64) -> Take {
    let mut t = Take::arm(
        d,
        &card(),
        "Take 3",
        take_id(),
        fmt,
        Meta::default(),
        1 << 22,
    )
    .unwrap();
    let mut at = 0;
    while at < before {
        let n = 1024.min(before - at);
        assert_eq!(t.push(&audio(fmt, at, n)), n as usize);
        at += n;
        t.write_ready(d);
        if at % unit(fmt) < 1024 {
            t.checkpoint(d);
        }
    }
    d.card.pulled = true;
    let lost = unit(fmt);
    assert_eq!(t.push(&audio(fmt, at, lost)), lost as usize);
    t.write_ready(d);
    t.checkpoint(d);
    assert!(
        matches!(t.state(), TakeState::AtRisk(Why::Gone)),
        "{:?}",
        t.state()
    );
    t
}

#[test]
fn a_take_whose_card_goes_carries_on_on_the_stick_with_the_card_part_as_a_hole() {
    for fmt in [STEREO_FLOAT, MONO_24] {
        let mut d = Drives::default();
        let mut t = pulled_mid_take(&mut d, fmt, 3 * unit(fmt) + 500);
        let committed = t.committed();
        assert!(committed > 0 && committed < t.captured(), "{committed}");
        let card_files = d.card.names();
        assert!(t.carry_on(&mut d, &stick(), CARD_ID, SERIAL).unwrap());
        assert_eq!(t.state(), TakeState::Recording, "no longer at risk");
        assert_eq!(t.hole(), committed);
        assert_eq!(t.dir(), stick());
        assert_eq!(t.committed(), committed, "what the card holds still counts");
        assert_eq!(d.card.names(), card_files, "nothing on the card is touched");

        // The hole record: what the card holds of the take, and its check.
        let h = read_hole(&mut d);
        let want = stored(fmt, &audio(fmt, 0, committed));
        assert_eq!(
            h,
            Hole {
                id: take_id(),
                frames: committed,
                fmt,
                crc: crc32c::of(&want),
                card: CARD_ID,
                serial: SERIAL,
                from: recording_path(&card(), &name()),
            }
        );
        assert_eq!(h.bytes(), want.len() as u64);

        // Recording goes on, then the take is finished on the stick.
        let mut at = t.captured();
        for _ in 0..12 {
            assert_eq!(t.push(&audio(fmt, at, 1024)), 1024);
            at += 1024;
            t.write_ready(&mut d);
        }
        t.checkpoint(&mut d);
        assert!(t.committed() > committed);
        t.stop();
        assert!(t.finish(&mut d));
        assert_eq!(t.state(), TakeState::Saved);
        assert_eq!(t.final_path(), final_path(&stick(), &name()));
        assert!(!d.stick.exists(&checkpoint_path(&stick(), &name())));
        assert!(
            d.stick.exists(&hole_path(&stick(), &name())),
            "the hole record stays until the card's part is back"
        );

        // The whole take's length, zeros for the card's part, then every
        // frame after it exactly.
        let (l, samples) = read_wav(&mut d, &t.final_path());
        assert_eq!(l.frames, at, "{fmt:?}");
        let ch = usize::from(fmt.channels);
        let split = committed as usize * ch;
        assert!(samples[..split].iter().all(|&x| x == 0.0));
        let rest = audio(fmt, committed, at - committed);
        if fmt.float {
            assert!(samples[split..] == rest[..]);
        } else {
            let worst = samples[split..]
                .iter()
                .zip(&rest)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 2.0 / 8_388_608.0, "{worst}");
        }
    }
}

#[test]
fn a_cut_on_the_stick_after_every_step_recovers_a_take_that_checks_whole() {
    // Count the stick's operations in a run with no cut.
    let run = |d: &mut Drives| -> Option<Take> {
        let mut t = pulled_mid_take(d, STEREO_FLOAT, 2 * 8192 + 100);
        t.carry_on(d, &stick(), CARD_ID, SERIAL).ok()?;
        let mut at = t.captured();
        for i in 0..20 {
            t.push(&audio(STEREO_FLOAT, at, 1024));
            at += 1024;
            t.write_ready(d);
            if i % 6 == 5 {
                t.checkpoint(d);
            }
        }
        t.stop();
        for _ in 0..3 {
            if t.finish(d) {
                break;
            }
        }
        Some(t)
    };
    let mut whole = Drives::default();
    run(&mut whole).unwrap();
    let ops = whole.stick.ops;
    assert!(ops > 10, "{ops}");
    let s = name();
    let mut proved = 0;
    for cut_after in 0..=ops {
        for (how, names) in [
            (Cut::Lost, Names::Landed),
            (Cut::Landed, Names::Landed),
            (Cut::Torn(3), Names::LastOnly),
            (Cut::Lost, Names::Lost),
        ] {
            let mut d = Drives::default();
            d.stick.cut_after = Some(cut_after);
            let t = run(&mut d);
            let what = format!("cut after {cut_after} ({how:?}, {names:?})");
            let mut after = d.stick.cut(how, names, Damage::default());
            let found = recover(&mut after, &stick()).unwrap();
            let rec_left = after.exists(&recording_path(&stick(), &s));
            assert!(!rec_left, "{what}: recovery leaves no recording: {found:?}");
            for f in &found {
                match f {
                    Found::Finished { path, record, .. }
                    | Found::CutOff { path, record, .. }
                    | Found::Unchecked { path, record, .. } => {
                        assert!(
                            check_whole(&mut after, path, record).unwrap(),
                            "{what}: the zeros are part of what its checks cover"
                        );
                        proved += 1;
                        let (l, samples) = read_wav(&mut after, path);
                        assert_eq!(l.frames, record.frames, "{what}");
                        let hole = 2 * 8192u64;
                        assert!(record.frames >= hole, "{what}");
                        let split = (hole * 2) as usize;
                        assert!(samples[..split].iter().all(|&x| x == 0.0), "{what}");
                        assert!(
                            samples[split..] == audio(STEREO_FLOAT, hole, record.frames - hole)[..],
                            "{what}: the stick's part exactly"
                        );
                    }
                    // Audio written past its last record, before the
                    // first one here: kept apart, as for any take.
                    Found::Unverified { path, .. } => {
                        assert!(after.exists(path), "{what}: kept, never removed");
                    }
                    Found::Removed { .. } => {}
                    other => panic!("{what}: {other:?}"),
                }
            }
            if let Some(t) = t {
                if t.state() == TakeState::Saved {
                    assert!(
                        after.exists(&final_path(&stick(), &s)),
                        "{what}: a finished take stays finished"
                    );
                }
            }
            // The hole record, once made, is never removed by recovery.
            if whole.stick.exists(&hole_path(&stick(), &s))
                && after.exists(&hole_path(&stick(), &s))
            {
                let mut b = vec![0u8; 4096];
                after.read_at(&hole_path(&stick(), &s), 0, &mut b).unwrap();
                if let Some(h) = Hole::decode(&b) {
                    assert_eq!(h.frames, 2 * 8192, "{what}");
                }
            }
        }
    }
    assert!(
        proved > ops as usize,
        "most cuts leave a take that checks: {proved}"
    );
}

#[test]
fn a_carry_on_that_fails_leaves_nothing_and_is_tried_again() {
    let mut whole = Drives::default();
    let mut t = pulled_mid_take(&mut whole, STEREO_FLOAT, 8192);
    let before = whole.stick.ops;
    t.carry_on(&mut whole, &stick(), CARD_ID, SERIAL).unwrap();
    let ops = whole.stick.ops - before;
    assert_eq!(ops, 10, "hole: create, write, sync; then as at arming");
    for op in 1..=ops {
        let mut d = Drives::default();
        let mut t = pulled_mid_take(&mut d, STEREO_FLOAT, 8192);
        let base = d.stick.ops;
        d.stick.fail = [base + op].into();
        assert!(
            t.carry_on(&mut d, &stick(), CARD_ID, SERIAL).is_err(),
            "op {op}"
        );
        assert!(d.stick.names().is_empty(), "op {op}: {:?}", d.stick.names());
        assert!(matches!(t.state(), TakeState::AtRisk(Why::Gone)), "op {op}");
        assert_eq!(t.dir(), card());
        assert_eq!(t.hole(), 0);
        // Then it works.
        assert!(
            t.carry_on(&mut d, &stick(), CARD_ID, SERIAL).unwrap(),
            "op {op}"
        );
        t.stop();
        assert!(t.finish(&mut d), "op {op}");
        let (l, _) = read_wav(&mut d, &t.final_path());
        assert_eq!(l.frames, 2 * 8192);
    }
}

#[test]
fn nothing_committed_on_the_card_carries_on_whole_with_no_hole_and_its_card_files_spare() {
    let mut d = Drives::default();
    let mut t = Take::arm(
        &mut d,
        &card(),
        "Take 3",
        take_id(),
        STEREO_FLOAT,
        Meta::default(),
        1 << 22,
    )
    .unwrap();
    d.card.pulled = true;
    t.push(&audio(STEREO_FLOAT, 0, 3000));
    t.write_ready(&mut d);
    assert!(t.carry_on(&mut d, &stick(), CARD_ID, SERIAL).unwrap());
    assert_eq!(t.hole(), 0);
    assert!(
        !d.stick.exists(&hole_path(&stick(), &name())),
        "nothing is missing"
    );
    // The card's files are spare from the start: its next opening for
    // saving removes them, rather than keeping their uncommitted bytes as
    // audio that couldn't be checked.
    let parts = card_parts(&mut d, &stick(), CARD_ID, SERIAL);
    assert_eq!(parts.joined, vec![name()]);
    assert!(parts.waiting.is_empty());
    t.stop();
    assert!(t.finish(&mut d));
    let (l, samples) = read_wav(&mut d, &t.final_path());
    assert_eq!(l.frames, 3000);
    assert!(samples == audio(STEREO_FLOAT, 0, 3000));
    d.card.pulled = false;
    assert!(d.card.exists(&recording_path(&card(), &name())));
    forget_part(&mut d, &card(), &stick(), &name()).unwrap();
    assert!(!d.card.exists(&recording_path(&card(), &name())));
    assert!(!d.card.exists(&checkpoint_path(&card(), &name())));
    assert_eq!(d.stick.names(), vec![final_path(&stick(), &name())]);
}

#[test]
fn a_take_stopped_with_nothing_left_to_write_still_reaches_its_length() {
    // Everything captured was committed on the card, then it went.
    let mut d = Drives::default();
    let mut t = Take::arm(
        &mut d,
        &card(),
        "Take 3",
        take_id(),
        STEREO_FLOAT,
        Meta::default(),
        1 << 22,
    )
    .unwrap();
    t.push(&audio(STEREO_FLOAT, 0, 8192));
    t.write_ready(&mut d);
    t.checkpoint(&mut d);
    assert_eq!(t.committed(), 8192);
    d.card.pulled = true;
    t.stop();
    assert!(!t.finish(&mut d));
    assert!(t.carry_on(&mut d, &stick(), CARD_ID, SERIAL).unwrap());
    assert!(t.finish(&mut d));
    let (l, samples) = read_wav(&mut d, &t.final_path());
    assert_eq!(l.frames, 8192);
    assert!(samples.iter().all(|&x| x == 0.0));
}

#[test]
fn the_hole_record_round_trips_and_damage_is_refused() {
    let h = Hole {
        id: take_id(),
        frames: 123_456,
        fmt: MONO_24,
        crc: 0xDEAD_BEEF,
        card: CARD_ID,
        serial: SERIAL,
        from: PathBuf::from("/run/mpfree-sd/MPFree/.work/audiotracks/Vocal ü_0123.wav.recording"),
    };
    let b = h.encode().unwrap();
    assert_eq!(b.len(), 4096);
    assert_eq!(Hole::decode(&b), Some(h.clone()));
    for at in [0, 9, 20, 33, 49, 61, 70, 82, 85, 90, 140, 4095] {
        let mut bad = b.clone();
        bad[at] ^= 0x10;
        assert_eq!(Hole::decode(&bad), None, "byte {at}");
    }
    assert_eq!(Hole::decode(&b[..4000]), None);
    let long = Hole {
        from: PathBuf::from("x".repeat(HOLE_PATH_MAX + 1)),
        ..h.clone()
    };
    assert!(long.encode().is_none());
    let longest = Hole {
        from: PathBuf::from("x".repeat(HOLE_PATH_MAX)),
        ..h
    };
    assert_eq!(Hole::decode(&longest.encode().unwrap()), Some(longest));
}

#[test]
fn the_writer_carries_a_take_on_tries_again_until_it_can_and_finishes_it_there() {
    let drives = Shared::default();
    let clock = FakeClock::new();
    let mut w = Writer::new(
        Box::new(drives.clone()),
        clock.clone(),
        Arc::new(Gate::new()),
        WriterConfig::default(),
    );
    let no = TakeNo(1);
    w.arm(
        no,
        &card(),
        "Take 3",
        take_id(),
        STEREO_FLOAT,
        Meta::default(),
    )
    .unwrap();
    let mut pushed = 0u64;
    let step = |w: &mut Writer, s: f64, pushed: &mut u64| {
        clock.advance(s);
        let want = (clock.now_s() * 48_000.0) as u64;
        *pushed += w.push(no, &audio(STEREO_FLOAT, *pushed, want - *pushed)) as u64;
        for _ in 0..64 {
            if w.tick() > 0.0 {
                break;
            }
        }
    };
    for _ in 0..10 {
        step(&mut w, 0.5, &mut pushed);
    }
    let committed = w.view(no).unwrap().committed;
    assert!(committed > 0);
    // The card goes, and the stick is full for a while.
    drives.with(|d| {
        d.card.pulled = true;
        d.stick.capacity = Some(0);
    });
    step(&mut w, 0.5, &mut pushed);
    assert!(w.carry_on(no, &stick(), CARD_ID, SERIAL));
    step(&mut w, 0.5, &mut pushed);
    let v = w.view(no).unwrap();
    assert!(v.carrying, "{v:?}");
    assert_eq!(v.hole, 0);
    assert!(matches!(v.state, TakeState::AtRisk(Why::Gone)), "{v:?}");
    assert!(w.stats().carry_failed >= 2);
    assert_eq!(w.final_path(no), Some(final_path(&card(), &name())));
    // Room again: it carries on at the next pass, and nothing waited for
    // is lost.
    drives.with(|d| d.stick.capacity = None);
    step(&mut w, 0.5, &mut pushed);
    let v = w.view(no).unwrap();
    assert!(!v.carrying);
    assert_eq!(v.hole, committed);
    assert_eq!(v.state, TakeState::Recording);
    assert_eq!(w.final_path(no), Some(final_path(&stick(), &name())));
    for _ in 0..6 {
        step(&mut w, 0.5, &mut pushed);
    }
    assert!(w.view(no).unwrap().committed > committed);
    w.stop(no);
    for _ in 0..4 {
        step(&mut w, 0.5, &mut pushed);
    }
    let v = w.view(no).unwrap();
    assert_eq!(v.state, TakeState::Saved);
    let path = w.final_path(no).unwrap();
    let mut d = drives.0.lock().unwrap();
    let (l, samples) = read_wav(&mut *d, &path);
    assert_eq!(l.frames, v.captured);
    let split = committed as usize * 2;
    assert!(samples[..split].iter().all(|&x| x == 0.0));
    assert!(samples[split..] == audio(STEREO_FLOAT, committed, v.captured - committed)[..]);
    assert!(
        !w.carry_on(TakeNo(9), &stick(), CARD_ID, SERIAL),
        "no such take"
    );
}

/// Arm on the card and record `frames`, with a checkpoint every third
/// write, then stop and finish; whenever the card is gone the take carries
/// on on the stick. None when arming on the card failed.
fn take_with_a_pull(d: &mut Drives, fmt: RecFormat, frames: u64) -> Option<Take> {
    let mut t = Take::arm(
        d,
        &card(),
        "Take 3",
        take_id(),
        fmt,
        Meta::default(),
        1 << 22,
    )
    .ok()?;
    let gone = |t: &Take| matches!(t.state(), TakeState::AtRisk(Why::Gone));
    let mut at = 0;
    let mut writes = 0;
    while at < frames {
        let n = 1024.min(frames - at);
        assert_eq!(t.push(&audio(fmt, at, n)), n as usize);
        at += n;
        t.write_ready(d);
        writes += 1;
        if writes % 3 == 0 {
            t.checkpoint(d);
        }
        if gone(&t) {
            assert!(t.carry_on(d, &stick(), CARD_ID, SERIAL).unwrap());
        }
    }
    t.stop();
    for _ in 0..4 {
        if t.finish(d) {
            break;
        }
        // Gives false once the final record is on the card: the take is
        // whole there, and the card's recovery finishes it.
        if gone(&t) && !t.carry_on(d, &stick(), CARD_ID, SERIAL).unwrap() {
            break;
        }
    }
    Some(t)
}

/// `got` is `want`'s audio: exactly for float, to the 24-bit step else.
fn same_audio(fmt: RecFormat, got: &[f32], want: &[f32], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}");
    if fmt.float {
        assert!(got == want, "{what}");
    } else {
        let worst = got
            .iter()
            .zip(want)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 2.0 / 8_388_608.0, "{what}: {worst}");
    }
}

#[test]
fn a_card_pulled_after_any_step_keeps_what_its_hole_record_says_and_no_frame_is_lost() {
    // The fault tests for B2c: the card is pulled after each of its
    // operations in turn (a pull is a power cut to the card), and comes
    // back every way a cut can leave it.
    let backs = [
        (Cut::Lost, Names::Landed),
        (Cut::Landed, Names::Landed),
        (Cut::Torn(3), Names::LastOnly),
        (Cut::Lost, Names::Lost),
    ];
    for (fmt, frames) in [
        (STEREO_FLOAT, 5 * 8192 + 300),
        (MONO_24, 4 * unit(MONO_24) + 77),
    ] {
        let mut whole = Drives::default();
        let t = take_with_a_pull(&mut whole, fmt, frames).unwrap();
        assert_eq!((t.state(), t.dir()), (TakeState::Saved, card().as_path()));
        let ops = whole.card.ops;
        assert!(ops > 20, "{ops}");
        let ch = usize::from(fmt.channels);
        let all = audio(fmt, 0, frames);
        let s = name();
        let (mut on_card, mut carried, mut holes, mut whole_there) = (0, 0, 0, 0);
        for pull_after in 0..=ops {
            let what = format!("{fmt:?}, the card pulled after operation {pull_after}");
            let mut d = Drives {
                pull_after: Some(pull_after),
                ..Drives::default()
            };
            let Some(t) = take_with_a_pull(&mut d, fmt, frames) else {
                assert!(d.stick.names().is_empty(), "{what}: arming failed");
                continue;
            };
            if t.state() == TakeState::Saved && t.dir() == card() {
                // Finished before the pull: it stays finished on the card.
                on_card += 1;
                assert!(d.stick.names().is_empty(), "{what}");
                for (how, names) in backs {
                    let mut back = d.card.cut(how, names, Damage::default());
                    let (l, got) = read_wav(&mut back, &final_path(&card(), &s));
                    assert_eq!(l.frames, frames, "{what}, {how:?}");
                    same_audio(fmt, &got, &all, &what);
                }
            } else if t.state() == TakeState::Saved {
                // Carried on: the stick holds the whole take's length,
                // zeros for the card's part and then every frame after it.
                carried += 1;
                assert_eq!(t.dir(), stick(), "{what}");
                let c = t.hole();
                let (l, got) = read_wav(&mut d, &t.final_path());
                assert_eq!(l.frames, frames, "{what}");
                let split = c as usize * ch;
                assert!(got[..split].iter().all(|&x| x == 0.0), "{what}");
                same_audio(fmt, &got[split..], &all[split..], &what);
                let mut left = vec![final_path(&stick(), &s)];
                if c > 0 {
                    holes += 1;
                    left.push(hole_path(&stick(), &s));
                    let h = read_hole(&mut d);
                    assert_eq!(h.frames, c, "{what}");
                    assert_eq!(h.from, recording_path(&card(), &s), "{what}");
                    // However the card comes back, it holds the part the
                    // record names, to the byte its check covers.
                    for (how, names) in backs {
                        let mut back = d.card.cut(how, names, Damage::default());
                        let mut b = vec![0u8; h.bytes() as usize];
                        let n = back.read_at(&h.from, DATA_AT, &mut b);
                        assert_eq!(n.ok(), Some(b.len()), "{what}, {how:?} {names:?}");
                        assert_eq!(crc32c::of(&b), h.crc, "{what}, {how:?} {names:?}");
                    }
                } else {
                    // Nothing committed there: its files are spare from
                    // the start.
                    left.push(joined_path(&stick(), &s));
                }
                left.sort();
                assert_eq!(d.stick.names(), left, "{what}: nothing else left");
            } else {
                // The final record reached the card before the pull: the
                // take is whole there, and the card's recovery finishes it.
                whole_there += 1;
                assert!(matches!(t.state(), TakeState::AtRisk(Why::Gone)), "{what}");
                assert!(d.stick.names().is_empty(), "{what}");
                for (how, names) in backs {
                    let mut back = d.card.cut(how, names, Damage::default());
                    recover(&mut back, &card()).unwrap();
                    let (l, got) = read_wav(&mut back, &final_path(&card(), &s));
                    assert_eq!(l.frames, frames, "{what}, {how:?} {names:?}");
                    same_audio(fmt, &got, &all, &what);
                }
            }
        }
        assert!(on_card >= 1 && whole_there >= 1, "{on_card} {whole_there}");
        assert!(
            holes > ops as usize / 2,
            "most pulls cut a take: {holes} of {ops}"
        );
        assert!(carried >= holes);
    }
}

/// A take that carried on: `before` frames on the card, pulled, carried
/// on and recorded to `frames` on the stick, finished there; then the card
/// back, as a pull leaves it. The take's committed frames on the card.
fn carried_and_finished(d: &mut Drives, fmt: RecFormat, before: u64, frames: u64) -> u64 {
    let mut t = pulled_mid_take(d, fmt, before);
    let c = t.committed();
    assert!(t.carry_on(d, &stick(), CARD_ID, SERIAL).unwrap());
    let mut at = t.captured();
    while at < frames {
        let n = 1024.min(frames - at);
        assert_eq!(t.push(&audio(fmt, at, n)), n as usize);
        at += n;
        t.write_ready(d);
    }
    t.stop();
    assert!(t.finish(d));
    d.card = d.card.cut(Cut::Lost, Names::Landed, Damage::default());
    c
}

/// The take's audio on the stick: all of it, as recorded, after the join.
fn whole_on_the_stick(d: &mut Drives, fmt: RecFormat, frames: u64, what: &str) {
    let (l, got) = read_wav(d, &final_path(&stick(), &name()));
    assert_eq!(l.frames, frames, "{what}");
    same_audio(fmt, &got, &audio(fmt, 0, frames), what);
}

fn part_on_the_card() -> Vec<PathBuf> {
    vec![recording_path(&card(), &name())]
}

#[test]
fn a_take_that_carried_on_is_made_whole_on_the_stick_once_its_card_is_back() {
    for fmt in [STEREO_FLOAT, MONO_24] {
        let mut d = Drives::default();
        let frames = 9 * unit(fmt) + 123;
        let c = carried_and_finished(&mut d, fmt, 3 * unit(fmt) + 500, frames);
        let card_ops = d.card.ops;
        let mut paced = 0;
        let j = join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {
            paced += 1
        });
        assert_eq!(j.unwrap(), Joined::Whole(c), "{fmt:?}");
        assert!(paced >= 1, "playback asked before each piece written");
        assert!(!d.stick.exists(&hole_path(&stick(), &name())));
        whole_on_the_stick(&mut d, fmt, frames, &format!("{fmt:?}"));
        assert_eq!(d.card.ops, card_ops, "nothing written to the card");
        assert_eq!(
            d.stick.names(),
            vec![
                final_path(&stick(), &name()),
                joined_path(&stick(), &name())
            ],
            "only the take is left, and the record saying the card's part is spare"
        );
        let mut b = vec![0u8; 4096];
        d.read_at(&joined_path(&stick(), &name()), 0, &mut b)
            .unwrap();
        let h = Hole::decode(&b).expect("the record, renamed");
        assert_eq!((h.card, h.serial, h.frames), (CARD_ID, SERIAL, c));
    }
}

/// The card's side once it opens for saving again: a part a take still
/// waits for is no cut-off take, and its recovery leaves it for the join;
/// once the take is whole the part is spare, and only it goes from the
/// card's work folder.
#[test]
fn the_cards_recovery_leaves_a_waiting_part_and_removes_it_once_the_take_is_whole() {
    let fmt = STEREO_FLOAT;
    let frames = 6 * 8192;
    let mut d = Drives::default();
    let c = carried_and_finished(&mut d, fmt, 2 * 8192 + 10, frames);
    let rec = recording_path(&card(), &name());
    let ckpt = checkpoint_path(&card(), &name());
    assert!(d.card.exists(&rec) && d.card.exists(&ckpt));
    // Waiting: named by its hole record, for this card only.
    let parts = card_parts(&mut d, &stick(), CARD_ID, SERIAL);
    assert_eq!(parts.waiting, vec![name()]);
    assert!(parts.joined.is_empty());
    assert_eq!(
        card_parts(&mut d, &stick(), *b"another-card-id!", SERIAL),
        CardParts::default()
    );
    assert_eq!(
        card_parts(&mut d, &stick(), CARD_ID, SERIAL + 1),
        CardParts::default(),
        "a copy of the folder on a card with another serial"
    );
    // The card's recovery leaves it as it is; another cut-off take beside
    // it is recovered as ever.
    let card_ops = d.card.ops;
    let found = recover_leaving(&mut d, &card(), &parts.waiting).unwrap();
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(d.card.ops, card_ops, "nothing written to the card");
    assert!(d.card.exists(&rec) && d.card.exists(&ckpt));
    let all = recover(&mut d.clone(), &card()).unwrap();
    assert!(
        matches!(all.as_slice(), [Found::CutOff { .. }]),
        "without the leave the part is a cut-off take: {all:?}"
    );
    // Joined from where it was left.
    let j = join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {});
    assert_eq!(j.unwrap(), Joined::Whole(c));
    let parts = card_parts(&mut d, &stick(), CARD_ID, SERIAL);
    assert!(parts.waiting.is_empty());
    assert_eq!(parts.joined, vec![name()]);
    // Spare now: it goes, then its record; Recordings isn't touched.
    let kept = PathBuf::from("/card/MPFree/Recordings/Kept.wav");
    d.card.create(&kept, true).unwrap();
    assert!(forget_part(&mut d, &card(), &stick(), &name()).unwrap());
    assert!(!d.card.exists(&rec) && !d.card.exists(&ckpt));
    assert!(d.card.exists(&kept));
    assert!(!d.stick.exists(&joined_path(&stick(), &name())));
    whole_on_the_stick(&mut d, fmt, frames, "after the card's part went");
    assert_eq!(
        card_parts(&mut d, &stick(), CARD_ID, SERIAL),
        CardParts::default()
    );
    // Again: nothing more to do.
    assert!(!forget_part(&mut d, &card(), &stick(), &name()).unwrap());
}

/// A hole record whose take moved away (a later start's recovery put the
/// take in Recordings) waits for nothing: the card's part is then a
/// cut-off take of its own, as before.
#[test]
fn a_hole_record_with_no_take_beside_it_waits_for_nothing() {
    let mut d = Drives::default();
    carried_and_finished(&mut d, STEREO_FLOAT, 2 * 8192 + 10, 6 * 8192);
    let fin = final_path(&stick(), &name());
    let moved = PathBuf::from("/stick/library/Recordings").join(format!("{}.wav", name()));
    d.stick.rename(&fin, &moved).unwrap();
    assert!(d.stick.exists(&hole_path(&stick(), &name())));
    assert_eq!(
        card_parts(&mut d, &stick(), CARD_ID, SERIAL),
        CardParts::default()
    );
}

#[test]
fn a_part_that_doesnt_match_or_isnt_there_is_never_joined() {
    let fmt = STEREO_FLOAT;
    let frames = 6 * 8192;
    let zeros_still = |d: &mut Drives, c: u64, what: &str| {
        let (_, got) = read_wav(d, &final_path(&stick(), &name()));
        assert!(got[..c as usize * 2].iter().all(|&x| x == 0.0), "{what}");
        assert!(d.stick.exists(&hole_path(&stick(), &name())), "{what}");
    };
    // A byte changed in the card's part.
    let mut d = Drives::default();
    let c = carried_and_finished(&mut d, fmt, 2 * 8192 + 10, frames);
    let rec = recording_path(&card(), &name());
    let mut b = d.card.bytes(&rec).unwrap().to_vec();
    b[DATA_AT as usize + 777] ^= 0x40;
    d.card.put(&rec, &b);
    let j = join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {});
    assert_eq!(j.unwrap(), Joined::Mismatch);
    zeros_still(&mut d, c, "a changed byte");
    // Not there at all, or on a card that reads nothing.
    let mut d = Drives::default();
    let c = carried_and_finished(&mut d, fmt, 2 * 8192 + 10, frames);
    let elsewhere = [PathBuf::from("/card/MPFree/Recordings/nothing.wav")];
    let j = join(&mut d, &stick(), &name(), &elsewhere, &mut || {});
    assert_eq!(j.unwrap(), Joined::NoPart);
    zeros_still(&mut d, c, "not there");
    d.card.pulled = true;
    let j = join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {});
    assert_eq!(j.unwrap(), Joined::NoPart);
    zeros_still(&mut d, c, "the card out");
    // Where the card's own recovery put it: the second place given.
    d.card.pulled = false;
    let kept = PathBuf::from("/card/MPFree/Recordings").join(format!("{}.wav", name()));
    d.card.rename(&rec, &kept).unwrap();
    let places = [rec.clone(), kept];
    let j = join(&mut d, &stick(), &name(), &places, &mut || {});
    assert_eq!(j.unwrap(), Joined::Whole(c));
    whole_on_the_stick(&mut d, fmt, frames, "from where recovery kept it");
}

#[test]
fn a_take_still_recording_on_the_stick_waits_to_be_joined() {
    let mut d = Drives::default();
    let mut t = pulled_mid_take(&mut d, STEREO_FLOAT, 2 * 8192 + 10);
    assert!(t.carry_on(&mut d, &stick(), CARD_ID, SERIAL).unwrap());
    d.card = d.card.cut(Cut::Lost, Names::Landed, Damage::default());
    let j = join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {});
    assert_eq!(j.unwrap(), Joined::NotFinished);
    assert!(d.stick.exists(&hole_path(&stick(), &name())));
    // The take on the stick isn't the one the record names.
    t.stop();
    assert!(t.finish(&mut d));
    let fin = final_path(&stick(), &name());
    let mut b = d.stick.bytes(&fin).unwrap().to_vec();
    let at = b.windows(16).position(|w| w == &take_id().0[..]).unwrap();
    b[at] ^= 1;
    d.stick.put(&fin, &b);
    let j = join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {});
    assert_eq!(j.unwrap_err().kind(), io::ErrorKind::InvalidData);
}

#[test]
fn a_card_pulled_during_the_join_leaves_the_take_as_it_was_until_it_is_back() {
    // A part longer than one piece read: 20 units of stereo float.
    let fmt = STEREO_FLOAT;
    let frames = 24 * 8192;
    for reads in 0..5 {
        let mut d = Drives::default();
        let c = carried_and_finished(&mut d, fmt, 20 * 8192 + 10, frames);
        assert!(c * 8 > 1 << 20, "{c}");
        d.card_reads = Some(reads);
        let what = format!("the card pulled after {reads} reads");
        let j = join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {});
        if d.card.pulled {
            assert_eq!(j.unwrap(), Joined::NoPart, "{what}");
            let (_, got) = read_wav(&mut d, &final_path(&stick(), &name()));
            assert!(got[..c as usize * 2].iter().all(|&x| x == 0.0), "{what}");
            assert!(d.stick.exists(&hole_path(&stick(), &name())), "{what}");
            // Back again.
            d.card = d.card.cut(Cut::Lost, Names::Landed, Damage::default());
            d.card_reads = None;
            let j = join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {});
            assert_eq!(j.unwrap(), Joined::Whole(c), "{what}");
        } else {
            assert_eq!(j.unwrap(), Joined::Whole(c), "{what}");
        }
        whole_on_the_stick(&mut d, fmt, frames, &what);
    }
}

#[test]
fn a_cut_on_the_stick_during_the_join_leaves_it_to_run_again() {
    let fmt = STEREO_FLOAT;
    let frames = 24 * 8192;
    let mut whole = Drives::default();
    let c = carried_and_finished(&mut whole, fmt, 20 * 8192 + 10, frames);
    let base = whole.stick.ops;
    assert_eq!(
        join(
            &mut whole,
            &stick(),
            &name(),
            &part_on_the_card(),
            &mut || {}
        )
        .unwrap(),
        Joined::Whole(c)
    );
    let ops = whole.stick.ops - base;
    assert!(
        ops >= 4,
        "two pieces, a sync, the record removed, the folder synced: {ops}"
    );
    let ch = 2usize;
    let all = audio(fmt, 0, frames);
    let mut again = 0;
    for k in 0..ops {
        for (how, names) in [
            (Cut::Lost, Names::Landed),
            (Cut::Landed, Names::Landed),
            (Cut::Torn(3), Names::LastOnly),
            (Cut::Lost, Names::Lost),
        ] {
            let what = format!("a cut after the join's operation {k} ({how:?}, {names:?})");
            let mut d = Drives::default();
            carried_and_finished(&mut d, fmt, 20 * 8192 + 10, frames);
            d.stick.cut_after = Some(base + k);
            assert!(
                join(&mut d, &stick(), &name(), &part_on_the_card(), &mut || {}).is_err(),
                "{what}"
            );
            let mut after = Drives {
                card: d.card.clone(),
                stick: d.stick.cut(how, names, Damage::default()),
                ..Drives::default()
            };
            if after.stick.exists(&checkpoint_path(&stick(), &name())) {
                // The finish's checkpoint came back (the cut came before
                // the join made its removal last): the next start's
                // recovery finishes the take, its zeros untouched.
                let found = recover(&mut after.stick, &stick()).unwrap();
                match &found[..] {
                    [Found::Unchecked { path, record, .. }] => {
                        assert!(
                            check_whole(&mut after.stick, path, record).unwrap(),
                            "{what}"
                        );
                        checked(&mut after.stick, &stick(), &name()).unwrap();
                    }
                    [Found::Finished { .. }] => {}
                    other => panic!("{what}: {other:?}"),
                }
            }
            let (l, got) = read_wav(&mut after, &final_path(&stick(), &name()));
            assert_eq!(l.frames, frames, "{what}");
            let split = c as usize * ch;
            same_audio(fmt, &got[split..], &all[split..], &what);
            if after.stick.exists(&hole_path(&stick(), &name())) {
                // Each frame of the hole is still zeros or already the
                // card's own; the join runs again and makes it whole.
                for (i, (&g, &w)) in got[..split].iter().zip(&all[..split]).enumerate() {
                    assert!(g == 0.0 || g == w, "{what}: sample {i}");
                }
                let j = join(
                    &mut after,
                    &stick(),
                    &name(),
                    &part_on_the_card(),
                    &mut || {},
                );
                assert_eq!(j.unwrap(), Joined::Whole(c), "{what}");
                again += 1;
            }
            whole_on_the_stick(&mut after, fmt, frames, &what);
        }
    }
    assert!(
        again as u64 >= 3 * ops,
        "most cuts leave it to run again: {again}"
    );
}
