//! The kernel's stick, SD card and memory errors for System status (after
//! phase 3, Jay's pick of 23 Nov 2026 11:43Z, "Save a report, then kernel
//! errors"; the SD card's from the SD card plan's B4b, screen 8d).
//! A thread reads the kernel's log (`/dev/kmsg`, read-only) from the start
//! of this boot and turns a short, reviewed list of its messages into
//! problems. Anything not on the list is ignored, so a harmless driver
//! message never colours the chip.
//!
//! The list, in Linux's own words (6.18's `block/blk-core.c`,
//! `fs/buffer.c`, `fs/ext4/super.c`, `fs/fat/misc.c`, `fs/exfat/misc.c`,
//! `mm/oom_kill.c`):
//!
//! | Message | Problem |
//! |---|---|
//! | `I/O error, dev sda, sector …` (any `… error, dev sdX, sector`) | The stick had a read or write error |
//! | `Buffer I/O error on dev sda4, logical block …` | the same |
//! | `EXT4-fs error (device sda4): …` | The stick's files have an error |
//! | `FAT-fs (sda1): error, …`, `exFAT-fs (sda1): error, …` | the same |
//! | The same four on an MMC disk (the SD card's kind: disk 1, its partition 1) | The SD card had read and write errors, or its files have an error, if it is the open card's |
//! | `mmc1: card 59b4 removed` (6.18's `drivers/mmc/core/bus.c`) | A card went: errors around it aren't the card's |
//! | `Out of memory: Killed process 1234 (mpfree…) …`, `Memory cgroup out of memory: Killed process …` | The MPC ran out of memory |
//!
//! The stick is any `sd` disk: the MPC One has one USB port, and the stick
//! in it is MPFree's. An MMC disk is only ever there while a window
//! has bound its controller (MPFree's boot switches the eMMC and the SD
//! card off): the SD card's windows or the first-start backup's, never two
//! at once. So an error on one is sent with its disk's number, and the
//! screen counts it for the SD card only if the card is open on that disk
//! and stays in a few seconds more ([`Found::card_disk`], gui.rs's
//! `card_kernel`): a card taken out, or its controller let go, logs errors
//! of its own going (stick-autoboot.md, 15 Nov). Only MPFree's own
//! programs count for memory (`mpfree`, `mpfree-plughost`, …), as the
//! plan's list says.
//!
//! From the start of this boot, not of this run: when the kernel stopped
//! MPFree itself for memory, the run after it (a safe start) shows why.
//! `Buffer I/O error on dev …, logical block 2` was seen on the MPC, for the
//! SD card (stick-autoboot.md, 15 Nov), so that format is known; the others
//! are from the kernel's source and wait for a device check.
//!
//! Errors come in bursts, so a second thread counts them and sends each
//! kind at most once a second, with the count (`Report::happened`).
//!
//! Without `/dev/kmsg` (the app's own user can't read it when the kernel
//! restricts it) the kernel's lines come from the system log that Dev >
//! Console already follows (main.rs's `follow_journal`, one read-only
//! `journalctl -b -f -n 300`, the only one the app starts): [`FromJournal`]
//! picks them out. That log starts 300 lines back, not at the boot's start.

use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use mpfree_status::{kinds, Kind, Report};

/// What a kernel message on the list means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// A read or write error on the stick.
    StickErrors,
    /// The stick's file system found a mistake.
    StickFiles,
    /// The kernel stopped one of MPFree's programs for memory.
    OutOfMemory,
    /// A read or write error on MMC disk number `n`: the SD card's,
    /// if it is open on that disk.
    CardErrors(u8),
    /// The file system on MMC disk number `n` found a mistake.
    CardFiles(u8),
    /// A card went ("mmc1: card 59b4 removed"): taken out, or its
    /// controller let go at a window's close.
    CardGone,
}

impl Found {
    /// The problem it is on the board: the SD card's are the card's only
    /// once the screen knows the disk is the open card's.
    pub fn kind(self) -> Option<&'static Kind> {
        match self {
            Found::StickErrors => Some(&kinds::STICK_ERRORS),
            Found::StickFiles => Some(&kinds::STICK_FILES_ERROR),
            Found::OutOfMemory => Some(&kinds::OUT_OF_MEMORY),
            Found::CardErrors(_) => Some(&kinds::CARD_ERRORS),
            Found::CardFiles(_) => Some(&kinds::CARD_FILES_ERROR),
            Found::CardGone => None,
        }
    }

    /// For what was found on an MMC disk, and a card going: the
    /// disk's number (None for a card going), for the screen to match
    /// against the open card's disk. None for the stick's and memory's.
    pub fn card_disk(self) -> Option<Option<u8>> {
        match self {
            Found::CardErrors(n) | Found::CardFiles(n) => Some(Some(n)),
            Found::CardGone => Some(None),
            _ => None,
        }
    }
}

/// The device a message names after `after`, up to `,`, `)`, `:` or a
/// space.
fn device_after<'a>(line: &'a str, after: &str) -> Option<&'a str> {
    let rest = &line[line.find(after)? + after.len()..];
    let end = rest
        .find(|c: char| c == ',' || c == ')' || c == ':' || c.is_whitespace())
        .unwrap_or(rest.len());
    let dev = &rest[..end];
    (!dev.is_empty()).then_some(dev)
}

/// Whether a device ("sda", "sda4") is on the stick.
fn on_stick(dev: &str) -> bool {
    dev.starts_with("sd")
}

/// The number of the MMC disk a device is on (disk 1's partition 1 gives
/// 1).
fn mmc_disk(dev: &str) -> Option<u8> {
    let rest = dev.strip_prefix("mmcblk")?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// "mmc1: card 59b4 removed".
fn card_gone(line: &str) -> bool {
    line.starts_with("mmc") && line.contains(": card ") && line.ends_with(" removed")
}

/// The program a kill message names: "Killed process 1234 (mpfree) …"
/// gives "mpfree".
fn killed(line: &str) -> Option<&str> {
    let rest = &line[line.find("Killed process ")? + "Killed process ".len()..];
    let open = rest.find('(')?;
    let close = rest[open..].find(')')? + open;
    Some(&rest[open + 1..close])
}

/// One kernel message (without its record header), if it is on the list.
pub fn classify(line: &str) -> Option<Found> {
    if line.starts_with("Out of memory") || line.contains("out of memory: Killed process") {
        return killed(line)
            .filter(|p| p.starts_with("mpfree"))
            .map(|_| Found::OutOfMemory);
    }
    if card_gone(line) {
        return Some(Found::CardGone);
    }
    // Whether it is a read or write error (else the files'), and where.
    let (dev, errors) = if line.starts_with("Buffer I/O error on dev ") {
        (device_after(line, "on dev "), true)
    } else if line.contains(" error, dev ") && line.contains(", sector ") {
        (device_after(line, " error, dev "), true)
    } else if line.starts_with("EXT4-fs error (device ") {
        (device_after(line, "(device "), false)
    } else if (line.starts_with("FAT-fs (") || line.starts_with("exFAT-fs ("))
        && line.contains("): error")
    {
        (device_after(line, "-fs ("), false)
    } else {
        return None;
    };
    let dev = dev?;
    if on_stick(dev) {
        return Some(if errors {
            Found::StickErrors
        } else {
            Found::StickFiles
        });
    }
    mmc_disk(dev).map(|n| {
        if errors {
            Found::CardErrors(n)
        } else {
            Found::CardFiles(n)
        }
    })
}

/// The message of one `/dev/kmsg` line ("6,1234,5678901,-;text"); a
/// continuation line (it starts with a space) has none.
pub fn record_text(record: &str) -> Option<&str> {
    if record.starts_with(' ') {
        return None;
    }
    let (_, text) = record.split_once(';')?;
    Some(text.trim_end())
}

/// Counts what was found and says it at most once a second.
#[derive(Debug, Default)]
pub struct Tally {
    counts: Vec<(Found, u32)>,
    said: Option<Instant>,
}

impl Tally {
    pub fn add(&mut self, f: Found) {
        match self.counts.iter_mut().find(|(k, _)| *k == f) {
            Some((_, n)) => *n = n.saturating_add(1),
            None => self.counts.push((f, 1)),
        }
    }

    /// What is due at `now`, each with how many times: everything
    /// counted, once a second has passed since the last.
    pub fn due(&mut self, now: Instant) -> Vec<(Found, u32)> {
        if self.counts.is_empty()
            || self
                .said
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(1))
        {
            return Vec::new();
        }
        self.said = Some(now);
        self.counts.drain(..).collect()
    }
}

/// Reads `/dev/kmsg`'s records until it ends, giving each one found to
/// `found` (false: stop). Lines are read as bytes (the kernel escapes most,
/// a driver's name may not be UTF-8). A read that lost lines to the ring's
/// wrap (EPIPE) goes on with the next.
pub fn read_lines(from: impl Read, mut found: impl FnMut(Found) -> bool) -> std::io::Result<()> {
    let mut r = BufReader::new(from);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::BrokenPipe || e.kind() == ErrorKind::Interrupted => {
                continue
            }
            Err(e) => return Err(e),
        }
        let line = String::from_utf8_lossy(&buf);
        if let Some(f) = record_text(&line).and_then(classify) {
            if !found(f) {
                return Ok(());
            }
        }
    }
}

/// The kernel's message in one line of the system log as Dev > Console
/// follows it (`journalctl -o short-monotonic --no-hostname`):
/// "[   12.345678] kernel: text". Another program's line has none.
pub fn journal_text(line: &str) -> Option<&str> {
    let (_, rest) = line.strip_prefix('[')?.split_once("] ")?;
    rest.strip_prefix("kernel: ").map(str::trim_end)
}

/// The kernel's errors from the system log's lines, when `/dev/kmsg` can't
/// be read ([`follow`] gives it to the console's journal follower).
pub struct FromJournal(mpsc::Sender<Found>);

impl FromJournal {
    /// One line of the system log; false once nothing counts them.
    pub fn line(&self, l: &str) -> bool {
        match journal_text(l).and_then(classify) {
            Some(f) => self.0.send(f).is_ok(),
            None => true,
        }
    }
}

/// The board's report for what was found `times` times on the stick or
/// for memory; None for the SD card's, which the screen matches first.
pub fn report(found: Found, times: u32) -> Option<Report> {
    if found.card_disk().is_some() {
        return None;
    }
    found.kind().map(|k| Report::happened(k, times))
}

/// Follows the kernel's log from the start of this boot, on a thread of
/// its own, sending what was found with `send`, with how many times
/// (false: the screen is gone); `log` takes the `status:` lines about the
/// watch itself. Without `/dev/kmsg` it gives back what the system log's
/// follower feeds instead.
pub fn follow(
    log: impl Fn(String) + Send + 'static,
    send: impl Fn(Found, u32) -> bool + Send + 'static,
) -> Option<FromJournal> {
    let (tx, rx) = mpsc::channel::<Found>();
    // The counting side: a burst is sent at once, then once a second while
    // it goes on, and what is left a second after it ends.
    let counter = std::thread::Builder::new()
        .name("mpfree-kernel-count".into())
        .spawn(move || {
            let mut tally = Tally::default();
            loop {
                let gone = match rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(f) => {
                        tally.add(f);
                        false
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => false,
                    Err(mpsc::RecvTimeoutError::Disconnected) => true,
                };
                for (f, n) in tally.due(Instant::now()) {
                    if !send(f, n) {
                        return;
                    }
                }
                if gone {
                    return;
                }
            }
        });
    if let Err(e) = counter {
        log(format!("status: the kernel's errors aren't watched ({e})"));
        return None;
    }
    match File::open("/dev/kmsg") {
        Ok(f) => {
            log("status: watching the kernel's log for stick, SD card and memory errors".into());
            let reader = std::thread::Builder::new()
                .name("mpfree-kernel".into())
                .spawn(move || {
                    if let Err(e) = read_lines(f, |found| tx.send(found).is_ok()) {
                        log(format!("status: the kernel's log stopped ({e})"));
                    }
                });
            if let Err(e) = reader {
                eprintln!("status: the kernel's log watcher didn't start: {e}");
            }
            None
        }
        Err(e) => {
            log(format!(
                "status: /dev/kmsg can't be read ({e}), so the kernel's stick, SD card and \
                 memory errors are taken from the system log's lines"
            ));
            Some(FromJournal(tx))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_finds_stick_card_and_memory_errors_and_nothing_else() {
        for (line, want) in [
            // The block layer (6.18's blk_print_req_error).
            (
                "I/O error, dev sda, sector 2048 op 0x1:(WRITE) flags 0x800 phys_seg 1 prio class 2",
                Some(Found::StickErrors),
            ),
            (
                "critical medium error, dev sda, sector 77 op 0x0:(READ) flags 0x0 phys_seg 1 prio class 0",
                Some(Found::StickErrors),
            ),
            (
                "Buffer I/O error on dev sda4, logical block 1234, lost async page write",
                Some(Found::StickErrors),
            ),
            (
                "EXT4-fs error (device sda4): ext4_find_entry:1623: inode #2: comm mpfree: reading directory lblock 0",
                Some(Found::StickFiles),
            ),
            (
                "FAT-fs (sda1): error, fat_get_cluster: invalid cluster chain (i_pos 0)",
                Some(Found::StickFiles),
            ),
            (
                "exFAT-fs (sdb1): error, invalid access to FAT (entry 0x00000000)",
                Some(Found::StickFiles),
            ),
            (
                "Out of memory: Killed process 1234 (mpfree-plughost) total-vm:812345kB, anon-rss:400000kB, file-rss:0kB, shmem-rss:0kB, UID:960 pgtables:400kB oom_score_adj:0",
                Some(Found::OutOfMemory),
            ),
            (
                "Memory cgroup out of memory: Killed process 77 (mpfree) total-vm:1kB, anon-rss:1kB",
                Some(Found::OutOfMemory),
            ),
            // Another program stopped for memory: not MPFree's.
            ("Out of memory: Killed process 88 (acvs) total-vm:1kB, anon-rss:1kB", None),
            // Not on the list.
            ("oom-kill:constraint=CONSTRAINT_NONE,nodemask=(null),task=mpfree,pid=77", None),
            ("FAT-fs (sda1): Volume was not properly unmounted. Some data may be corrupt.", None),
            ("EXT4-fs (sda4): mounted filesystem with ordered data mode.", None),
            ("usb 1-1: reset high-speed USB device number 2 using ehci-platform", None),
            // An mmcblk disk: sent with its number, for the screen to match
            // against the open SD card's (B4b). The first is the line seen on
            // the MPC (stick-autoboot.md, 15 Nov).
            (
                "Buffer I/O error on dev mmcblk1p1, logical block 2, async page read",
                Some(Found::CardErrors(1)),
            ),
            (
                "I/O error, dev mmcblk0, sector 0 op 0x0:(READ) flags 0x0 phys_seg 1 prio class 0",
                Some(Found::CardErrors(0)),
            ),
            (
                "exFAT-fs (mmcblk1p1): error, invalid access to FAT (entry 0x00000007)",
                Some(Found::CardFiles(1)),
            ),
            (
                "EXT4-fs error (device mmcblk0p7): ext4_lookup:1: comm x: deleted inode",
                Some(Found::CardFiles(0)),
            ),
            ("exFAT-fs (mmcblk1p1): Volume was not properly unmounted. Some data may be corrupt. Please run fsck.", None),
            // A card going (6.18's mmc_remove_card).
            ("mmc1: card 59b4 removed", Some(Found::CardGone)),
            ("mmc1: new high speed SDXC card at address 59b4", None),
            ("mmcblk1: mmc1:59b4 SD64G 59.5 GiB", None),
            // Neither the stick's nor a disk's.
            ("Buffer I/O error on dev loop0, logical block 9", None),
        ] {
            assert_eq!(classify(line), want, "{line}");
        }
    }

    #[test]
    fn the_cards_are_matched_by_the_screen_and_the_rest_go_on_the_board() {
        assert_eq!(Found::CardErrors(1).card_disk(), Some(Some(1)));
        assert_eq!(Found::CardFiles(0).card_disk(), Some(Some(0)));
        assert_eq!(Found::CardGone.card_disk(), Some(None));
        assert_eq!(Found::StickErrors.card_disk(), None);
        assert!(report(Found::CardErrors(1), 3).is_none(), "the screen's");
        assert!(report(Found::CardGone, 1).is_none());
        let r = report(Found::StickFiles, 2).expect("the board's");
        assert_eq!(r.kind, &kinds::STICK_FILES_ERROR);
        assert_eq!(Found::CardErrors(1).kind(), Some(&kinds::CARD_ERRORS));
        assert_eq!(Found::CardFiles(1).kind(), Some(&kinds::CARD_FILES_ERROR));
        assert_eq!(mmc_disk("mmcblk12p3"), Some(12));
        assert_eq!(mmc_disk("mmcblk"), None);
        assert_eq!(mmc_disk("sda1"), None);
    }

    #[test]
    fn a_record_has_its_text_after_the_header() {
        assert_eq!(
            record_text("3,1234,5678901,-;Buffer I/O error on dev sda4, logical block 9\n"),
            Some("Buffer I/O error on dev sda4, logical block 9")
        );
        assert_eq!(record_text(" SUBSYSTEM=block"), None);
        assert_eq!(record_text("no header"), None);
        assert_eq!(
            killed("Out of memory: Killed process 1 (a b) x"),
            Some("a b")
        );
    }

    #[test]
    fn kmsg_is_read_record_by_record() {
        let kmsg: &[u8] = b"6,1,10,-;usb 1-1: new device\n\
                    3,2,20,-;Buffer I/O error on dev sda4, logical block 9, async page read\n \
                    SUBSYSTEM=block\n\
                    3,3,30,-;EXT4-fs error (device sda4): ext4_lookup: \xff\n";
        let mut got = Vec::new();
        read_lines(kmsg, |f| {
            got.push(f);
            true
        })
        .unwrap();
        assert_eq!(got, [Found::StickErrors, Found::StickFiles]);
        // A gone screen ends the read.
        let mut n = 0;
        read_lines(kmsg, |_| {
            n += 1;
            false
        })
        .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn without_kmsg_the_kernel_lines_of_the_system_log_count() {
        assert_eq!(
            journal_text("[   12.345678] kernel: Buffer I/O error on dev sda4, logical block 9"),
            Some("Buffer I/O error on dev sda4, logical block 9")
        );
        assert_eq!(
            journal_text(
                "[   12.500000] mpfree[812]: Buffer I/O error on dev sda4, logical block 9"
            ),
            None,
            "a program saying the words isn't the kernel"
        );
        assert_eq!(journal_text("-- Boot 1a2b --"), None);
        let (tx, rx) = mpsc::channel();
        let j = FromJournal(tx);
        assert!(j.line("[ 3.1] kernel: Out of memory: Killed process 9 (mpfree) total-vm:1kB"));
        assert!(j.line("[ 3.2] kernel: usb 1-1: new high-speed USB device"));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Found::OutOfMemory]);
        drop(rx);
        assert!(!j.line("[ 3.3] kernel: I/O error, dev sda, sector 8 op 0x1:(WRITE)"));
    }

    #[test]
    fn a_burst_is_said_once_a_second_with_its_count() {
        let t = Instant::now();
        let mut tally = Tally::default();
        for _ in 0..40 {
            tally.add(Found::StickErrors);
        }
        tally.add(Found::OutOfMemory);
        let first = tally.due(t);
        assert_eq!(first, [(Found::StickErrors, 40), (Found::OutOfMemory, 1)]);
        let r = report(first[0].0, first[0].1).expect("the stick's");
        assert_eq!(r.kind, &kinds::STICK_ERRORS);
        assert!(matches!(r.op, mpfree_status::Op::Happened { times: 40 }));
        tally.add(Found::StickErrors);
        assert!(
            tally.due(t + Duration::from_millis(500)).is_empty(),
            "within the second"
        );
        let later = tally.due(t + Duration::from_millis(1000));
        assert_eq!(later, [(Found::StickErrors, 1)]);
        assert!(
            tally.due(t + Duration::from_secs(5)).is_empty(),
            "nothing new"
        );
    }
}
