//! Test SD card (the SD card plan's B4c, screen 8e, approved as drawn
//! 2026-11-29): what the SD card in the slot can take, measured on the
//! card itself, and kept for that card.
//!
//! It runs on a thread of its own, only while the card is open for saving,
//! and writes only in a folder of its own inside the card's `MPFree`
//! (`MPFree/.work/card-test`), with files it makes itself (`O_EXCL`,
//! `O_NOFOLLOW`) and names it knows; it deletes them as it goes and the
//! folder at the end, after an error, and when stopped. On the MPC it
//! writes about 600 MB over about 3 minutes ([`Plan::on_the_mpc`]):
//!
//! 1. **Writing, with a save each second:** as fast as it goes, in the
//!    engine's 128 KiB blocks, with `fdatasync` each second: bytes a
//!    second, and the slowest save, 1 in 100.
//! 2. **Reading:** that file read back after its pages are dropped from
//!    the cache (`posix_fadvise DONTNEED`, that file only): bytes a second.
//! 3. **Saving small files:** files of 16 KiB each saved whole, as MPFree
//!    saves a project's parts (written under another name, synced,
//!    renamed, the folder synced): files a second.
//! 4. **Recording and playing at once:** 2, 4, 8 and 16 tracks recording
//!    (48 kHz stereo 32-bit float, as the audio tracks' takes) while as
//!    many play from the file of step 1, each for 25 s, with a save each
//!    second; it stops at the first that doesn't keep up. A recording
//!    keeps up while it never falls more than 2 s behind (its capture
//!    memory holds more), and a track playing while it never runs out of
//!    what it read ahead (1 s, read before it starts).
//!
//! The results are the card's ([`Kept`]): by its marker id and volume
//! serial (`mpfree_stream::storage::CardMark`), kept on the stick.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The test's folder, inside the card's `MPFree`.
pub const FOLDER: &str = ".work/card-test";

/// A take's bytes a second: 48 kHz stereo, 32-bit float.
pub const TRACK_BPS: u64 = 48_000 * 2 * 4;

/// How long each step runs, and how much it writes.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Step 1: for this long, or this many bytes, whichever comes first.
    pub write_for: Duration,
    pub write_max: u64,
    /// Step 2: for at most this long.
    pub read_for: Duration,
    /// Step 3: for this long, each file this big.
    pub small_for: Duration,
    pub small_bytes: usize,
    /// Step 4: these many tracks recording while as many play, each for
    /// `mix_for`.
    pub mixes: Vec<usize>,
    pub mix_for: Duration,
    /// How far behind a recording may fall, and how far a track playing
    /// reads ahead, before it didn't keep up.
    pub rec_slack: Duration,
    pub play_ahead: Duration,
    /// Each write and read.
    pub block: usize,
    /// A save each.
    pub save_every: Duration,
}

impl Plan {
    /// About 3 minutes and 600 MB.
    pub fn on_the_mpc() -> Plan {
        Plan {
            write_for: Duration::from_secs(30),
            write_max: 256 << 20,
            read_for: Duration::from_secs(20),
            small_for: Duration::from_secs(20),
            small_bytes: 16 << 10,
            mixes: vec![2, 4, 8, 16],
            mix_for: Duration::from_secs(25),
            rec_slack: Duration::from_secs(2),
            play_ahead: Duration::from_secs(1),
            block: 128 << 10,
            save_every: Duration::from_secs(1),
        }
    }

    /// Quick, for tests: each step a fraction of a second, a few MB.
    #[cfg(test)]
    pub fn quick() -> Plan {
        Plan {
            write_for: Duration::from_millis(150),
            write_max: 4 << 20,
            read_for: Duration::from_millis(100),
            small_for: Duration::from_millis(100),
            small_bytes: 4 << 10,
            mixes: vec![1, 2],
            mix_for: Duration::from_millis(150),
            rec_slack: Duration::from_secs(2),
            play_ahead: Duration::from_secs(1),
            block: 16 << 10,
            save_every: Duration::from_millis(50),
        }
    }

    /// The longest it can take.
    pub fn longest(&self) -> Duration {
        self.write_for + self.read_for + self.small_for + self.mix_for * self.mixes.len() as u32
    }

    /// The most it can write: step 1's file, and every mix's recordings.
    pub fn most_bytes(&self) -> u64 {
        let mixes: u64 = self
            .mixes
            .iter()
            .map(|&n| n as u64 * TRACK_BPS * self.mix_for.as_secs().max(1))
            .sum();
        self.write_max + mixes
    }
}

/// What the card took.
#[derive(Clone, Debug, PartialEq)]
pub struct Results {
    /// The most tracks recording while as many played that kept up; 0 if
    /// not even the first did.
    pub kept_up: usize,
    /// Step 1's bytes a second, and its slowest save, 1 in 100.
    pub write_bps: f64,
    pub slowest_save: Duration,
    /// Step 2's bytes a second.
    pub read_bps: f64,
    /// Step 3's files a second.
    pub small_per_s: f64,
}

/// What the test's thread says as it goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// Step `step` of 4 starts.
    Step(usize),
    /// A line for the log.
    Note(String),
}

/// The test's files, which it alone makes and deletes.
fn ours(name: &str) -> bool {
    let num = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    name == "write.bin"
        || name
            .strip_prefix("rec-")
            .and_then(|r| r.strip_suffix(".bin"))
            .is_some_and(num)
        || name
            .strip_prefix("small-")
            .map(|r| r.strip_suffix(".part").unwrap_or(r))
            .is_some_and(num)
}

/// The test's folder, made empty: left over from a test cut off, only
/// its own files are removed, and anything else there refuses the test.
fn make_folder(mpfree: &Path) -> Result<PathBuf, String> {
    let work = mpfree.join(".work");
    match fs::symlink_metadata(&work) {
        Ok(m) if !m.is_dir() => return Err(format!("{} isn't a folder", work.display())),
        Ok(_) => {}
        Err(_) => fs::create_dir(&work).map_err(|e| format!("{}: {e}", work.display()))?,
    }
    let dir = mpfree.join(FOLDER);
    match fs::symlink_metadata(&dir) {
        Ok(m) if !m.is_dir() => return Err(format!("{} isn't a folder", dir.display())),
        Ok(_) => {
            for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let e = e.map_err(|e| e.to_string())?;
                let name = e.file_name().to_string_lossy().into_owned();
                if !ours(&name) {
                    return Err(format!(
                        "{} holds {name}, which the test didn't make",
                        dir.display()
                    ));
                }
                fs::remove_file(e.path()).map_err(|e| format!("{name}: {e}"))?;
            }
        }
        Err(_) => fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?,
    }
    Ok(dir)
}

/// Removes the test's files and its folder when the test ends, however.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        if let Ok(rd) = fs::read_dir(&self.0) {
            for e in rd.flatten() {
                if ours(&e.file_name().to_string_lossy()) {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn create(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o644)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The file's pages dropped from the cache, so it is read from the card.
fn drop_cache(f: &File) {
    crate::sys::drop_cache(f);
}

/// 1 in 100: the 99th percentile.
fn one_in_100(mut v: Vec<Duration>) -> Duration {
    if v.is_empty() {
        return Duration::ZERO;
    }
    v.sort();
    let i = ((v.len() as f64 * 0.99).ceil() as usize).clamp(1, v.len()) - 1;
    v[i]
}

fn per_s(n: f64, d: Duration) -> f64 {
    n / d.as_secs_f64().max(1e-6)
}

fn stopped(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        Err("stopped".to_string())
    } else {
        Ok(())
    }
}

/// Runs the test in the card's `MPFree` folder `mpfree` (blocks: on a
/// thread of its own). `stop` ends it at the next block, as an error.
pub fn run(
    mpfree: &Path,
    plan: &Plan,
    stop: &AtomicBool,
    say: &mut dyn FnMut(Said),
) -> Result<Results, String> {
    if let Some((_, free, _)) = crate::sys::drive_room(mpfree) {
        let need = plan.most_bytes() + (512 << 20);
        if free < need {
            return Err(format!(
                "it needs about {:.1} GB free on the card, and {:.1} GB is",
                need as f64 / 1e9,
                free as f64 / 1e9
            ));
        }
    }
    let dir = Folder(make_folder(mpfree)?);
    let block = vec![0x5Au8; plan.block.max(512)];

    // 1. Writing, with a save each second.
    say(Said::Step(1));
    let path = dir.0.join("write.bin");
    let mut f = create(&path)?;
    let t0 = Instant::now();
    let mut saved = t0;
    let mut written: u64 = 0;
    let mut saves = Vec::new();
    while t0.elapsed() < plan.write_for && written < plan.write_max {
        stopped(stop)?;
        f.write_all(&block).map_err(|e| format!("writing: {e}"))?;
        written += block.len() as u64;
        if saved.elapsed() >= plan.save_every {
            let s = Instant::now();
            f.sync_data().map_err(|e| format!("saving: {e}"))?;
            saves.push(s.elapsed());
            saved = Instant::now();
        }
    }
    let s = Instant::now();
    f.sync_data().map_err(|e| format!("saving: {e}"))?;
    saves.push(s.elapsed());
    let write_bps = per_s(written as f64, t0.elapsed());
    let slowest_save = one_in_100(saves);
    say(Said::Note(format!(
        "writing: {:.1} MB/s, slowest save {} ms (1 in 100), {} MB",
        write_bps / 1e6,
        slowest_save.as_millis(),
        written / 1_000_000
    )));
    drop(f);

    // 2. Reading it back from the card.
    say(Said::Step(2));
    let mut f = File::open(&path).map_err(|e| format!("reading: {e}"))?;
    drop_cache(&f);
    let mut buf = vec![0u8; block.len()];
    let t0 = Instant::now();
    let mut read: u64 = 0;
    while t0.elapsed() < plan.read_for {
        stopped(stop)?;
        let n = f.read(&mut buf).map_err(|e| format!("reading: {e}"))?;
        if n == 0 {
            break;
        }
        read += n as u64;
    }
    let read_bps = per_s(read as f64, t0.elapsed());
    say(Said::Note(format!("reading: {:.1} MB/s", read_bps / 1e6)));
    drop(f);

    // 3. Small files, each saved whole.
    say(Said::Step(3));
    let small = vec![0xA5u8; plan.small_bytes.max(1)];
    let folder = File::open(&dir.0).map_err(|e| format!("the test's folder: {e}"))?;
    let t0 = Instant::now();
    let mut files: u64 = 0;
    while t0.elapsed() < plan.small_for {
        stopped(stop)?;
        let part = dir.0.join(format!("small-{files}.part"));
        let mut g = create(&part)?;
        g.write_all(&small)
            .map_err(|e| format!("a small file: {e}"))?;
        g.sync_all().map_err(|e| format!("a small file: {e}"))?;
        drop(g);
        fs::rename(&part, dir.0.join(format!("small-{files}")))
            .map_err(|e| format!("a small file: {e}"))?;
        folder
            .sync_all()
            .map_err(|e| format!("the test's folder: {e}"))?;
        files += 1;
        if files > 64 {
            let _ = fs::remove_file(dir.0.join(format!("small-{}", files - 65)));
        }
    }
    let small_per_s = per_s(files as f64, t0.elapsed());
    say(Said::Note(format!(
        "small files: {small_per_s:.1} a second"
    )));
    for i in files.saturating_sub(65)..files {
        let _ = fs::remove_file(dir.0.join(format!("small-{i}")));
    }

    // 4. Recording and playing at once.
    say(Said::Step(4));
    let mut kept_up = 0;
    for &n in &plan.mixes {
        stopped(stop)?;
        let kept = mix(&dir.0, &path, n, plan, stop)?;
        say(Said::Note(format!(
            "{n} tracks recording while {n} played: {}",
            if kept { "kept up" } else { "didn't keep up" }
        )));
        if !kept {
            break;
        }
        kept_up = n;
    }
    Ok(Results {
        kept_up,
        write_bps,
        slowest_save,
        read_bps,
        small_per_s,
    })
}

/// `n` tracks recording into files of their own while `n` play from
/// `played` at different places, for `plan.mix_for`: whether both kept up.
fn mix(
    dir: &Path,
    played: &Path,
    n: usize,
    plan: &Plan,
    stop: &AtomicBool,
) -> Result<bool, String> {
    let recs: Vec<PathBuf> = (0..n).map(|k| dir.join(format!("rec-{k}.bin"))).collect();
    let files = recs
        .iter()
        .map(|p| create(p))
        .collect::<Result<Vec<_>, _>>()?;
    let src = File::open(played).map_err(|e| format!("reading: {e}"))?;
    drop_cache(&src);
    let len = src.metadata().map(|m| m.len()).unwrap_or(0).max(1);
    let stop_mix = AtomicBool::new(false);
    let block = plan.block.max(512);
    let (rec_ok, play_ok) = std::thread::scope(|s| {
        let rec = s.spawn(|| record(files, block, plan, stop, &stop_mix));
        let play = play(&src, len, n, block, plan, stop, &stop_mix);
        if play.as_ref().is_ok_and(|ok| !ok) {
            stop_mix.store(true, Ordering::Relaxed);
        }
        let rec = rec
            .join()
            .unwrap_or_else(|_| Err("its recording stopped".to_string()));
        (rec, play)
    });
    for p in &recs {
        let _ = fs::remove_file(p);
    }
    Ok(rec_ok? && play_ok?)
}

/// The recording side of a mix: every track kept up to its schedule, one
/// block at a time, a save each `plan.save_every`. False once a track
/// falls more than `plan.rec_slack` behind.
fn record(
    mut files: Vec<File>,
    block: usize,
    plan: &Plan,
    stop: &AtomicBool,
    stop_mix: &AtomicBool,
) -> Result<bool, String> {
    let buf = vec![0x3Cu8; block];
    let slack = (TRACK_BPS as f64 * plan.rec_slack.as_secs_f64()) as u64;
    let mut written = vec![0u64; files.len()];
    let t0 = Instant::now();
    let mut saved = t0;
    while t0.elapsed() < plan.mix_for {
        stopped(stop)?;
        if stop_mix.load(Ordering::Relaxed) {
            return Ok(true);
        }
        let due = (TRACK_BPS as f64 * t0.elapsed().as_secs_f64()) as u64;
        let mut wrote = false;
        for (f, w) in files.iter_mut().zip(written.iter_mut()) {
            if due.saturating_sub(*w) > slack {
                stop_mix.store(true, Ordering::Relaxed);
                return Ok(false);
            }
            if *w < due {
                f.write_all(&buf).map_err(|e| format!("recording: {e}"))?;
                *w += block as u64;
                wrote = true;
            }
        }
        if saved.elapsed() >= plan.save_every {
            for f in &files {
                f.sync_data().map_err(|e| format!("recording: {e}"))?;
            }
            saved = Instant::now();
        } else if !wrote {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    Ok(true)
}

/// The playing side of a mix: `n` streams reading `src` at different
/// places, each with `plan.play_ahead` read before it starts. False once
/// one runs out of what it read ahead.
fn play(
    src: &File,
    len: u64,
    n: usize,
    block: usize,
    plan: &Plan,
    stop: &AtomicBool,
    stop_mix: &AtomicBool,
) -> Result<bool, String> {
    use std::os::unix::fs::FileExt;
    let ahead = (TRACK_BPS as f64 * plan.play_ahead.as_secs_f64()) as u64;
    let mut buf = vec![0u8; block];
    let starts: Vec<u64> = (0..n as u64).map(|k| k * len / n as u64).collect();
    let mut read = vec![0u64; n];
    let mut read_one = |k: usize, read: &mut Vec<u64>| -> Result<(), String> {
        let at = (starts[k] + read[k]) % len;
        let got = src
            .read_at(&mut buf, at)
            .map_err(|e| format!("playing: {e}"))?;
        read[k] += got.max(1) as u64;
        Ok(())
    };
    // What each reads before it starts.
    for k in 0..n {
        while read[k] < ahead {
            stopped(stop)?;
            read_one(k, &mut read)?;
        }
    }
    let t0 = Instant::now();
    while t0.elapsed() < plan.mix_for {
        stopped(stop)?;
        if stop_mix.load(Ordering::Relaxed) {
            return Ok(true);
        }
        let due = (TRACK_BPS as f64 * t0.elapsed().as_secs_f64()) as u64;
        // The stream with the least left read ahead goes first.
        let (k, left) = read
            .iter()
            .enumerate()
            .map(|(k, &r)| (k, r as i64 - due as i64))
            .min_by_key(|&(_, l)| l)
            .unwrap_or((0, 0));
        if left < 0 {
            return Ok(false);
        }
        if (left as u64) < ahead {
            read_one(k, &mut read)?;
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    Ok(true)
}

/// Each card's last results ([`Results`]), by its marker id and volume
/// serial, as a text file kept on the stick (`sd-card/tests.txt` in the
/// store): one line a card, "id serial when kept_up write_bps save_ms
/// read_bps small_per_s".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    cards: Vec<(mpfree_stream::storage::CardMark, u64, Results)>,
}

/// The most cards kept: the oldest goes past it.
const KEPT_MAX: usize = 32;

impl Kept {
    /// The kept file's words; lines that don't read are left out.
    pub fn parse(text: &str) -> Kept {
        let cards = text
            .lines()
            .filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                let [id, serial, when, kept, wbps, save, rbps, small] = w[..] else {
                    return None;
                };
                let id = mpfree_stream::rec::RecId::parse(id)?.0;
                let serial = u32::from_str_radix(serial, 16).ok()?;
                Some((
                    mpfree_stream::storage::CardMark { id, serial },
                    when.parse().ok()?,
                    Results {
                        kept_up: kept.parse().ok()?,
                        write_bps: wbps.parse().ok()?,
                        slowest_save: Duration::from_millis(save.parse().ok()?),
                        read_bps: rbps.parse().ok()?,
                        small_per_s: small.parse().ok()?,
                    },
                ))
            })
            .collect();
        Kept { cards }
    }

    /// The kept file's words.
    pub fn text(&self) -> String {
        self.cards
            .iter()
            .map(|(m, when, r)| {
                format!(
                    "{} {:08X} {when} {} {:.0} {} {:.0} {:.1}\n",
                    mpfree_stream::rec::RecId(m.id).hex(),
                    m.serial,
                    r.kept_up,
                    r.write_bps,
                    r.slowest_save.as_millis(),
                    r.read_bps,
                    r.small_per_s
                )
            })
            .collect()
    }

    /// This card's last results, and when (Unix seconds).
    pub fn get(&self, card: mpfree_stream::storage::CardMark) -> Option<(u64, &Results)> {
        self.cards
            .iter()
            .find(|(m, _, _)| *m == card)
            .map(|(_, when, r)| (*when, r))
    }

    /// This card's new results, in place of its last.
    pub fn keep(&mut self, card: mpfree_stream::storage::CardMark, when: u64, r: Results) {
        self.cards.retain(|(m, _, _)| *m != card);
        self.cards.push((card, when, r));
        if self.cards.len() > KEPT_MAX {
            self.cards.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("mpfree-card-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn the_test_measures_each_step_and_leaves_nothing_behind() {
        let mpfree = tmp("run");
        fs::write(mpfree.join("Kick.wav"), b"kept").unwrap();
        let stop = AtomicBool::new(false);
        let mut said = Vec::new();
        let r = run(&mpfree, &Plan::quick(), &stop, &mut |s| said.push(s)).unwrap();
        assert!(
            r.write_bps > 0.0 && r.read_bps > 0.0 && r.small_per_s > 0.0,
            "{r:?}"
        );
        assert!(
            r.kept_up >= 1,
            "a folder on the host keeps up with a track: {r:?}"
        );
        let steps: Vec<usize> = said
            .iter()
            .filter_map(|s| match s {
                Said::Step(n) => Some(*n),
                _ => None,
            })
            .collect();
        assert_eq!(steps, [1, 2, 3, 4]);
        assert!(!mpfree.join(FOLDER).exists(), "its folder is gone");
        assert_eq!(fs::read(mpfree.join("Kick.wav")).unwrap(), b"kept");
        let _ = fs::remove_dir_all(&mpfree);
    }

    #[test]
    fn a_stopped_test_says_so_and_still_cleans_up() {
        let mpfree = tmp("stop");
        let stop = AtomicBool::new(true);
        let r = run(&mpfree, &Plan::quick(), &stop, &mut |_| {});
        assert_eq!(r, Err("stopped".to_string()));
        assert!(!mpfree.join(FOLDER).exists());
        let _ = fs::remove_dir_all(&mpfree);
    }

    #[test]
    fn a_test_cut_off_is_tidied_but_a_stranger_file_refuses_it() {
        let mpfree = tmp("left");
        let dir = mpfree.join(FOLDER);
        fs::create_dir_all(&dir).unwrap();
        for f in ["write.bin", "rec-3.bin", "small-12", "small-13.part"] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        let stop = AtomicBool::new(false);
        assert!(run(&mpfree, &Plan::quick(), &stop, &mut |_| {}).is_ok());
        assert!(!dir.exists());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Song.wav"), b"mine").unwrap();
        let r = run(&mpfree, &Plan::quick(), &stop, &mut |_| {});
        assert!(r.is_err_and(|e| e.contains("Song.wav")));
        assert_eq!(
            fs::read(dir.join("Song.wav")).unwrap(),
            b"mine",
            "never removed"
        );
        assert!(!ours("Song.wav") && !ours("rec-.bin") && !ours("small-1x"));
        let _ = fs::remove_dir_all(&mpfree);
    }

    #[test]
    fn the_mpc_plan_writes_about_600_mb_in_about_3_minutes() {
        let p = Plan::on_the_mpc();
        let mb = p.most_bytes() as f64 / 1e6;
        assert!((550.0..=650.0).contains(&mb), "{mb} MB");
        let s = p.longest().as_secs();
        assert!((160..=200).contains(&s), "{s} s");
    }

    #[test]
    fn each_cards_results_are_kept_by_its_mark() {
        use mpfree_stream::storage::CardMark;
        let a = CardMark {
            id: [7; 16],
            serial: 0x5EC0_1A2B,
        };
        let b = CardMark { serial: 1, ..a };
        let r = Results {
            kept_up: 8,
            write_bps: 9.7e6,
            slowest_save: Duration::from_millis(33),
            read_bps: 11.5e6,
            small_per_s: 7.0,
        };
        let mut k = Kept::default();
        k.keep(a, 1_794_440_000, r.clone());
        k.keep(
            b,
            1_794_440_100,
            Results {
                kept_up: 2,
                ..r.clone()
            },
        );
        k.keep(
            a,
            1_794_450_000,
            Results {
                kept_up: 4,
                ..r.clone()
            },
        );
        let again = Kept::parse(&format!("{}a line that doesn't read\n", k.text()));
        assert_eq!(again, k);
        assert_eq!(
            again.get(a).map(|(t, r)| (t, r.kept_up)),
            Some((1_794_450_000, 4))
        );
        assert_eq!(again.get(b).map(|(_, r)| r.kept_up), Some(2));
        assert_eq!(
            again.get(CardMark {
                id: [1; 16],
                serial: 1
            }),
            None
        );
        for i in 0..40u32 {
            k.keep(
                CardMark {
                    id: [9; 16],
                    serial: i,
                },
                1,
                r.clone(),
            );
        }
        assert_eq!(k.cards.len(), KEPT_MAX);
    }
}
