//! USB sticks: finding them, and opening one to read or write, on Linux,
//! macOS and Windows.
//!
//! Only USB disks are listed or opened, never an internal disk, and never
//! the disk the computer runs from. Opening a stick for writing first lets
//! go of whatever the system mounted from it (Linux: `umount`, macOS:
//! `diskutil unmountDisk`, Windows: each volume locked and dismounted), and
//! needs the rights to write a disk (root, an administrator).
//!
//! Linux is tested. Windows has made one stick (17 Nov 2026); macOS is
//! written to its documented interfaces and checked to compile, but not yet
//! tried on a real stick. CI writes a whole stick onto a disk image attached
//! as a disk on all three (the `disk-image-tests` feature, below).
//!
//! What the list shows of each stick (its drives, their names and how full
//! they are, where it is plugged in) is read without administrator rights,
//! so the window can show it before anything is erased.

use crate::bad;
use mpfree_diskimage::{ReadAt, WriteAt};
use std::fs::File;
use std::io;
use std::process::Command;

/// A USB disk.
#[derive(Clone, Debug, PartialEq)]
pub struct DiskInfo {
    /// What to open: `/dev/sdb`, `/dev/disk4`, `\\.\PhysicalDrive2`.
    pub id: String,
    /// Its maker and model, as the system names it.
    pub name: String,
    pub bytes: u64,
    /// Bytes per sector; MPFree's stick needs 512.
    pub sector: u64,
    /// What the system has mounted from it.
    pub mounted: Vec<String>,
    /// It looks like an MPFree stick already, as far as the system shows
    /// without administrator rights: Linux names its partitions, macOS and
    /// Windows its setup partition's label. A guess for the window's
    /// wording; what a write keeps is decided on the disk itself.
    pub mpfree: bool,
    /// The drives on it the system shows now (named or mounted ones), so
    /// the person can tell it is the stick they mean before it is erased.
    pub drives: Vec<Drive>,
    /// Where it is plugged in, as the system names it (`USB port 2-1` on
    /// Linux, Windows' location of the disk); empty where the system doesn't
    /// say (macOS, for now).
    pub place: String,
}

/// A drive (a partition the system reads) on a stick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    /// Its name (volume label): `USB DISK`, `MPFREE`; empty if it has none.
    pub label: String,
    /// Where the system shows it: `E:`, `/media/jay/USB DISK`,
    /// `/Volumes/USB DISK`; empty when it is not mounted.
    pub at: String,
    /// Bytes in use and its size, where the system says (a mounted drive).
    pub used: Option<(u64, u64)>,
}

impl Drive {
    /// `USB DISK (E:), 14.2 of 32.0 GB used`.
    pub fn describe(&self) -> String {
        let mut s = if self.label.is_empty() {
            "a drive with no name".to_string()
        } else {
            self.label.clone()
        };
        if !self.at.is_empty() {
            s.push_str(&format!(" ({})", self.at));
        }
        if let Some((used, size)) = self.used {
            s.push_str(&format!(
                ", {:.1} of {:.1} GB used",
                used as f64 / 1e9,
                size as f64 / 1e9
            ));
        }
        s
    }
}

impl DiskInfo {
    pub fn describe(&self) -> String {
        let name = if self.name.trim().is_empty() {
            "USB disk"
        } else {
            self.name.trim()
        };
        format!("{name}, {:.1} GB ({})", self.bytes as f64 / 1e9, self.id)
    }

    /// What else tells this stick apart, for the list and the question
    /// before erasing (the owner's rule of 23 Nov 2026: show the disk's
    /// location, label, size and model, then confirm): the drives on it,
    /// and where it is plugged in.
    pub fn details(&self) -> Vec<String> {
        let mut out = vec![if self.drives.is_empty() {
            "On it now: no drive this computer shows".to_string()
        } else {
            format!(
                "On it now: {}",
                self.drives
                    .iter()
                    .map(Drive::describe)
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        }];
        if !self.place.is_empty() {
            out.push(format!("Plugged in at: {}", self.place));
        }
        out
    }
}

/// Test builds only: with the `disk-image-tests` feature and
/// `MPFREE_STICK_TEST_DISK_IMAGES=1`, disks the system itself calls disk
/// images (a Linux loop device with a backing file, a macOS "Disk Image", a
/// Windows "File Backed Virtual" disk) are listed beside the USB disks, so
/// CI can write a whole stick through each system's real disk code without
/// a USB stick. A build without the feature never reads the variable, so a
/// released installer lists USB disks only.
pub fn test_images() -> bool {
    cfg!(feature = "disk-image-tests")
        && std::env::var_os("MPFREE_STICK_TEST_DISK_IMAGES").is_some_and(|v| v == "1")
}

/// How full a mounted drive is: (bytes used, size).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(clippy::unnecessary_cast)] // the field types differ between Linux and macOS
fn usage(at: &str) -> Option<(u64, u64)> {
    let path = std::ffi::CString::new(at).ok()?;
    // SAFETY: a valid C string, and a zeroed struct for statvfs to fill.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let size = s.f_blocks as u64 * s.f_frsize as u64;
    let free = s.f_bfree as u64 * s.f_frsize as u64;
    (size > 0).then(|| (size - free.min(size), size))
}

/// Whether `dev` is `disk` itself or one of its partitions: `/dev/sdb1` of
/// `/dev/sdb`, `/dev/loop0p1` of `/dev/loop0` (a disk whose name ends in a
/// digit numbers its partitions after a `p`), never `/dev/loop10` of
/// `/dev/loop1`.
#[cfg(any(target_os = "linux", test))]
fn part_of(disk: &str, dev: &str) -> bool {
    let Some(rest) = dev.strip_prefix(disk) else {
        return false;
    };
    let number = if disk.ends_with(|c: char| c.is_ascii_digit()) {
        match rest.strip_prefix('p') {
            Some(n) if !n.is_empty() => n,
            _ => return rest.is_empty(),
        }
    } else {
        rest
    };
    number.chars().all(|c| c.is_ascii_digit())
}

/// udev's escaped link names (`/dev/disk/by-label/USB\x20DISK`) as text.
#[cfg(any(target_os = "linux", test))]
fn unescape_udev(name: &str) -> String {
    let b = name.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && b.get(i + 1) == Some(&b'x') && i + 4 <= b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 2..i + 4])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The USB port a disk hangs from, out of its sysfs path:
/// `/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host6/...` is
/// port `2-1` (bus 2, port 1; `1-1.4` is port 4 of a hub in port 1-1).
#[cfg(any(target_os = "linux", test))]
fn usb_port(sys_path: &str) -> Option<&str> {
    sys_path.split('/').rev().find(|c| {
        c.split_once('-').is_some_and(|(bus, port)| {
            !bus.is_empty()
                && bus.chars().all(|ch| ch.is_ascii_digit())
                && !port.is_empty()
                && port
                    .split('.')
                    .all(|p| !p.is_empty() && p.chars().all(|ch| ch.is_ascii_digit()))
        })
    })
}

/// The Windows list's lines (see its `list`): disks, each followed by its
/// volumes.
#[cfg(any(windows, test))]
fn parse_list(text: &str) -> Vec<DiskInfo> {
    let mut out: Vec<DiskInfo> = Vec::new();
    for l in text.lines().map(|l| l.trim_end_matches(['\r', '\n'])) {
        if let Some(v) = l.strip_prefix("v|") {
            let mut f = v.splitn(5, '|');
            let (Some(n), Some(letter), Some(size), Some(free), label) =
                (f.next(), f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let Some(d) = out
                .iter_mut()
                .find(|d| d.id == format!(r"\\.\PhysicalDrive{n}"))
            else {
                continue;
            };
            let letter = letter.trim_matches(|c: char| c == '\0' || c.is_whitespace());
            let label = label.unwrap_or("").trim_matches('\0').trim().to_string();
            let at = if letter.is_empty() {
                String::new()
            } else {
                format!("{letter}:")
            };
            if label.is_empty() && at.is_empty() {
                continue;
            }
            let used = match (size.trim().parse::<u64>(), free.trim().parse::<u64>()) {
                (Ok(size), Ok(free)) if size > 0 => Some((size - free.min(size), size)),
                _ => None,
            };
            d.drives.push(Drive { label, at, used });
            continue;
        }
        let mut f = l.trim().splitn(6, '|');
        let Some(n) = f.next().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let (Some(bytes), Some(sector), Some(m), Some(location)) = (
            f.next().and_then(|b| b.parse().ok()),
            f.next(),
            f.next(),
            f.next(),
        ) else {
            continue;
        };
        out.push(DiskInfo {
            id: format!(r"\\.\PhysicalDrive{n}"),
            bytes,
            sector: sector.parse().unwrap_or(512),
            mpfree: m == "True",
            place: windows_place(location),
            name: f.next().unwrap_or("").to_string(),
            mounted: Vec::new(),
            drives: Vec::new(),
        });
    }
    out
}

/// Windows' location of a disk, made short where it is a USB path:
/// `PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(2)#USB(4)#USBMSC` is `USB port 2-4`.
/// Anything else is shown as Windows gives it.
#[cfg(any(windows, test))]
fn windows_place(location: &str) -> String {
    let ports: Vec<&str> = location
        .split('#')
        .filter_map(|seg| seg.strip_prefix("USB(")?.strip_suffix(')'))
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .collect();
    if ports.is_empty() {
        location.trim().to_string()
    } else {
        format!("USB port {}", ports.join("-"))
    }
}

/// A system program, by its full path where the system has one fixed, so a
/// program of the same name in the creator's own folder (Downloads) or on
/// `PATH` is never run with administrator rights.
fn command(cmd: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // The window is a GUI program with no console: without this, each
        // call (the disk list every few seconds) flashes a console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

fn run(cmd: &str, args: &[&str]) -> io::Result<String> {
    let out = command(cmd)
        .args(args)
        .output()
        .map_err(|e| io::Error::new(e.kind(), format!("{cmd}: {e}")))?;
    if !out.status.success() {
        return Err(bad(format!(
            "{cmd} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The USB disks there are now.
pub fn list() -> io::Result<Vec<DiskInfo>> {
    imp::list()
}

/// A stick opened for reading or writing. Reads and writes may be at any
/// offset and length: where the system needs whole sectors they are read
/// around and written back.
pub struct OpenDisk {
    pub info: DiskInfo,
    file: File,
    /// The alignment the system's raw device needs (1: none).
    align: u64,
    #[cfg(windows)]
    _locks: Vec<File>,
}

impl OpenDisk {
    /// Lets the system see the new partitions (best effort).
    pub fn finish(self) -> io::Result<()> {
        sync_disk(&self.file)?;
        let info = self.info.clone();
        drop(self);
        imp::reread(&info);
        Ok(())
    }
}

/// Flushes what was written to a disk. On macOS `sync_all` also asks the
/// drive to empty its own write cache (F_FULLFSYNC), which a device may
/// refuse: a disk image attached by hdiutil does, with ENOTTY (installer-disks
/// run, 30 Nov). The writes have already gone to the device through the raw
/// node by then, so a plain fsync is all that is left to do.
fn sync_disk(file: &File) -> io::Result<()> {
    match file.sync_all() {
        #[cfg(target_os = "macos")]
        Err(e)
            if matches!(
                e.raw_os_error(),
                Some(libc::ENOTTY | libc::ENOTSUP | libc::EINVAL)
            ) =>
        {
            use std::os::fd::AsRawFd;
            // SAFETY: the descriptor is valid for as long as `file` is.
            if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }
        r => r,
    }
}

/// Opens a USB stick (an `id` from [`list`]) for reading.
pub fn open_read(id: &str) -> io::Result<OpenDisk> {
    let info = find(id)?;
    imp::open(info, false)
}

/// Opens a USB stick (an `id` from [`list`]) for writing, unmounting
/// whatever the system mounted from it.
pub fn open_write(id: &str) -> io::Result<OpenDisk> {
    let info = find(id)?;
    if info.sector != 512 {
        return Err(bad(format!(
            "{} has {}-byte sectors; MPFree's stick needs 512-byte sectors (another stick will do)",
            info.describe(),
            info.sector
        )));
    }
    imp::open(info, true)
}

/// The one USB disk holding an MPFree stick (a partition named
/// `mpfree-test-root`, or `mpfree-test-root-off`), for the commands that take `--device mpfree`.
/// Reading the partition tables needs the rights to read disks.
pub fn find_mpfree() -> io::Result<String> {
    let mut found = Vec::new();
    for d in list()? {
        let Ok(disk) = imp::open(d.clone(), false) else {
            continue;
        };
        if mpfree_diskimage::gpt::read(&disk).is_ok_and(|t| crate::stick::root_part(&t).is_some()) {
            found.push(d);
        }
    }
    match found.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => Err(bad(
            "no MPFree stick found among the USB disks (put it in, or name it with --device)",
        )),
        many => Err(bad(format!(
            "more than one MPFree stick is in ({}); name one with --device",
            many.iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

fn find(id: &str) -> io::Result<DiskInfo> {
    list()?.into_iter().find(|d| d.id == id).ok_or_else(|| {
        bad(format!(
            "{id} is not a USB disk this computer has now; only USB sticks are written (see the list of disks)"
        ))
    })
}

fn align_range(offset: u64, len: usize, align: u64) -> (u64, usize) {
    let start = offset / align * align;
    let end = (offset + len as u64).div_ceil(align) * align;
    (start, (end - start) as usize)
}

impl ReadAt for OpenDisk {
    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        if self.align <= 1
            || (offset.is_multiple_of(self.align) && (buf.len() as u64).is_multiple_of(self.align))
        {
            return self.file.read_at(buf, offset);
        }
        let (start, len) = align_range(offset, buf.len(), self.align);
        let mut tmp = vec![0u8; len];
        self.file.read_at(&mut tmp, start)?;
        let at = (offset - start) as usize;
        buf.copy_from_slice(&tmp[at..at + buf.len()]);
        Ok(())
    }
}

impl WriteAt for OpenDisk {
    fn write_at(&self, buf: &[u8], offset: u64) -> io::Result<()> {
        if self.align <= 1
            || (offset.is_multiple_of(self.align) && (buf.len() as u64).is_multiple_of(self.align))
        {
            return self.file.write_at(buf, offset);
        }
        let (start, len) = align_range(offset, buf.len(), self.align);
        let mut tmp = vec![0u8; len];
        self.file.read_at(&mut tmp, start)?;
        let at = (offset - start) as usize;
        tmp[at..at + buf.len()].copy_from_slice(buf);
        self.file.write_at(&tmp, start)
    }
}

impl crate::stick::Disk for OpenDisk {
    /// Writes everything out to the stick, and lets go of what the system
    /// keeps of it in memory, so the read-back that follows reads the stick
    /// itself (Linux reads a disk through its page cache; macOS's raw device
    /// and Windows' physical drive are read directly).
    fn sync(&self) -> io::Result<()> {
        sync_disk(&self.file)?;
        imp::drop_cache(&self.file);
        Ok(())
    }
}

/// The value after `<key>KEY</key>` in a macOS property list: the text of
/// the next `<string>` or `<integer>`, or "true"/"false".
pub fn plist_value(plist: &str, key: &str) -> Option<String> {
    let at = plist.find(&format!("<key>{key}</key>"))? + key.len() + 11;
    let rest = plist[at..].trim_start();
    for b in ["true", "false"] {
        if rest.starts_with(&format!("<{b}/>")) {
            return Some(b.to_string());
        }
    }
    for tag in ["string", "integer"] {
        if let Some(r) = rest.strip_prefix(&format!("<{tag}>")) {
            return r
                .split_once(&format!("</{tag}>"))
                .map(|(v, _)| v.to_string());
        }
    }
    None
}

/// The strings of the array after `<key>KEY</key>`.
pub fn plist_strings(plist: &str, key: &str) -> Vec<String> {
    let Some(at) = plist.find(&format!("<key>{key}</key>")) else {
        return Vec::new();
    };
    let rest = &plist[at..];
    let Some(end) = rest.find("</array>") else {
        return Vec::new();
    };
    rest[..end]
        .split("<string>")
        .skip(1)
        .filter_map(|s| s.split_once("</string>").map(|(v, _)| v.to_string()))
        .collect()
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::os::unix::fs::OpenOptionsExt;

    /// Where the computer runs from: a disk with one of these mounted is never listed.
    const SYSTEM_MOUNTS: &[&str] = &["/", "/boot", "/boot/efi", "/efi", "/home", "/usr", "/var"];

    fn read(path: &str) -> String {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    fn mounts() -> Vec<(String, String)> {
        let text = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        let mut out: Vec<(String, String)> = text
            .lines()
            .filter_map(|l| {
                let mut f = l.split(' ');
                Some((f.next()?.to_string(), f.next()?.replace("\\040", " ")))
            })
            .collect();
        // Swap in use counts as the system's.
        for l in std::fs::read_to_string("/proc/swaps")
            .unwrap_or_default()
            .lines()
            .skip(1)
        {
            if let Some(dev) = l.split_whitespace().next() {
                out.push((dev.to_string(), "/".to_string()));
            }
        }
        out
    }

    fn holds(disk: &str, dev: &str) -> bool {
        // /dev/sdb1, and links such as /dev/disk/by-uuid/... resolved.
        let real = std::fs::canonicalize(dev)
            .map(|p| p.display().to_string())
            .unwrap_or(dev.to_string());
        part_of(disk, &real)
    }

    /// Each named drive's device and name, from udev's links in
    /// /dev/disk/by-label (readable by anyone).
    fn labels() -> Vec<(String, String)> {
        let Ok(rd) = std::fs::read_dir("/dev/disk/by-label") else {
            return Vec::new();
        };
        rd.flatten()
            .filter_map(|e| {
                let dev = std::fs::canonicalize(e.path()).ok()?.display().to_string();
                Some((dev, unescape_udev(&e.file_name().to_string_lossy())))
            })
            .collect()
    }

    /// The drives on disk `name` (`sdb`): each partition (or the whole disk,
    /// formatted without a table) that has a name or is mounted.
    fn drives(name: &str, mounted: &[(String, String)], labels: &[(String, String)]) -> Vec<Drive> {
        let sys = format!("/sys/block/{name}");
        let mut parts: Vec<String> = std::fs::read_dir(&sys)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|p| p != name && part_of(name, p))
            .collect();
        parts.sort_by_key(|p| {
            let n: String = p.chars().rev().take_while(|c| c.is_ascii_digit()).collect();
            n.chars()
                .rev()
                .collect::<String>()
                .parse::<u32>()
                .unwrap_or(0)
        });
        parts.insert(0, name.to_string());
        parts
            .into_iter()
            .filter_map(|p| {
                let dev = format!("/dev/{p}");
                let label = labels
                    .iter()
                    .find(|(d, _)| *d == dev)
                    .map(|(_, l)| l.clone())
                    .unwrap_or_default();
                let at = mounted
                    .iter()
                    .find(|(d, _)| {
                        std::fs::canonicalize(d).is_ok_and(|r| r.display().to_string() == dev)
                            || *d == dev
                    })
                    .map(|(_, m)| m.clone())
                    .unwrap_or_default();
                if label.is_empty() && at.is_empty() {
                    return None;
                }
                let used = if at.is_empty() { None } else { usage(&at) };
                Some(Drive { label, at, used })
            })
            .collect()
    }

    pub fn list() -> io::Result<Vec<DiskInfo>> {
        let mut out = Vec::new();
        let all = mounts();
        let labels = labels();
        let images = test_images();
        for e in std::fs::read_dir("/sys/block")? {
            let name = e?.file_name().to_string_lossy().into_owned();
            let sys = format!("/sys/block/{name}");
            let real = std::fs::canonicalize(&sys)
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let usb = name.starts_with("sd")
                && name[2..].chars().all(|c| c.is_ascii_lowercase())
                && real.contains("/usb");
            // A loop device with a file behind it, only for the tests (test_images).
            let image = images
                && name.starts_with("loop")
                && name[4..].chars().all(|c| c.is_ascii_digit())
                && !read(&format!("{sys}/loop/backing_file")).is_empty();
            if !usb && !image {
                continue;
            }
            let id = format!("/dev/{name}");
            let mounted: Vec<(String, String)> =
                all.iter().filter(|(d, _)| holds(&id, d)).cloned().collect();
            if mounted
                .iter()
                .any(|(_, m)| SYSTEM_MOUNTS.contains(&m.as_str()))
            {
                continue;
            }
            let sectors: u64 = read(&format!("{sys}/size")).parse().unwrap_or(0);
            if sectors == 0 {
                continue; // a card reader with no card
            }
            // Its partitions' names (sysfs, readable by anyone).
            let mpfree = std::fs::read_dir(&sys)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(&name))
                .any(|e| {
                    let u = read(&format!("{}/uevent", e.path().display()));
                    u.lines().any(|l| {
                        l == format!("PARTNAME={}", crate::stick::ROOT_NAME)
                            || l == format!("PARTNAME={}", crate::stick::ROOT_OFF_NAME)
                    })
                });
            out.push(DiskInfo {
                id,
                name: if image {
                    "Disk image".to_string()
                } else {
                    format!(
                        "{} {}",
                        read(&format!("{sys}/device/vendor")),
                        read(&format!("{sys}/device/model"))
                    )
                },
                bytes: sectors * 512,
                sector: read(&format!("{sys}/queue/logical_block_size"))
                    .parse()
                    .unwrap_or(512),
                drives: drives(&name, &mounted, &labels),
                place: if image {
                    format!("disk image {}", read(&format!("{sys}/loop/backing_file")))
                } else {
                    usb_port(&real)
                        .map(|p| format!("USB port {p}"))
                        .unwrap_or_default()
                },
                mounted: mounted
                    .into_iter()
                    .map(|(d, m)| format!("{d} on {m}"))
                    .collect(),
                mpfree,
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    pub fn open(info: DiskInfo, write: bool) -> io::Result<OpenDisk> {
        if write {
            for (dev, _) in mounts().into_iter().filter(|(d, _)| holds(&info.id, d)) {
                run("umount", &[&dev])?;
            }
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            // Exclusive: fails while anything still has a partition of it mounted.
            .custom_flags(if write { libc::O_EXCL } else { 0 })
            .open(&info.id)
            .map_err(|e| match e.kind() {
                io::ErrorKind::PermissionDenied => {
                    io::Error::new(e.kind(), format!("{}: needs root ({e})", info.id))
                }
                _ => io::Error::new(
                    e.kind(),
                    format!("{}: {e} (is something still using the stick?)", info.id),
                ),
            })?;
        Ok(OpenDisk {
            info,
            file,
            align: 1,
        })
    }

    pub fn reread(info: &DiskInfo) {
        let _ = run("blockdev", &["--rereadpt", &info.id]);
        let _ = run("udevadm", &["settle", "--timeout=10"]);
    }

    /// Drops the disk's pages from the page cache (they are clean after
    /// `sync_all`), so the next read comes from the stick.
    pub fn drop_cache(file: &File) {
        use std::os::unix::io::AsRawFd;
        // SAFETY: a valid descriptor for the file's lifetime; offset 0 and
        // length 0 mean the whole file.
        unsafe {
            libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED);
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;

    const DISKUTIL: &str = "/usr/sbin/diskutil";

    pub fn list() -> io::Result<Vec<DiskInfo>> {
        let images = test_images();
        // Disk images are not "physical": the tests' switch lists every disk
        // and keeps the images by their protocol below.
        let all = if images {
            run(DISKUTIL, &["list", "-plist"])?
        } else {
            run(DISKUTIL, &["list", "-plist", "external", "physical"])?
        };
        let mut out = Vec::new();
        for disk in plist_strings(&all, "WholeDisks") {
            if !disk.starts_with("disk") || !disk[4..].chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let info = run(DISKUTIL, &["info", "-plist", &disk])?;
            let protocol = plist_value(&info, "BusProtocol");
            let usb = plist_value(&info, "Internal").as_deref() == Some("false")
                && protocol.as_deref() == Some("USB");
            let image = images && protocol.as_deref() == Some("Disk Image");
            if !usb && !image {
                continue;
            }
            // Its partitions; the setup partition's FAT label, MPFREE, among its volumes.
            let parts = run(DISKUTIL, &["list", "-plist", &disk]).unwrap_or_default();
            let mpfree = parts.contains(&format!("<string>{}</string>", crate::stick::SETUP_LABEL));
            out.push(DiskInfo {
                id: format!("/dev/{disk}"),
                name: if image {
                    "Disk image".to_string()
                } else {
                    plist_value(&info, "MediaName").unwrap_or_default()
                },
                bytes: plist_value(&info, "TotalSize")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
                sector: plist_value(&info, "DeviceBlockSize")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(512),
                mounted: Vec::new(),
                mpfree,
                drives: drives(&disk, &parts),
                // The port isn't in diskutil's answer; Jay's Mac round (W2) shows what is.
                place: if image {
                    "disk image".into()
                } else {
                    String::new()
                },
            });
        }
        Ok(out)
    }

    /// The named or mounted drives among a disk's partitions (`diskN`'s
    /// `diskNsM`), from `diskutil info`, which needs no password.
    fn drives(disk: &str, parts: &str) -> Vec<Drive> {
        plist_strings(parts, "AllDisks")
            .into_iter()
            .filter(|p| p.as_str() != disk && p.starts_with(disk))
            .filter_map(|p| {
                let info = run(DISKUTIL, &["info", "-plist", &p]).ok()?;
                let label = plist_value(&info, "VolumeName").unwrap_or_default();
                let at = plist_value(&info, "MountPoint").unwrap_or_default();
                if label.is_empty() && at.is_empty() {
                    return None;
                }
                let used = if at.is_empty() { None } else { usage(&at) };
                Some(Drive { label, at, used })
            })
            .collect()
    }

    pub fn open(info: DiskInfo, write: bool) -> io::Result<OpenDisk> {
        if write {
            // Spotlight or a Finder window can keep a volume busy for a moment;
            // the stick is about to be written whole, so the second try forces.
            if run(DISKUTIL, &["unmountDisk", &info.id]).is_err() {
                run(DISKUTIL, &["unmountDisk", "force", &info.id]).map_err(|e| {
                    bad(format!(
                        "could not unmount {}: {e} (close any window showing the stick)",
                        info.id
                    ))
                })?;
            }
        }
        // The raw device: much faster, and needs whole sectors.
        let raw = info.id.replacen("/dev/disk", "/dev/rdisk", 1);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(&raw)
            .map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("{raw}: {e} (the installer needs your password to write a stick)"),
                )
            })?;
        let align = info.sector.max(512);
        Ok(OpenDisk { info, file, align })
    }

    pub fn reread(_info: &DiskInfo) {}

    pub fn drop_cache(_file: &File) {}
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Ioctl::{FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME};
    use windows_sys::Win32::System::IO::DeviceIoControl;

    /// Windows PowerShell, from the system folder, never from `PATH` or
    /// the creator's own folder.
    fn powershell(script: &str) -> io::Result<String> {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let exe =
            std::path::Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        run(
            &exe.to_string_lossy(),
            &["-NoProfile", "-NonInteractive", "-Command", script],
        )
    }

    pub fn list() -> io::Result<Vec<DiskInfo>> {
        // One line per disk (number|size|sector|MPFREE?|location|name, a
        // test's disk image named "Disk image"), then
        // one per volume on it (v|number|letter|size|free|label); the free
        // text last on each line. Get-Disk and Get-Volume need no
        // administrator rights.
        let text = powershell(&format!(
            "$t = ${images}; \
             Get-Disk | Where-Object {{ ($_.BusType -eq 'USB' -or ($t -and ([string]$_.BusType) -match '^File ?Backed ?Virtual$')) \
             -and -not $_.IsBoot -and -not $_.IsSystem }} | ForEach-Object {{ $d = $_; \
             $v = @(Get-Partition -DiskNumber $d.Number -ErrorAction SilentlyContinue | Get-Volume -ErrorAction SilentlyContinue); \
             $m = [bool]($v | Where-Object {{ $_.FileSystemLabel -eq 'MPFREE' }}); \
             $n = if (([string]$d.BusType) -match '^File ?Backed ?Virtual$') {{ 'Disk image' }} else {{ $d.FriendlyName }}; \
             '{{0}}|{{1}}|{{2}}|{{3}}|{{4}}|{{5}}' -f $d.Number, $d.Size, $d.LogicalSectorSize, $m, $d.Location, $n; \
             foreach ($x in $v) {{ 'v|{{0}}|{{1}}|{{2}}|{{3}}|{{4}}' -f $d.Number, $x.DriveLetter, $x.Size, $x.SizeRemaining, $x.FileSystemLabel }} }}",
            images = if test_images() { "true" } else { "false" }
        ))?;
        Ok(parse_list(&text))
    }

    fn number(info: &DiskInfo) -> io::Result<u32> {
        info.id
            .strip_prefix(r"\\.\PhysicalDrive")
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| bad(format!("{} is not a disk number", info.id)))
    }

    fn ioctl(f: &File, code: u32) -> io::Result<()> {
        let mut n = 0u32;
        // SAFETY: a valid handle for the file's lifetime, no in or out buffers.
        let ok = unsafe {
            DeviceIoControl(
                f.as_raw_handle() as _,
                code,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut n,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn open(info: DiskInfo, write: bool) -> io::Result<OpenDisk> {
        let mut locks = Vec::new();
        if write {
            let n = number(&info)?;
            // A stick with no partitions (wiped, or never set up) has no
            // volumes to lock. Get-Partition then reports an error, and
            // PowerShell's exit code follows the last statement only, so
            // the partitions are fetched first and the disk itself must exist.
            let paths = powershell(&format!(
                "$null = Get-Disk -Number {n} -ErrorAction Stop; \
                 $p = @(Get-Partition -DiskNumber {n} -ErrorAction SilentlyContinue); \
                 $p | ForEach-Object {{ $_.AccessPaths }} | Where-Object {{ $_ -like '\\\\?\\Volume*' }}"
            ))?;
            for p in paths
                .lines()
                .map(|l| l.trim().trim_end_matches('\\'))
                .filter(|l| !l.is_empty())
            {
                let v = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(p)
                    .map_err(|e| io::Error::new(e.kind(), format!("{p}: {e}")))?;
                ioctl(&v, FSCTL_LOCK_VOLUME).map_err(|e| {
                    bad(format!(
                        "could not lock {p}: {e} (close any window showing the stick)"
                    ))
                })?;
                ioctl(&v, FSCTL_DISMOUNT_VOLUME)
                    .map_err(|e| bad(format!("could not dismount {p}: {e}")))?;
                locks.push(v);
            }
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(&info.id)
            .map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!(
                        "{}: {e} (the installer needs to run as administrator)",
                        info.id
                    ),
                )
            })?;
        let align = info.sector.max(512);
        Ok(OpenDisk {
            info,
            file,
            align,
            _locks: locks,
        })
    }

    pub fn reread(info: &DiskInfo) {
        if let Ok(n) = number(info) {
            let _ = powershell(&format!("Update-Disk -Number {n}"));
        }
    }

    pub fn drop_cache(_file: &File) {}
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    use super::*;

    pub fn list() -> io::Result<Vec<DiskInfo>> {
        Ok(Vec::new())
    }

    pub fn open(info: DiskInfo, _write: bool) -> io::Result<OpenDisk> {
        Err(bad(format!("{}: this system is not supported", info.id)))
    }

    pub fn reread(_info: &DiskInfo) {}

    pub fn drop_cache(_file: &File) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_macos_property_lists() {
        let p = "<dict>\n\t<key>WholeDisks</key>\n\t<array>\n\t\t<string>disk4</string>\n\t\t<string>disk5</string>\n\t</array>\n\
                 \t<key>Internal</key>\n\t<false/>\n\t<key>TotalSize</key>\n\t<integer>31004295168</integer>\n\
                 \t<key>MediaName</key>\n\t<string>SanDisk Ultra</string>\n</dict>";
        assert_eq!(plist_strings(p, "WholeDisks"), ["disk4", "disk5"]);
        assert_eq!(plist_value(p, "Internal").as_deref(), Some("false"));
        assert_eq!(plist_value(p, "TotalSize").as_deref(), Some("31004295168"));
        assert_eq!(
            plist_value(p, "MediaName").as_deref(),
            Some("SanDisk Ultra")
        );
        assert_eq!(plist_value(p, "Missing"), None);
    }

    #[test]
    fn tells_a_stick_apart_by_its_drives_and_port() {
        let mut d = DiskInfo {
            id: "/dev/sdb".into(),
            name: "Kingston DataTraveler 3.0".into(),
            bytes: 31_004_295_168,
            sector: 512,
            mounted: Vec::new(),
            mpfree: false,
            drives: Vec::new(),
            place: String::new(),
        };
        assert_eq!(
            d.describe(),
            "Kingston DataTraveler 3.0, 31.0 GB (/dev/sdb)"
        );
        assert_eq!(d.details(), ["On it now: no drive this computer shows"]);
        d.drives = vec![
            Drive {
                label: "USB DISK".into(),
                at: "E:".into(),
                used: Some((14_200_000_000, 31_000_000_000)),
            },
            Drive {
                label: String::new(),
                at: "/media/jay/1234-ABCD".into(),
                used: None,
            },
            Drive {
                label: "MPFREE".into(),
                at: String::new(),
                used: None,
            },
        ];
        d.place = "USB port 2-1".into();
        assert_eq!(
            d.details(),
            [
                "On it now: USB DISK (E:), 14.2 of 31.0 GB used; a drive with no name (/media/jay/1234-ABCD); MPFREE",
                "Plugged in at: USB port 2-1",
            ]
        );
    }

    #[test]
    fn finds_partitions_labels_and_ports_as_linux_names_them() {
        assert!(part_of("/dev/sdb", "/dev/sdb"));
        assert!(part_of("/dev/sdb", "/dev/sdb1"));
        assert!(part_of("/dev/sdb", "/dev/sdb12"));
        assert!(!part_of("/dev/sdb", "/dev/sdba1"));
        assert!(!part_of("/dev/sdb", "/dev/sdc1"));
        assert!(part_of("/dev/loop1", "/dev/loop1"));
        assert!(part_of("/dev/loop1", "/dev/loop1p2"));
        assert!(!part_of("/dev/loop1", "/dev/loop10"));
        assert!(!part_of("/dev/loop1", "/dev/loop1p"));
        assert!(part_of("sdb", "sdb4"));
        assert!(!part_of("sdb", "device"));
        assert_eq!(unescape_udev(r"USB\x20DISK"), "USB DISK");
        assert_eq!(unescape_udev(r"a\x2fb"), "a/b");
        assert_eq!(unescape_udev(r"MPFREE"), "MPFREE");
        assert_eq!(unescape_udev(r"odd\x2"), r"odd\x2");
        assert_eq!(unescape_udev("caf\\xc3\\xa9"), "café");
        assert_eq!(
            usb_port("/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host6/target6:0:0/6:0:0:0/block/sdb"),
            Some("2-1")
        );
        assert_eq!(
            usb_port("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-1/1-1.4/1-1.4:1.0/host7/target7:0:0/7:0:0:0/block/sdc"),
            Some("1-1.4")
        );
        assert_eq!(usb_port("/sys/devices/virtual/block/loop0"), None);
    }

    #[test]
    fn reads_the_windows_disk_list() {
        let text = "2|31004295168|512|False|PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(2)#USB(4)#USBMSC|SanDisk Ultra|x\r\n\
                    v|2|E|31000000000|16800000000|USB DISK\r\n\
                    v|2|\0|0|0|\r\n\
                    3|62026416128|512|True|Integrated : Adapter 0 : Port 0|PNY USB 3.2.1 FD\r\n\
                    v|3||134217728|100000000|MPFREE\r\n\
                    v|9|F|1|1|NOT MINE\r\n\
                    not a line\r\n";
        let l = parse_list(text);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].id, r"\\.\PhysicalDrive2");
        assert_eq!(l[0].name, "SanDisk Ultra|x");
        assert_eq!(l[0].bytes, 31_004_295_168);
        assert!(!l[0].mpfree);
        assert_eq!(l[0].place, "USB port 2-4");
        assert_eq!(
            l[0].drives,
            [Drive {
                label: "USB DISK".into(),
                at: "E:".into(),
                used: Some((14_200_000_000, 31_000_000_000)),
            }]
        );
        assert!(l[1].mpfree);
        assert_eq!(l[1].place, "Integrated : Adapter 0 : Port 0");
        assert_eq!(l[1].drives.len(), 1);
        assert_eq!(l[1].drives[0].label, "MPFREE");
        assert_eq!(l[1].drives[0].at, "");
        assert_eq!(windows_place(""), "");
    }

    #[test]
    fn unaligned_reads_and_writes_go_through_whole_sectors() {
        assert_eq!(align_range(700, 100, 512), (512, 512));
        assert_eq!(align_range(500, 100, 512), (0, 1024));
        let path = std::env::temp_dir().join(format!("mpfree-disks-test-{}", std::process::id()));
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        f.set_len(4096).unwrap();
        let d = OpenDisk {
            info: DiskInfo {
                id: "test".into(),
                name: String::new(),
                bytes: 4096,
                sector: 512,
                mounted: Vec::new(),
                mpfree: false,
                drives: Vec::new(),
                place: String::new(),
            },
            file: f,
            align: 512,
            #[cfg(windows)]
            _locks: Vec::new(),
        };
        d.write_at(b"hello", 510).unwrap();
        let mut b = [0u8; 7];
        d.read_at(&mut b, 509).unwrap();
        assert_eq!(&b, b"\0hello\0");
        let _ = std::fs::remove_file(&path);
    }
}
