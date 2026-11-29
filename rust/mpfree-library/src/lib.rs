//! The user's library: projects, samples, kits, instrument presets,
//! patterns and recordings on
//! the test stick, and the Trash.
//!
//! It lives in `library/` inside the data folder the app is given with
//! `--data` (on the MPC, the stick's MPFREE-DATA partition at
//! `/run/mpfree-data`; see the storage spec's "Proposed" section). The
//! store's `settings/` and `files/` sit beside it, untouched.
//!
//! ```text
//! library/
//!   Projects/  Samples/  Kits/  Instruments/  Patterns/  Recordings/
//!   Instruments/<engine>/<name>.preset                    user presets
//!   .trash/<id>/<name>  .trash/<id>/origin.txt           deleted items
//! ```
//!
//! - **Nothing outside `library/` is ever written,** and nothing is reached
//!   through a symbolic link: a [`Loc`] is a place plus checked names
//!   ([`valid_name`]), never a typed path, and every folder on the way is
//!   checked to be a real folder before anything is read or written.
//! - **Whole or nothing:** a copied file is written to `NAME.part`, synced
//!   and renamed; a copied folder is built under a hidden name and renamed.
//!   A copy that is cut off leaves no half file under a real name.
//! - **Delete goes to the Trash** ([`Library::delete`]), from which an item
//!   can be put back ([`Library::restore`]) until the Trash is emptied.
//! - **Off the UI and audio threads:** [`Worker`] runs every operation on
//!   one thread named `mpfree-library` and hands back what happened.
//! - **On the SD card only its `MPFree` folder changes** ([`Place::Card`]):
//!   while the pad player has the card open ([`Library::set_card`]), its
//!   folders are listed and its files read and copied out like a place's.
//!   Only while it is open for saving ([`Library::set_card_saves`]: the
//!   write window, the SD card plan's B3) can anything inside its
//!   [`CARD_FOLDER`] be made, copied in, renamed, moved or deleted, and
//!   never that folder itself or anything else on the card. The card has
//!   no Trash: a delete there is for good ([`Library::delete_for_good`],
//!   asked first), and a move there is a copy, synced, then the original
//!   deleted ([`Library::move_to`]), until Akai's kernel's exFAT move is
//!   checked.

#![forbid(unsafe_code)]

pub mod audio;
pub mod kit;
pub mod manifest;
pub mod name;
pub mod preflight;
pub mod preset;
pub mod project;
pub mod sets;
pub mod worker;

pub use audio::{read_info, AudioFormat, AudioInfo};
pub use kit::KIT_FILE;
pub use manifest::{Check, Manifest, ManifestDone, MANIFEST_FILE};
pub use name::{clean_name, natural_cmp, unique_folder_name, unique_name, valid_name};
pub use preset::{preset_name, PresetSave, MAX_PRESET_TEXT, PRESET_EXT};
pub use project::{FellBack, Meta, NewSample, Opened, Part, SampleData, Saved, Snapshot, Version};
pub use sets::{
    Ends, Found, Need, Set, SetSong, ShowMedia, SongCheck, Soundcheck, Starts, SET_EXT,
};
pub use worker::{Done, Job, Outcome, Worker};

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// The folder inside the data folder.
pub const LIBRARY: &str = "library";
/// The Trash's folder inside the library.
pub const TRASH: &str = ".trash";
/// Engines' work folders inside the library ([`Library::work_dir`]).
pub const WORK: &str = ".work";
/// The largest file the library copies.
pub const MAX_FILE: u64 = 2 << 30;
/// The most entries a folder listing returns.
pub const MAX_LIST: usize = 5000;
/// A folder of more entries than this is listed without reading each
/// file's size and time ([`Library::list`]).
pub const QUICK_LIST: usize = 300;
/// The most folders one search looks in.
pub const MAX_SEARCH_FOLDERS: usize = 4000;
/// How deep a search goes below a place.
pub const MAX_SEARCH_DEPTH: usize = 16;
/// A project folder holds this file (written by `mpfree-project`).
pub const PROJECT_FILE: &str = "project.txt";
/// The SD card's own folder, at its top: the one place on it that changes
/// (the write window's writable folder, the SD card plan's layout A).
pub const CARD_FOLDER: &str = "MPFree";

/// The library's top-level places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Projects,
    /// Set lists (live shows B1), one `.set` file each ([`sets`]).
    Sets,
    Samples,
    Kits,
    /// User presets, one folder per engine by its display name
    /// (`Instruments/FM/Glass bell.preset`). The synth thread's
    /// `mpfree-instruments` writes and reads the preset text.
    Instruments,
    Patterns,
    Recordings,
    Trash,
    /// The SD card, while it is open (the hardware page's step S1: the
    /// card mounted read only, and since S2b's write window, its
    /// [`CARD_FOLDER`] writable). Not in `library/`:
    /// [`Library::set_card`] gives its folder, and only its `MPFree`
    /// folder is ever written, while [`Library::set_card_saves`] says so.
    Card,
}

impl Place {
    /// The places a person keeps things in, in the order the browser lists
    /// them (the Trash is apart).
    pub const ALL: [Place; 7] = [
        Place::Projects,
        Place::Sets,
        Place::Samples,
        Place::Kits,
        Place::Instruments,
        Place::Patterns,
        Place::Recordings,
    ];

    /// Its folder's name in `library/`.
    pub fn folder(self) -> &'static str {
        match self {
            Place::Projects => "Projects",
            Place::Sets => "Sets",
            Place::Samples => "Samples",
            Place::Kits => "Kits",
            Place::Instruments => "Instruments",
            Place::Patterns => "Patterns",
            Place::Recordings => "Recordings",
            Place::Trash => TRASH,
            // Not a folder of the library's: never joined to its root.
            Place::Card => "",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Place::Trash => "Trash",
            Place::Card => "SD card",
            p => p.folder(),
        }
    }

    pub fn from_label(s: &str) -> Option<Place> {
        Place::ALL
            .into_iter()
            .chain([Place::Trash])
            .find(|p| p.label() == s)
    }
}

/// A file or folder in the library: a place, then checked names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Loc {
    pub place: Place,
    names: Vec<String>,
}

impl Loc {
    /// The top of a place.
    pub fn top(place: Place) -> Loc {
        Loc {
            place,
            names: Vec::new(),
        }
    }

    /// `name` inside this folder.
    pub fn join(&self, name: &str) -> io::Result<Loc> {
        if !valid_name(name) {
            return Err(bad_name(name));
        }
        let mut names = self.names.clone();
        names.push(name.to_string());
        Ok(Loc {
            place: self.place,
            names,
        })
    }

    /// From a place and names, each checked.
    pub fn new(place: Place, names: &[&str]) -> io::Result<Loc> {
        names.iter().try_fold(Loc::top(place), |l, n| l.join(n))
    }

    /// The folder this is in; None at the top of a place.
    pub fn parent(&self) -> Option<Loc> {
        let mut names = self.names.clone();
        names.pop()?;
        Some(Loc {
            place: self.place,
            names,
        })
    }

    /// Its own name; the place's label at the top.
    pub fn name(&self) -> &str {
        self.names
            .last()
            .map(String::as_str)
            .unwrap_or(self.place.label())
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn is_top(&self) -> bool {
        self.names.is_empty()
    }

    /// True if `other` is this or inside it.
    pub fn contains(&self, other: &Loc) -> bool {
        self.place == other.place && other.names.starts_with(&self.names)
    }

    /// `"Samples / Drums / Kick.wav"`.
    pub fn display(&self) -> String {
        std::iter::once(self.place.label())
            .chain(self.names.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" / ")
    }

    /// One line for the Trash's origin file: the place's label, then the
    /// names, separated by `/` (names never hold `/`).
    pub fn to_line(&self) -> String {
        std::iter::once(self.place.label())
            .chain(self.names.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("/")
    }

    pub fn from_line(s: &str) -> Option<Loc> {
        let mut it = s.trim().split('/');
        let place = Place::from_label(it.next()?)?;
        let names: Vec<&str> = it.collect();
        Loc::new(place, &names).ok()
    }
}

/// What an entry is, from its name and, for a folder, whether it holds a
/// project file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Project,
    Audio(AudioFormat),
    /// A kit folder (it holds `kit.txt`: [`kit`]).
    Kit,
    /// An instrument preset (`.preset`).
    Preset,
    Pattern,
    /// A Standard MIDI File (`.mid`, `.midi`, `.smf`): loads as clips.
    Midi,
    /// A set list (`.set`, in Sets: [`sets`]).
    Set,
    Other,
}

impl Kind {
    /// From a file's name (not a folder).
    pub fn of_file(name: &str) -> Kind {
        if let Some(f) = AudioFormat::from_name(name) {
            return Kind::Audio(f);
        }
        match name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
            Some(e) if e == "preset" => Kind::Preset,
            Some(e) if e == "pattern" || e == "arp" => Kind::Pattern,
            Some(e) if e == "mid" || e == "midi" || e == "smf" => Kind::Midi,
            Some(e) if e == "set" => Kind::Set,
            _ => Kind::Other,
        }
    }

    /// A folder on the disk: a plain folder, a project or a kit
    /// ([`kit`]). Listed before files.
    pub fn is_folder(self) -> bool {
        matches!(self, Kind::Folder | Kind::Project | Kind::Kit)
    }

    /// What a folder at `dir` is: a project (it holds `project.txt`), a kit
    /// (`kit.txt`) or a plain folder.
    pub(crate) fn of_dir(dir: &Path) -> Kind {
        if is_project(dir) {
            Kind::Project
        } else if kit::is_kit(dir) {
            Kind::Kit
        } else {
            Kind::Folder
        }
    }
}

/// One row of a folder listing.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    /// A file's size; 0 for a folder.
    pub bytes: u64,
    /// Seconds since 1970 (UTC), or 0 if unknown.
    pub modified: u64,
    /// False when `bytes` and `modified` were not read (a big folder:
    /// [`Library::list`]).
    pub sized: bool,
}

/// Folders, projects and kits first, then files, each in natural order.
pub fn sort_entries(e: &mut [Entry]) {
    e.sort_by(|a, b| {
        b.kind
            .is_folder()
            .cmp(&a.kind.is_folder())
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
}

/// An item in the Trash.
#[derive(Clone, Debug, PartialEq)]
pub struct TrashItem {
    /// Its folder in `.trash/`.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Where it was.
    pub from: Option<Loc>,
    /// Seconds since 1970 (UTC).
    pub deleted: u64,
}

fn bad_name(name: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{name:?} is not a name the library takes"),
    )
}

fn err(kind: io::ErrorKind, s: String) -> io::Error {
    io::Error::new(kind, s)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn modified(m: &fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Syncs a folder, so a rename in it is on the disk.
/// The program's way to make every write so far durable at once, if it set
/// one ([`set_flush`]).
static FLUSH: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Sets how a save makes its files durable together: a function that
/// returns once everything written so far is on the disk (the pad player
/// gives the system's `sync`; this crate has no unsafe code to call it
/// itself). Without one, each file is synced on its own, which costs a
/// commit per file. Set once; a second call is ignored.
pub fn set_flush(flush: fn()) {
    let _ = FLUSH.set(flush);
}

pub(crate) fn flush() -> Option<fn()> {
    FLUSH.get().copied()
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

fn mkdir(p: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o755).create(p)
}

/// A real folder, not a link to one.
fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_dir())
}

/// The library in a data folder.
#[derive(Clone, Debug)]
pub struct Library {
    root: PathBuf,
    /// The SD card's folder while it is open, shared by every clone (the
    /// worker's and the browser's), and whether its [`CARD_FOLDER`] is
    /// writable (open for saving).
    card: Arc<RwLock<Option<PathBuf>>>,
    card_saves: Arc<std::sync::atomic::AtomicBool>,
    /// How the app looks at a drive's free space ([`Library::set_room_probe`]),
    /// shared by every clone.
    room_probe: Arc<RwLock<Option<RoomProbe>>>,
}

/// Bytes free for MPFree on the drive holding a folder (the app's
/// `statvfs`; the library itself has no unsafe code): None when the drive
/// doesn't answer. It may wait on a failing drive, so only the library's
/// worker calls it ([`crate::worker::Job::Rooms`]).
pub type RoomProbe = fn(&Path) -> Option<u64>;

/// Bytes free on each drive a project can be saved to ([`Library::rooms`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rooms {
    pub stick: Option<u64>,
    pub card: Option<u64>,
}

/// Folders the computers a card has been in leave at its top, never the
/// musician's own: not listed there.
const CARD_SYSTEM: [&str; 2] = ["System Volume Information", "$RECYCLE.BIN"];

impl Library {
    /// The library in `data` (the folder given with `--data`): makes
    /// `library/`, the places and the Trash if they are not there.
    /// Refuses a `library` that is a link or a file.
    pub fn at(data: &Path) -> io::Result<Library> {
        if !is_real_dir(data) {
            return Err(err(
                io::ErrorKind::NotFound,
                format!("{} is not a folder", data.display()),
            ));
        }
        let root = data.join(LIBRARY);
        Self::ensure_dir(&root)?;
        let lib = Library {
            root,
            card: Arc::default(),
            card_saves: Arc::default(),
            room_probe: Arc::default(),
        };
        for p in Place::ALL.into_iter().chain([Place::Trash]) {
            Self::ensure_dir(&lib.root.join(p.folder()))?;
        }
        Ok(lib)
    }

    fn ensure_dir(p: &Path) -> io::Result<()> {
        match fs::symlink_metadata(p) {
            Ok(m) if m.file_type().is_dir() => Ok(()),
            Ok(_) => Err(err(
                io::ErrorKind::AlreadyExists,
                format!("{} is there but is not a folder", p.display()),
            )),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                mkdir(p)?;
                if let Some(parent) = p.parent() {
                    sync_dir(parent)?;
                }
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// The `library/` folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Gives the SD card's folder once the pad player has it open (read
    /// only: the card is mounted so), or `None` once it is closed. Every
    /// clone of this library sees it.
    pub fn set_card(&self, folder: Option<PathBuf>) {
        if folder.is_none() {
            self.set_card_saves(false);
        }
        *self.card.write().unwrap_or_else(|e| e.into_inner()) = folder;
    }

    /// The SD card's folder, while it is open.
    pub fn card(&self) -> Option<PathBuf> {
        self.card.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether the card's [`CARD_FOLDER`] can be changed: the card is open
    /// for saving (the write window, with that folder writable). Off at
    /// first, and whenever the card closes. Every clone sees it.
    pub fn set_card_saves(&self, on: bool) {
        self.card_saves.store(on, Ordering::Release);
    }

    /// How to look at a drive's free space (the app's `statvfs`): set once
    /// at start; until then [`Library::rooms`] knows none.
    pub fn set_room_probe(&self, probe: RoomProbe) {
        *self.room_probe.write().unwrap_or_else(|e| e.into_inner()) = Some(probe);
    }

    /// Bytes free on the USB stick (the library's drive) and on the SD card
    /// (when it is open for saving), for Save as's Save to (the SD card
    /// plan's screen 4a). Each is None when it isn't known: no probe, no
    /// card open for saving, or a drive that doesn't answer. It may wait
    /// on a failing drive: call it from the worker.
    pub fn rooms(&self) -> Rooms {
        let Some(probe) = *self.room_probe.read().unwrap_or_else(|e| e.into_inner()) else {
            return Rooms::default();
        };
        Rooms {
            stick: probe(&self.root),
            card: self
                .card()
                .filter(|_| self.card_saves())
                .and_then(|c| probe(&c)),
        }
    }

    /// The card is open for saving ([`Library::set_card_saves`]).
    pub fn card_saves(&self) -> bool {
        self.card_saves.load(Ordering::Acquire) && self.card().is_some()
    }

    /// Whether `loc` can change: anywhere in the library's places but the
    /// Trash, and on the SD card only inside its [`CARD_FOLDER`] while
    /// the card is open for saving (the folder itself included, as a
    /// place to put things in, though it is never renamed, moved or
    /// deleted).
    pub fn can_change(&self, loc: &Loc) -> bool {
        self.check_writable(loc).is_ok()
    }

    /// The path of `loc`. Every folder on the way must be a real folder;
    /// the last part may be anything, or nothing yet.
    fn path(&self, loc: &Loc) -> io::Result<PathBuf> {
        let mut p = if loc.place == Place::Card {
            self.card()
                .ok_or_else(|| err(io::ErrorKind::NotFound, "the SD card isn't open".into()))?
        } else {
            self.root.join(loc.place.folder())
        };
        if !is_real_dir(&p) {
            return Err(err(
                io::ErrorKind::NotFound,
                format!("{} is missing", loc.place.label()),
            ));
        }
        let n = loc.names.len();
        for (i, name) in loc.names.iter().enumerate() {
            if !valid_name(name) {
                return Err(bad_name(name));
            }
            p.push(name);
            if i + 1 < n && !is_real_dir(&p) {
                return Err(err(
                    io::ErrorKind::NotFound,
                    format!("no folder {}", loc.display()),
                ));
            }
        }
        Ok(p)
    }

    /// The path of an existing file or folder that is not a link.
    fn existing(&self, loc: &Loc) -> io::Result<(PathBuf, fs::Metadata)> {
        let p = self.path(loc)?;
        let m = fs::symlink_metadata(&p)
            .map_err(|e| err(e.kind(), format!("{}: {e}", loc.display())))?;
        if m.file_type().is_symlink() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} is a link; the library does not follow links",
                    loc.display()
                ),
            ));
        }
        Ok((p, m))
    }

    fn exists(&self, loc: &Loc) -> bool {
        self.path(loc)
            .is_ok_and(|p| fs::symlink_metadata(p).is_ok())
    }

    /// What a folder holds: folders, projects and kits first, then files,
    /// each in natural order. Hidden files, unfinished `.part` files, links
    /// and names the library would not take are left out. At most
    /// [`MAX_LIST`] entries.
    ///
    /// A folder of more than [`QUICK_LIST`] entries is listed from the
    /// folder's own records alone: each file's size and time are left
    /// unknown (`sized` false) rather than read one file at a time, which
    /// on a USB stick is what makes a folder of thousands of sounds slow.
    /// [`Library::sizes`] reads them afterwards.
    pub fn list(&self, folder: &Loc) -> io::Result<Vec<Entry>> {
        let (p, m) = self.existing(folder)?;
        if !m.is_dir() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                format!("{} is not a folder", folder.display()),
            ));
        }
        // The names and types first: one read of the folder.
        let mut found: Vec<(String, fs::FileType, PathBuf)> = Vec::new();
        for e in fs::read_dir(&p)? {
            let e = e?;
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !valid_name(&name) {
                continue;
            }
            if folder.place == Place::Card
                && folder.is_top()
                && CARD_SYSTEM.contains(&name.as_str())
            {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            if !ft.is_dir() && !ft.is_file() {
                continue;
            }
            found.push((name, ft, e.path()));
            if found.len() >= MAX_LIST {
                break;
            }
        }
        let quick = found.len() > QUICK_LIST;
        let mut out = Vec::with_capacity(found.len());
        for (name, ft, path) in found {
            if ft.is_dir() {
                out.push(Entry {
                    kind: Kind::of_dir(&path),
                    bytes: 0,
                    modified: if quick {
                        0
                    } else {
                        fs::symlink_metadata(&path).map_or(0, |m| modified(&m))
                    },
                    sized: !quick,
                    name,
                });
            } else if quick {
                out.push(Entry {
                    kind: Kind::of_file(&name),
                    bytes: 0,
                    modified: 0,
                    sized: false,
                    name,
                });
            } else {
                let Ok(m) = fs::symlink_metadata(&path) else {
                    continue;
                };
                out.push(Entry {
                    kind: Kind::of_file(&name),
                    bytes: m.len(),
                    modified: modified(&m),
                    sized: true,
                    name,
                });
            }
        }
        sort_entries(&mut out);
        Ok(out)
    }

    /// Each file's and folder's size and time in `folder`, by name, for a
    /// list [`Library::list`] gave without them. Stops after `max` names.
    pub fn sizes(&self, folder: &Loc, max: usize) -> io::Result<Vec<(String, u64, u64)>> {
        let (p, m) = self.existing(folder)?;
        if !m.is_dir() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                format!("{} is not a folder", folder.display()),
            ));
        }
        let mut out = Vec::new();
        for e in fs::read_dir(&p)? {
            let e = e?;
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !valid_name(&name) {
                continue;
            }
            let Ok(m) = fs::symlink_metadata(e.path()) else {
                continue;
            };
            if m.is_file() || m.is_dir() {
                out.push((name, if m.is_file() { m.len() } else { 0 }, modified(&m)));
            }
            if out.len() >= max {
                break;
            }
        }
        Ok(out)
    }

    /// Everything in the library (not the Trash) whose name holds `query`,
    /// any case: folders, projects and files, by place and then folder
    /// order. Projects are not looked inside. At most `max` results, and it
    /// stops after [`MAX_SEARCH_FOLDERS`] folders, so a huge library costs
    /// a bounded time on the worker.
    pub fn search(&self, query: &str, max: usize) -> io::Result<Vec<(Loc, Entry)>> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "type something to search for".into(),
            ));
        }
        let mut out = Vec::new();
        let mut folders = 0;
        for place in Place::ALL {
            let mut queue = std::collections::VecDeque::from([Loc::top(place)]);
            while let Some(folder) = queue.pop_front() {
                folders += 1;
                if folders > MAX_SEARCH_FOLDERS {
                    return Ok(out);
                }
                // A folder that went away or can't be read is skipped.
                let Ok(entries) = self.list(&folder) else {
                    continue;
                };
                for e in entries {
                    let Ok(loc) = folder.join(&e.name) else {
                        continue;
                    };
                    if e.kind == Kind::Folder && loc.names().len() < MAX_SEARCH_DEPTH {
                        queue.push_back(loc.clone());
                    }
                    if e.name.to_lowercase().contains(&q) {
                        out.push((loc, e));
                        if out.len() >= max {
                            return Ok(out);
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// An audio file's header.
    pub fn audio_info(&self, loc: &Loc) -> io::Result<AudioInfo> {
        let (p, m) = self.existing(loc)?;
        if !m.is_file() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                format!("{} is not a file", loc.display()),
            ));
        }
        read_info(&mut io::BufReader::new(File::open(p)?))
    }

    /// A quick picture of a WAV or AIFF ([`audio::overview`]).
    pub fn overview(&self, loc: &Loc, columns: usize) -> io::Result<Option<Vec<(f32, f32)>>> {
        let (p, m) = self.existing(loc)?;
        if !m.is_file() {
            return Ok(None);
        }
        Ok(audio::overview(
            &mut io::BufReader::new(File::open(p)?),
            columns,
        ))
    }

    /// A whole file, if it is at most `max` bytes (a project file, a
    /// pattern; the sampler reads audio itself).
    pub fn read(&self, loc: &Loc, max: u64) -> io::Result<Vec<u8>> {
        let (p, m) = self.existing(loc)?;
        if !m.is_file() || m.len() > max {
            return Err(err(
                io::ErrorKind::InvalidInput,
                format!("{} is not a file of at most {max} bytes", loc.display()),
            ));
        }
        let mut v = Vec::with_capacity(m.len() as usize);
        File::open(p)?.take(max + 1).read_to_end(&mut v)?;
        Ok(v)
    }

    /// The real path of an existing file, to hand to a loader (the
    /// sampler) that only reads it.
    pub fn file_path(&self, loc: &Loc) -> io::Result<PathBuf> {
        let (p, m) = self.existing(loc)?;
        if m.is_file() {
            Ok(p)
        } else {
            Err(err(
                io::ErrorKind::InvalidInput,
                format!("{} is not a file", loc.display()),
            ))
        }
    }

    /// A new folder in `parent`, named `name` or `name 2` ... if taken.
    pub fn new_folder(&self, parent: &Loc, name: &str) -> io::Result<Loc> {
        self.make_folder(parent, name, true)
    }

    /// Like [`Library::new_folder`], but not synced: for the first-start
    /// setup's hundreds of kit folders, which sync once at the end.
    pub fn new_folder_unsynced(&self, parent: &Loc, name: &str) -> io::Result<Loc> {
        self.make_folder(parent, name, false)
    }

    fn make_folder(&self, parent: &Loc, name: &str, sync: bool) -> io::Result<Loc> {
        self.check_writable(parent)?;
        let (pp, _) = self.existing(parent)?;
        let name = unique_folder_name(name, |n| parent.join(n).is_ok_and(|l| self.exists(&l)));
        let loc = parent.join(&name)?;
        mkdir(&pp.join(&name))?;
        if sync {
            sync_dir(&pp)?;
        }
        Ok(loc)
    }

    /// Moves the file `from` into `folder` as `name`, not synced, for the
    /// first-start setup putting thousands of its own samples into kit
    /// folders (it syncs once at the end; until then a power cut can undo
    /// a move, never lose the file). Fails if `name` is taken there; never
    /// moves a folder or a link.
    pub fn move_file_unsynced(&self, from: &Loc, folder: &Loc, name: &str) -> io::Result<Loc> {
        Self::check_on_stick(from)?;
        Self::check_on_stick(folder)?;
        self.check_writable(from)?;
        self.check_writable(folder)?;
        let (src, m) = self.existing(from)?;
        if !m.is_file() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                format!("{} is not a file", from.display()),
            ));
        }
        let (dst, loc) = self.new_slot(folder, name)?;
        fs::rename(&src, &dst)?;
        Ok(loc)
    }

    /// A second name for the file `from`, in `folder` (a hard link: the
    /// same sound stored once, as in two kit folders), not synced; fails if
    /// `name` is taken there or the file system has no links (FAT: the
    /// caller copies instead). The library never changes a file in place
    /// (new files are written whole and renamed in), so a change through
    /// one name never shows through the other.
    pub fn link_file_unsynced(&self, from: &Loc, folder: &Loc, name: &str) -> io::Result<Loc> {
        Self::check_on_stick(from)?;
        Self::check_on_stick(folder)?;
        self.check_writable(from)?;
        self.check_writable(folder)?;
        let (src, m) = self.existing(from)?;
        if !m.is_file() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                format!("{} is not a file", from.display()),
            ));
        }
        let (dst, loc) = self.new_slot(folder, name)?;
        fs::hard_link(&src, &dst)?;
        Ok(loc)
    }

    /// The first-start setup's own moves and links are the stick's alone.
    fn check_on_stick(loc: &Loc) -> io::Result<()> {
        if loc.place == Place::Card {
            return Err(err(
                io::ErrorKind::PermissionDenied,
                "not on the SD card".into(),
            ));
        }
        Ok(())
    }

    /// The path and place of a new item `name` in the existing folder
    /// `folder`; an error if `name` is taken.
    fn new_slot(&self, folder: &Loc, name: &str) -> io::Result<(PathBuf, Loc)> {
        let (dir, dm) = self.existing(folder)?;
        if !dm.is_dir() {
            return Err(err(io::ErrorKind::InvalidInput, "not a folder".into()));
        }
        let loc = folder.join(name)?;
        if self.exists(&loc) {
            return Err(err(
                io::ErrorKind::AlreadyExists,
                format!("{} is already there", loc.display()),
            ));
        }
        Ok((dir.join(name), loc))
    }

    /// A new file in `folder` from whole bytes (a recording, a saved kit),
    /// named `name` or `name 2` ... if taken. Written to a `.part` file,
    /// synced and renamed, so it is there whole or not at all.
    pub fn write_new(&self, folder: &Loc, name: &str, bytes: &[u8]) -> io::Result<Loc> {
        self.write_part(folder, name, bytes, true)
    }

    /// Like [`Library::write_new`], but not synced: for many files written
    /// in one go (the first-start setup's samples), which then sync once
    /// (`sync(2)`). Until then a power cut can leave such a file short or
    /// empty, so the writer checks sizes when it starts again.
    pub fn write_new_unsynced(&self, folder: &Loc, name: &str, bytes: &[u8]) -> io::Result<Loc> {
        self.write_part(folder, name, bytes, false)
    }

    fn write_part(&self, folder: &Loc, name: &str, bytes: &[u8], sync: bool) -> io::Result<Loc> {
        self.check_writable(folder)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(err(io::ErrorKind::InvalidInput, "file too big".into()));
        }
        let (fp, _) = self.existing(folder)?;
        let name = unique_name(name, |n| folder.join(n).is_ok_and(|l| self.exists(&l)));
        let loc = folder.join(&name)?;
        let part = fp.join(format!("{name}.part"));
        let write = || -> io::Result<()> {
            let mut f = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o644)
                .custom_flags(0x20000) // O_NOFOLLOW
                .open(&part)?;
            f.write_all(bytes)?;
            if sync {
                f.sync_all()?;
            }
            fs::rename(&part, fp.join(&name))?;
            if sync {
                sync_dir(&fp)?;
            }
            Ok(())
        };
        let r = write();
        if r.is_err() {
            let _ = fs::remove_file(&part);
        }
        r.map(|_| loc)
    }

    /// The card's [`CARD_FOLDER`] itself: changed only by what is put in
    /// it, never renamed, moved or deleted.
    fn check_not_card_folder(loc: &Loc) -> io::Result<()> {
        if loc.place == Place::Card && loc.names.len() == 1 {
            return Err(err(
                io::ErrorKind::PermissionDenied,
                "the card's MPFree folder itself stays as it is".into(),
            ));
        }
        Ok(())
    }

    /// Renames a file or folder in place. Fails if the new name is taken.
    pub fn rename(&self, loc: &Loc, new_name: &str) -> io::Result<Loc> {
        self.check_writable(loc)?;
        Self::check_not_card_folder(loc)?;
        if loc.is_top() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "a place cannot be renamed".into(),
            ));
        }
        let (p, _) = self.existing(loc)?;
        let parent = loc.parent().expect("not top");
        let to = parent.join(new_name)?;
        if to == *loc {
            return Ok(to);
        }
        // A change of case only is the same file on a FAT stick; allow it.
        if self.exists(&to) && !new_name.eq_ignore_ascii_case(loc.name()) {
            return Err(err(
                io::ErrorKind::AlreadyExists,
                format!("{} is already there", to.display()),
            ));
        }
        let tp = self.path(&to)?;
        fs::rename(&p, &tp)?;
        sync_dir(tp.parent().expect("has parent"))?;
        Ok(to)
    }

    /// Copies a file or folder into `folder`, keeping its name or adding
    /// ` 2` ... if it is taken.
    pub fn copy(&self, from: &Loc, folder: &Loc) -> io::Result<Loc> {
        self.check_writable(folder)?;
        if from.is_top() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "a place cannot be copied".into(),
            ));
        }
        if from.contains(folder) {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "a folder cannot be copied into itself".into(),
            ));
        }
        let (src, m) = self.existing(from)?;
        let (dst_dir, dm) = self.existing(folder)?;
        if !dm.is_dir() {
            return Err(err(io::ErrorKind::InvalidInput, "not a folder".into()));
        }
        let taken = |n: &str| folder.join(n).is_ok_and(|l| self.exists(&l));
        let name = if m.is_dir() {
            unique_folder_name(from.name(), taken)
        } else {
            unique_name(from.name(), taken)
        };
        let loc = folder.join(&name)?;
        let dst = dst_dir.join(&name);
        if m.is_dir() {
            let tmp = dst_dir.join(format!(".copy-{}-{name}", unique_id()));
            let r = copy_tree(&src, &tmp, 0).and_then(|_| fs::rename(&tmp, &dst));
            if r.is_err() {
                let _ = fs::remove_dir_all(&tmp);
            }
            r?;
        } else {
            let part = dst_dir.join(format!("{name}.part"));
            let r = copy_file(&src, &part).and_then(|_| fs::rename(&part, &dst));
            if r.is_err() {
                let _ = fs::remove_file(&part);
            }
            r?;
        }
        sync_dir(&dst_dir)?;
        Ok(loc)
    }

    /// Moves a file or folder into `folder` (same name, or ` 2` ...).
    ///
    /// On or off the SD card (the SD card plan's B3), nothing is moved by
    /// a rename until Akai's kernel's exFAT move is checked: it is copied
    /// whole into `folder` ([`Library::copy`]: synced), and only then does
    /// the original go: for good from the card ([`Library::delete_for_good`]),
    /// into the Trash from the stick ([`Library::delete`]), so a cut at any
    /// point leaves it in one place or both, never in neither.
    pub fn move_to(&self, from: &Loc, folder: &Loc) -> io::Result<Loc> {
        self.check_writable(from)?;
        self.check_writable(folder)?;
        Self::check_not_card_folder(from)?;
        if from.is_top() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "a place cannot be moved".into(),
            ));
        }
        if from.place == Place::Card || folder.place == Place::Card {
            if from.contains(folder) {
                return Err(err(
                    io::ErrorKind::InvalidInput,
                    "a folder cannot be moved into itself".into(),
                ));
            }
            if from.parent().as_ref() == Some(folder) {
                return Ok(from.clone());
            }
            let to = self.copy(from, folder)?;
            if from.place == Place::Card {
                self.delete_for_good(from)?;
            } else {
                self.delete(from)?;
            }
            return Ok(to);
        }
        if from.contains(folder) {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "a folder cannot be moved into itself".into(),
            ));
        }
        if from.parent().as_ref() == Some(folder) {
            return Ok(from.clone());
        }
        let (src, _) = self.existing(from)?;
        let (dst_dir, dm) = self.existing(folder)?;
        if !dm.is_dir() {
            return Err(err(io::ErrorKind::InvalidInput, "not a folder".into()));
        }
        let name = unique_name(from.name(), |n| {
            folder.join(n).is_ok_and(|l| self.exists(&l))
        });
        let loc = folder.join(&name)?;
        fs::rename(&src, dst_dir.join(&name))?;
        sync_dir(&dst_dir)?;
        sync_dir(src.parent().expect("has parent"))?;
        Ok(loc)
    }

    /// Deletes a file or folder inside the SD card's [`CARD_FOLDER`] for
    /// good (the card has no Trash; the browser asks first): a file goes,
    /// or a folder and everything in it, links themselves and never what
    /// they point to; then its folder is synced. Nothing else is deleted
    /// so: not on the stick, not the card's `MPFree` folder itself, and
    /// nothing elsewhere on the card.
    pub fn delete_for_good(&self, loc: &Loc) -> io::Result<()> {
        if loc.place != Place::Card {
            return Err(err(
                io::ErrorKind::PermissionDenied,
                "only things on the SD card are deleted for good: the library's go to the Trash"
                    .into(),
            ));
        }
        self.check_writable(loc)?;
        Self::check_not_card_folder(loc)?;
        let (p, m) = self.existing(loc)?;
        // A card project's copy on the stick (B3c) goes with it.
        let copy = Library::is_project_loc(loc)
            .then(|| project::read_meta(&p.join(PROJECT_FILE)))
            .flatten()
            .map(|m| m.id)
            .filter(|id| project::valid_id(id));
        if m.is_dir() {
            remove_tree(&p, 0)?;
        } else {
            fs::remove_file(&p)?;
        }
        sync_dir(p.parent().expect("has parent"))?;
        if let Some(id) = copy {
            self.drop_card_copy(&id);
        }
        Ok(())
    }

    /// Moves a file or folder to the Trash, with a note of where it was.
    /// Not on the SD card, which has no Trash: [`Library::delete_for_good`].
    pub fn delete(&self, loc: &Loc) -> io::Result<TrashItem> {
        self.check_writable(loc)?;
        if loc.place == Place::Card {
            return Err(err(
                io::ErrorKind::PermissionDenied,
                "the SD card has no Trash: what goes from it goes for good".into(),
            ));
        }
        if loc.is_top() {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "a place cannot be deleted".into(),
            ));
        }
        let (src, m) = self.existing(loc)?;
        let kind = if m.is_dir() {
            Kind::of_dir(&src)
        } else {
            Kind::of_file(loc.name())
        };
        let trash = self.root.join(TRASH);
        let id = unique_id();
        let slot = trash.join(&id);
        mkdir(&slot)?;
        let r = (|| {
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o644)
                .open(slot.join("origin.txt"))?;
            f.write_all(format!("{}\n{}\n", loc.to_line(), now()).as_bytes())?;
            f.sync_all()?;
            sync_dir(&slot)?;
            fs::rename(&src, slot.join(loc.name()))?;
            sync_dir(src.parent().expect("has parent"))?;
            sync_dir(&slot)
        })();
        if r.is_err() && fs::symlink_metadata(slot.join(loc.name())).is_err() {
            let _ = fs::remove_dir_all(&slot);
        }
        r?;
        Ok(TrashItem {
            id,
            name: loc.name().to_string(),
            kind,
            from: Some(loc.clone()),
            deleted: now(),
        })
    }

    /// What is in the Trash, newest first.
    pub fn trash(&self) -> io::Result<Vec<TrashItem>> {
        let trash = self.root.join(TRASH);
        let mut out = Vec::new();
        for e in fs::read_dir(&trash)? {
            let e = e?;
            let Some(id) = e.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !e.file_type().is_ok_and(|t| t.is_dir()) || id.starts_with('.') {
                continue;
            }
            if let Some(item) = self.trash_item(&trash.join(&id), &id) {
                out.push(item);
            }
            if out.len() >= MAX_LIST {
                break;
            }
        }
        out.sort_by(|a, b| {
            b.deleted
                .cmp(&a.deleted)
                .then_with(|| natural_cmp(&b.id, &a.id))
        });
        Ok(out)
    }

    fn trash_item(&self, slot: &Path, id: &str) -> Option<TrashItem> {
        let origin = fs::read_to_string(slot.join("origin.txt")).unwrap_or_default();
        let mut lines = origin.lines();
        let from = lines.next().and_then(Loc::from_line);
        let deleted = lines
            .next()
            .and_then(|l| l.trim().parse().ok())
            .unwrap_or(0);
        let (name, kind) = fs::read_dir(slot).ok()?.find_map(|e| {
            let e = e.ok()?;
            let name = e.file_name().to_str()?.to_string();
            if name == "origin.txt" || !valid_name(&name) {
                return None;
            }
            let t = e.file_type().ok()?;
            let kind = if t.is_dir() {
                Kind::of_dir(&e.path())
            } else if t.is_file() {
                Kind::of_file(&name)
            } else {
                return None;
            };
            Some((name, kind))
        })?;
        Some(TrashItem {
            id: id.to_string(),
            name,
            kind,
            from,
            deleted,
        })
    }

    /// Puts an item back where it was (or, if that folder is gone, at the
    /// top of its place; or Samples if its place is unknown), with ` 2` ...
    /// if its name has been taken since.
    pub fn restore(&self, id: &str) -> io::Result<Loc> {
        if !valid_trash_id(id) {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "no such item in the Trash".into(),
            ));
        }
        let slot = self.root.join(TRASH).join(id);
        let item = self
            .trash_item(&slot, id)
            .ok_or_else(|| err(io::ErrorKind::NotFound, "no such item in the Trash".into()))?;
        let mut folder = item
            .from
            .as_ref()
            .and_then(Loc::parent)
            .unwrap_or(Loc::top(Place::Samples));
        if folder.place == Place::Trash || !self.existing(&folder).is_ok_and(|(_, m)| m.is_dir()) {
            folder = Loc::top(folder.place);
            if folder.place == Place::Trash {
                folder = Loc::top(Place::Samples);
            }
        }
        let (dst_dir, _) = self.existing(&folder)?;
        let name = unique_name(&item.name, |n| {
            folder.join(n).is_ok_and(|l| self.exists(&l))
        });
        let loc = folder.join(&name)?;
        fs::rename(slot.join(&item.name), dst_dir.join(&name))?;
        sync_dir(&dst_dir)?;
        let _ = fs::remove_file(slot.join("origin.txt"));
        let _ = fs::remove_dir(&slot);
        let _ = sync_dir(&self.root.join(TRASH));
        Ok(loc)
    }

    /// Deletes everything in the Trash for good; the bytes freed.
    pub fn empty_trash(&self) -> io::Result<u64> {
        let trash = self.root.join(TRASH);
        let mut freed = 0;
        for e in fs::read_dir(&trash)? {
            let e = e?;
            let p = e.path();
            freed += tree_bytes(&p, 0);
            if e.file_type()?.is_dir() {
                fs::remove_dir_all(&p)?;
            } else {
                fs::remove_file(&p)?;
            }
        }
        sync_dir(&trash)?;
        Ok(freed)
    }

    /// `owner`'s work folder, `library/.work/<owner>/`, made if missing:
    /// where an engine keeps the files of work not saved yet (an audio
    /// track's takes), on the library's own drive. A save copies them
    /// into the project ([`NewSample::file`]). `owner` is a part's owner
    /// name ([`project::valid_owner`]).
    pub fn work_dir(&self, owner: &str) -> io::Result<PathBuf> {
        if !project::valid_owner(owner) {
            return Err(err(io::ErrorKind::InvalidInput, "bad owner name".into()));
        }
        let work = self.root.join(WORK);
        Self::ensure_dir(&work)?;
        let dir = work.join(owner);
        Self::ensure_dir(&dir)?;
        Ok(dir)
    }

    /// Empties `owner`'s work folder (New project, or another project
    /// opened over unsaved work): the files in it, not links or folders.
    /// The number removed.
    pub fn clear_work(&self, owner: &str) -> io::Result<usize> {
        let dir = self.work_dir(owner)?;
        let mut n = 0;
        for e in fs::read_dir(&dir)? {
            let p = e?.path();
            if fs::symlink_metadata(&p)?.file_type().is_file() {
                fs::remove_file(&p)?;
                n += 1;
            }
        }
        if n > 0 {
            sync_dir(&dir)?;
        }
        Ok(n)
    }

    /// Bytes used by a place (the Trash included), counted on the disk.
    /// The SD card isn't counted: it isn't the library's.
    pub fn bytes_in(&self, place: Place) -> u64 {
        if place == Place::Card {
            return 0;
        }
        tree_bytes(&self.root.join(place.folder()), 0)
    }

    fn check_writable(&self, loc: &Loc) -> io::Result<()> {
        if loc.place == Place::Card {
            if loc.names.first().map(String::as_str) != Some(CARD_FOLDER) {
                return Err(err(
                    io::ErrorKind::PermissionDenied,
                    "only the card's MPFree folder can be changed: copy from it into the library or into MPFree".into(),
                ));
            }
            if !self.card_saves() {
                return Err(err(
                    io::ErrorKind::PermissionDenied,
                    "the SD card is read only now: MPFree saves on it once it opens for saving"
                        .into(),
                ));
            }
        }
        if loc.place == Place::Trash {
            return Err(err(
                io::ErrorKind::PermissionDenied,
                "the Trash only takes deleted items; restore an item to change it".into(),
            ));
        }
        Ok(())
    }
}

fn is_project(dir: &Path) -> bool {
    fs::symlink_metadata(dir.join(PROJECT_FILE)).is_ok_and(|m| m.is_file())
}

fn valid_trash_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Unique within this run and across runs: seconds, then a counter.
fn unique_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        now(),
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// How deep a copied folder may go.
const MAX_DEPTH: usize = 16;

fn copy_file(src: &Path, dst: &Path) -> io::Result<()> {
    let mut i = OpenOptions::new()
        .read(true)
        .custom_flags(0x20000) // O_NOFOLLOW
        .open(src)?;
    if i.metadata()?.len() > MAX_FILE {
        return Err(err(
            io::ErrorKind::InvalidInput,
            "file too big to copy".into(),
        ));
    }
    let mut o = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(dst)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = i.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_FILE {
            return Err(err(
                io::ErrorKind::InvalidInput,
                "file too big to copy".into(),
            ));
        }
        o.write_all(&buf[..n])?;
    }
    o.sync_all()
}

/// Copies a folder's real files and folders (links are skipped).
fn copy_tree(src: &Path, dst: &Path, depth: usize) -> io::Result<()> {
    if depth > MAX_DEPTH {
        return Err(err(
            io::ErrorKind::InvalidInput,
            "folders too deep to copy".into(),
        ));
    }
    mkdir(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let Some(name) = e.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if name.ends_with(".part") || name.starts_with(".copy-") {
            continue;
        }
        let t = e.file_type()?;
        if t.is_dir() {
            copy_tree(&e.path(), &dst.join(&name), depth + 1)?;
        } else if t.is_file() {
            copy_file(&e.path(), &dst.join(&name))?;
        }
    }
    sync_dir(dst)
}

/// Removes a folder on the SD card and everything in it: files, links
/// (the link, never what it names) and folders, deepest first. Never
/// follows a link into another folder.
fn remove_tree(p: &Path, depth: usize) -> io::Result<()> {
    if depth > MAX_DEPTH {
        return Err(err(
            io::ErrorKind::InvalidInput,
            "folders too deep to delete".into(),
        ));
    }
    for e in fs::read_dir(p)? {
        let e = e?;
        let path = e.path();
        if e.file_type()?.is_dir() {
            remove_tree(&path, depth + 1)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    fs::remove_dir(p)
}

fn tree_bytes(p: &Path, depth: usize) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else {
        return 0;
    };
    if m.is_file() {
        return m.len();
    }
    if !m.is_dir() || depth > MAX_DEPTH {
        return 0;
    }
    fs::read_dir(p)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| tree_bytes(&e.path(), depth + 1))
                .sum()
        })
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    pub fn temp() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mpfree-library-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every file and folder under `d`, with its bytes (folders empty).
    pub(crate) fn tree(d: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            for e in fs::read_dir(&p).unwrap().flatten() {
                let m = fs::symlink_metadata(e.path()).unwrap();
                if m.is_dir() {
                    stack.push(e.path());
                }
                let bytes = if m.is_file() {
                    fs::read(e.path()).unwrap()
                } else {
                    Vec::new()
                };
                out.push((e.path(), bytes));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn the_sd_card_reads_like_a_place_and_nothing_on_it_is_ever_changed() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let card = d.join("card");
        fs::create_dir_all(card.join("Drums")).unwrap();
        fs::create_dir_all(card.join("System Volume Information")).unwrap();
        fs::write(card.join("Break 92.wav"), b"riff").unwrap();
        fs::write(card.join("Drums/Kick.wav"), b"kick").unwrap();
        fs::write(card.join("Drums/.Hidden.wav"), b"x").unwrap();
        std::os::unix::fs::symlink(d.join("library"), card.join("library link")).unwrap();
        let top = Loc::top(Place::Card);
        let brk = top.join("Break 92.wav").unwrap();
        // Not open: nothing to read.
        assert_eq!(lib.list(&top).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(lib.card().is_none());
        // Open: every clone sees it.
        let other = lib.clone();
        lib.set_card(Some(card.clone()));
        assert_eq!(other.card(), Some(card.clone()));
        let names = |l: &Loc| -> Vec<String> {
            other.list(l).unwrap().into_iter().map(|e| e.name).collect()
        };
        // The computers' own folder and links are left out, as hidden files are.
        assert_eq!(names(&top), ["Drums", "Break 92.wav"]);
        assert_eq!(names(&top.join("Drums").unwrap()), ["Kick.wav"]);
        assert_eq!(other.read(&brk, 100).unwrap(), b"riff");
        assert!(other.file_path(&brk).unwrap().starts_with(&card));
        assert!(other.list(&top.join("library link").unwrap()).is_err());
        assert_eq!(Place::Card.label(), "SD card");
        assert_eq!(top.display(), "SD card");
        let before = tree(&card);
        // Nothing on it is written, renamed, moved or deleted.
        let samples = Loc::top(Place::Samples);
        let x = lib.write_new(&samples, "x.wav", b"mine").unwrap();
        let denied = |r: io::Result<()>, what: &str| {
            let e = r.expect_err(what);
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{what}: {e}");
            assert!(
                ["only the card's MPFree folder", "not on the SD card"]
                    .iter()
                    .any(|w| e.to_string().contains(w)),
                "{what}: {e}"
            );
        };
        denied(lib.new_folder(&top, "New").map(drop), "new folder");
        denied(
            lib.new_folder_unsynced(&top, "New").map(drop),
            "new folder, unsynced",
        );
        denied(lib.write_new(&top, "y.wav", b"y").map(drop), "write");
        denied(
            lib.write_new_unsynced(&top, "y.wav", b"y").map(drop),
            "write, unsynced",
        );
        denied(lib.rename(&brk, "Other.wav").map(drop), "rename");
        denied(lib.delete(&brk).map(drop), "delete");
        denied(lib.move_to(&brk, &samples).map(drop), "move out");
        denied(lib.move_to(&x, &top).map(drop), "move in");
        denied(lib.copy(&x, &top).map(drop), "copy in");
        denied(
            lib.move_file_unsynced(&brk, &samples, "b.wav").map(drop),
            "move a file out",
        );
        denied(
            lib.link_file_unsynced(&brk, &samples, "b.wav").map(drop),
            "link out",
        );
        denied(
            lib.link_file_unsynced(&x, &top, "b.wav").map(drop),
            "link in",
        );
        denied(
            lib.save_kit(&top, "Kit", "mpfree-kit 1\n", &[]).map(drop),
            "save a kit",
        );
        assert_eq!(lib.bytes_in(Place::Card), 0);
        assert_eq!(tree(&card), before);
        // Copied out, it is the library's.
        let got = lib.copy(&brk, &samples).unwrap();
        assert_eq!(got.place, Place::Samples);
        assert_eq!(lib.read(&got, 100).unwrap(), b"riff");
        let kit = lib.copy(&top.join("Drums").unwrap(), &samples).unwrap();
        assert_eq!(names(&kit), ["Kick.wav"]);
        assert_eq!(tree(&card), before);
        // Search stays in the library.
        assert!(lib
            .search("break", 10)
            .unwrap()
            .iter()
            .all(|(l, _)| l.place != Place::Card));
        // A card place is never read back from a saved list.
        assert_eq!(Loc::from_line(&brk.to_line()), None);
        // Closed: nothing to read again.
        lib.set_card(None);
        assert_eq!(
            other.read(&brk, 100).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        fs::remove_dir_all(&d).unwrap();
    }

    /// The SD card plan's B3: inside the card's MPFree folder, while the
    /// card is open for saving, things are made, copied in, renamed,
    /// moved (copied, then the original gone) and deleted for good; the
    /// folder itself and everything else on the card stay as they are,
    /// and nothing changes while the card is read only.
    #[test]
    fn only_the_cards_mpfree_folder_changes_and_only_while_it_is_open_for_saving() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let card = d.join("card");
        fs::create_dir_all(card.join("MPFree/Samples")).unwrap();
        fs::create_dir_all(card.join("MPFree/.work/audiotracks")).unwrap();
        fs::create_dir_all(card.join("Breaks")).unwrap();
        fs::write(card.join("MPFree/Samples/Kick 03.wav"), b"kick").unwrap();
        fs::write(card.join("MPFree/.work/audiotracks/take.wav"), b"take").unwrap();
        fs::write(card.join("Breaks/Amen.wav"), b"amen").unwrap();
        let top = Loc::top(Place::Card);
        let mpfree = top.join(CARD_FOLDER).unwrap();
        let samples = mpfree.join("Samples").unwrap();
        let kick = samples.join("Kick 03.wav").unwrap();
        let amen = top.join("Breaks").unwrap().join("Amen.wav").unwrap();
        let mine = lib
            .write_new(&Loc::top(Place::Samples), "Mine.wav", b"mine")
            .unwrap();
        let denied = |r: io::Result<()>, words: &str, what: &str| {
            let e = r.expect_err(what);
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{what}: {e}");
            assert!(e.to_string().contains(words), "{what}: {e}");
        };
        // Open read only (not for saving): nothing in MPFree changes.
        lib.set_card(Some(card.clone()));
        assert!(!lib.card_saves() && !lib.can_change(&samples));
        let before = tree(&card);
        denied(
            lib.new_folder(&samples, "New").map(drop),
            "read only now",
            "new folder",
        );
        denied(
            lib.copy(&mine, &samples).map(drop),
            "read only now",
            "copy in",
        );
        denied(lib.delete_for_good(&kick), "read only now", "delete");
        assert_eq!(tree(&card), before);
        // Open for saving: every clone sees it.
        let other = lib.clone();
        lib.set_card_saves(true);
        assert!(other.card_saves());
        assert!(lib.can_change(&mpfree) && lib.can_change(&kick));
        assert!(!lib.can_change(&top) && !lib.can_change(&amen));
        let folder = lib.new_folder(&samples, "Field recordings").unwrap();
        assert!(card.join("MPFree/Samples/Field recordings").is_dir());
        let pasted = lib.copy(&mine, &samples).unwrap();
        assert_eq!(lib.read(&pasted, 100).unwrap(), b"mine");
        let from_card = lib.copy(&amen, &mpfree).unwrap();
        assert_eq!(lib.read(&from_card, 100).unwrap(), b"amen");
        let renamed = lib.rename(&pasted, "Mine 2.wav").unwrap();
        assert!(card.join("MPFree/Samples/Mine 2.wav").is_file());
        lib.write_new(&mpfree, "Kit.txt", b"kit").unwrap();
        // A move on the card is a copy, then the original goes for good.
        let moved = lib.move_to(&renamed, &folder).unwrap();
        assert_eq!(lib.read(&moved, 100).unwrap(), b"mine");
        assert!(!card.join("MPFree/Samples/Mine 2.wav").exists());
        // Out to the stick: copied, and gone from the card.
        let out = lib.move_to(&moved, &Loc::top(Place::Recordings)).unwrap();
        assert_eq!(out.place, Place::Recordings);
        assert!(!card
            .join("MPFree/Samples/Field recordings/Mine 2.wav")
            .exists());
        // In from the stick: copied, and the stick's original into the
        // Trash, where it can be put back.
        let trash_before = lib.trash().unwrap().len();
        let came = lib.move_to(&out, &samples).unwrap();
        assert_eq!(came.place, Place::Card);
        assert!(!lib.exists(&out));
        assert_eq!(lib.trash().unwrap().len(), trash_before + 1);
        // No Trash on the card: Delete refuses, for good removes.
        denied(
            lib.delete(&kick).map(drop),
            "no Trash",
            "delete into a Trash",
        );
        lib.delete_for_good(&kick).unwrap();
        assert!(!card.join("MPFree/Samples/Kick 03.wav").exists());
        // A folder goes whole; a link in it goes, never what it names.
        std::os::unix::fs::symlink(
            d.join("library"),
            card.join("MPFree/Samples/Field recordings/lib"),
        )
        .unwrap();
        fs::write(card.join("MPFree/Samples/Field recordings/a.wav"), b"a").unwrap();
        lib.delete_for_good(&folder).unwrap();
        assert!(!card.join("MPFree/Samples/Field recordings").exists());
        assert!(
            d.join("library/Samples/Mine.wav").is_file(),
            "what the link names is untouched"
        );
        // The MPFree folder itself, and everything outside it, stay.
        let stays = "MPFree folder itself";
        denied(
            lib.rename(&mpfree, "Other").map(drop),
            stays,
            "rename MPFree",
        );
        denied(lib.delete_for_good(&mpfree), stays, "delete MPFree");
        denied(
            lib.move_to(&mpfree, &Loc::top(Place::Samples)).map(drop),
            stays,
            "move MPFree",
        );
        let outside = "only the card's MPFree folder";
        denied(
            lib.write_new(&top, "y.wav", b"y").map(drop),
            outside,
            "write at the top",
        );
        denied(
            lib.rename(&amen, "B.wav").map(drop),
            outside,
            "rename outside",
        );
        denied(lib.delete_for_good(&amen), outside, "delete outside");
        denied(
            lib.move_to(&amen, &mpfree).map(drop),
            outside,
            "move from outside",
        );
        denied(
            lib.new_folder(&top, "New").map(drop),
            outside,
            "new folder at the top",
        );
        // MPFree's own hidden files are never named.
        assert!(mpfree.join(".work").is_err());
        assert!(card.join("MPFree/.work/audiotracks/take.wav").is_file());
        // Never on the stick: its deletes go to the Trash.
        denied(lib.delete_for_good(&mine), "Trash", "for good on the stick");
        denied(
            lib.link_file_unsynced(&from_card, &Loc::top(Place::Samples), "b.wav")
                .map(drop),
            "not on the SD card",
            "the setup's links",
        );
        // Closed: read only again, also once it opens again.
        lib.set_card(None);
        assert!(!other.card_saves());
        lib.set_card(Some(card.clone()));
        assert!(!lib.card_saves());
        denied(
            lib.new_folder(&samples, "New").map(drop),
            "read only now",
            "reopened",
        );
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn search_finds_names_in_any_case_everywhere_but_the_trash_and_inside_projects() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        let drums = lib.new_folder(&s, "Drums").unwrap();
        let deep = lib.new_folder(&drums, "Kicks").unwrap();
        lib.write_new(&deep, "Big KICK.wav", b"x").unwrap();
        lib.write_new(&drums, "Snare.wav", b"x").unwrap();
        lib.write_new(&Loc::top(Place::Kits), "kick kit.kit", b"x")
            .unwrap();
        let gone = lib.write_new(&s, "kick gone.wav", b"x").unwrap();
        lib.delete(&gone).unwrap();
        let p = lib.root().join("Projects/Kick song");
        fs::create_dir_all(p.join("samples")).unwrap();
        fs::write(p.join(PROJECT_FILE), "mpfree-project 1\n").unwrap();
        fs::write(p.join("samples/kick inside.wav"), "x").unwrap();
        let found: Vec<String> = lib
            .search("  KiCk ", 50)
            .unwrap()
            .iter()
            .map(|(l, _)| l.to_line())
            .collect();
        assert_eq!(
            found,
            [
                "Projects/Kick song",
                "Samples/Drums/Kicks",
                "Samples/Drums/Kicks/Big KICK.wav",
                "Kits/kick kit.kit"
            ]
        );
        assert_eq!(lib.search("kick", 2).unwrap().len(), 2);
        assert!(lib.search("  ", 10).is_err());
        assert!(lib.search("nothing like it", 10).unwrap().is_empty());
    }

    /// A folder of thousands of sounds is listed from the folder alone:
    /// the same names in the same order, sizes left for later.
    #[test]
    fn a_big_folder_is_listed_without_a_look_at_each_file() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        let big = lib.new_folder(&s, "Big").unwrap();
        let dir = lib.path(&big).unwrap();
        for i in 0..(QUICK_LIST + 50) {
            fs::write(dir.join(format!("Hit {i}.wav")), b"RIFF").unwrap();
        }
        lib.new_folder(&big, "Sub").unwrap();
        let l = lib.list(&big).unwrap();
        assert_eq!(l.len(), QUICK_LIST + 51);
        assert_eq!(l[0].name, "Sub");
        assert_eq!(l[1].name, "Hit 0.wav");
        assert_eq!(l[2].name, "Hit 1.wav");
        assert_eq!(l[11].name, "Hit 10.wav");
        assert!(l.iter().all(|e| !e.sized && e.bytes == 0));
        let sizes = lib.sizes(&big, 10_000).unwrap();
        assert_eq!(sizes.len(), QUICK_LIST + 51);
        assert!(sizes.iter().any(|(n, b, _)| n == "Hit 7.wav" && *b == 4));
        // A small folder still has its sizes.
        let small = lib.list(&s).unwrap();
        assert!(small.iter().all(|e| e.sized));
    }

    fn names(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn a_new_library_has_its_places_and_nothing_else() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let mut top: Vec<String> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        top.sort();
        assert_eq!(top, ["library"]);
        for p in Place::ALL {
            assert!(lib.list(&Loc::top(p)).unwrap().is_empty());
        }
        // Opening it again changes nothing.
        Library::at(&d).unwrap();
    }

    #[test]
    fn unsynced_writes_land_the_same_way() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        let a = lib.write_new_unsynced(&s, "Kick.wav", b"abc").unwrap();
        let b = lib.write_new_unsynced(&s, "Kick.wav", b"de").unwrap();
        assert_eq!(
            (a.name(), b.name()),
            ("Kick.wav", "Kick 2.wav"),
            "never over a file"
        );
        assert_eq!(lib.read(&b, 10).unwrap(), b"de");
        let raw = lib.root().join("Samples");
        assert!(!raw.join("Kick.wav.part").exists());
        assert!(lib
            .write_new_unsynced(
                &Loc::top(Place::Samples).join("missing").unwrap(),
                "x.wav",
                b"x"
            )
            .is_err());
    }

    #[test]
    fn unsynced_folders_moves_and_links() {
        use std::os::unix::fs::MetadataExt;
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        let kit = lib.new_folder_unsynced(&s, "Kit").unwrap();
        assert_eq!(lib.new_folder_unsynced(&s, "Kit").unwrap().name(), "Kit 2");
        let other = s.join("Kit 2").unwrap();
        let a = lib.write_new_unsynced(&s, "Kick.wav", b"abc").unwrap();
        // A move keeps the bytes and takes a new name; never over a file.
        let moved = lib.move_file_unsynced(&a, &kit, "Kick 1.wav").unwrap();
        assert_eq!(lib.read(&moved, 10).unwrap(), b"abc");
        assert!(lib.file_path(&a).is_err());
        let b = lib.write_new_unsynced(&s, "Snare.wav", b"x").unwrap();
        let e = lib.move_file_unsynced(&b, &kit, "Kick 1.wav").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(lib.read(&moved, 10).unwrap(), b"abc", "untouched");
        assert!(
            lib.move_file_unsynced(&other, &kit, "Folder").is_err(),
            "files only"
        );
        // A link: the same file under a second name, stored once.
        let linked = lib
            .link_file_unsynced(&moved, &other, "Kick 1.wav")
            .unwrap();
        assert_eq!(lib.read(&linked, 10).unwrap(), b"abc");
        let (pm, pl) = (
            lib.file_path(&moved).unwrap(),
            lib.file_path(&linked).unwrap(),
        );
        assert_eq!(
            fs::metadata(&pm).unwrap().ino(),
            fs::metadata(&pl).unwrap().ino()
        );
        assert!(lib
            .link_file_unsynced(&moved, &other, "Kick 1.wav")
            .is_err());
        // Deleting one name leaves the other.
        lib.delete(&moved).unwrap();
        assert_eq!(lib.read(&linked, 10).unwrap(), b"abc");
        // Not into the Trash, and no bad names.
        let t = Loc::top(Place::Trash);
        assert!(lib.link_file_unsynced(&linked, &t, "x.wav").is_err());
        assert!(lib.link_file_unsynced(&linked, &kit, "../x.wav").is_err());
        assert!(lib.move_file_unsynced(&b, &kit, ".hidden").is_err());
    }

    #[test]
    fn lists_put_folders_first_in_natural_order_and_hide_the_rest() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        lib.write_new(&s, "Kick 10.wav", &audio::wav_bytes(44_100, 1, 16, 10))
            .unwrap();
        lib.write_new(&s, "Kick 2.wav", &audio::wav_bytes(44_100, 1, 16, 10))
            .unwrap();
        lib.write_new(&s, "notes.txt", b"hi").unwrap();
        lib.new_folder(&s, "Drums").unwrap();
        let p = lib.new_folder(&s, "Song").unwrap();
        lib.write_new(&p, PROJECT_FILE, b"mpfree-project 1\n")
            .unwrap();
        let raw = lib.root().join("Samples");
        fs::write(raw.join(".hidden"), b"x").unwrap();
        fs::write(raw.join("half.wav.part"), b"x").unwrap();
        std::os::unix::fs::symlink("/etc", raw.join("etc")).unwrap();
        let l = lib.list(&s).unwrap();
        assert_eq!(
            names(&l),
            ["Drums", "Song", "Kick 2.wav", "Kick 10.wav", "notes.txt"]
        );
        assert_eq!(l[1].kind, Kind::Project);
        assert_eq!(l[2].kind, Kind::Audio(AudioFormat::Wav));
        assert_eq!(l[2].bytes, 64);
        assert_eq!(l[4].kind, Kind::Other);
    }

    #[test]
    fn audio_info_comes_from_the_header() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        let k = lib
            .write_new(&s, "Kick.wav", &audio::wav_bytes(48_000, 2, 24, 4800))
            .unwrap();
        let i = lib.audio_info(&k).unwrap();
        assert_eq!(
            (i.rate, i.channels, i.bits, i.frames),
            (48_000, 2, 24, 4800)
        );
    }

    #[test]
    fn names_never_leave_the_library() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        for bad in ["..", "../x", "/etc", ".trash", "a/b"] {
            assert!(s.join(bad).is_err(), "{bad}");
            assert!(lib.new_folder(&s, bad).is_err(), "{bad}");
            assert!(lib.write_new(&s, bad, b"x").is_err(), "{bad}");
        }
        // A link inside the library is not followed, for reads or writes.
        let outside = temp();
        std::os::unix::fs::symlink(&outside, lib.root().join("Samples").join("Out")).unwrap();
        let out = s.join("Out").unwrap();
        assert!(lib.list(&out).is_err());
        assert!(lib.write_new(&out, "x.wav", b"x").is_err());
        assert!(lib.new_folder(&out, "x").is_err());
        assert!(lib.delete(&out.join("x").unwrap()).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        // A library folder that is a link is refused.
        let d2 = temp();
        std::os::unix::fs::symlink(&outside, d2.join(LIBRARY)).unwrap();
        assert!(Library::at(&d2).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn rename_copy_and_move() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        let kick = lib.write_new(&s, "kick.wav", b"RIFF").unwrap();
        let drums = lib.new_folder(&s, "Drums").unwrap();
        let kick = lib.rename(&kick, "Kick.wav").unwrap();
        assert_eq!(kick.name(), "Kick.wav");
        let other = lib.write_new(&s, "Other.wav", b"x").unwrap();
        assert!(lib.rename(&other, "Kick.wav").is_err());
        let copy = lib.copy(&kick, &s).unwrap();
        assert_eq!(copy.name(), "Kick 2.wav");
        let moved = lib.move_to(&copy, &drums).unwrap();
        assert_eq!(moved.display(), "Samples / Drums / Kick 2.wav");
        assert_eq!(lib.read(&moved, 100).unwrap(), b"RIFF");
        // A folder copy brings what is inside it.
        let dcopy = lib.copy(&drums, &Loc::top(Place::Kits)).unwrap();
        assert_eq!(names(&lib.list(&dcopy).unwrap()), ["Kick 2.wav"]);
        // Not into itself.
        assert!(lib.copy(&drums, &drums).is_err());
        assert!(lib.move_to(&s, &drums).is_err());
        let inner = lib.new_folder(&drums, "Inner").unwrap();
        assert!(lib.move_to(&drums, &inner).is_err());
        // Two names a folder could take: a new folder gets " 2".
        assert_eq!(lib.new_folder(&s, "Drums").unwrap().name(), "Drums 2");
    }

    #[test]
    fn delete_goes_to_the_trash_and_comes_back() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        let drums = lib.new_folder(&s, "Drums").unwrap();
        let kick = lib.write_new(&drums, "Kick.wav", b"abc").unwrap();
        let item = lib.delete(&kick).unwrap();
        assert!(lib.list(&drums).unwrap().is_empty());
        let t = lib.trash().unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].name, "Kick.wav");
        assert_eq!(t[0].from.as_ref(), Some(&kick));
        // The Trash is not a place to put things.
        assert!(lib.write_new(&Loc::top(Place::Trash), "x", b"x").is_err());
        // Back where it was; if the name is taken, with " 2".
        lib.write_new(&drums, "Kick.wav", b"new").unwrap();
        let back = lib.restore(&item.id).unwrap();
        assert_eq!(back.display(), "Samples / Drums / Kick 2.wav");
        assert_eq!(lib.read(&back, 10).unwrap(), b"abc");
        assert!(lib.trash().unwrap().is_empty());
        // A folder whose folder is gone comes back at the top of its place.
        let snare = lib.write_new(&drums, "Snare.wav", b"s").unwrap();
        let item = lib.delete(&snare).unwrap();
        lib.delete(&drums).unwrap();
        assert_eq!(
            lib.restore(&item.id).unwrap().display(),
            "Samples / Snare.wav"
        );
        // Emptying frees the bytes for good.
        assert!(lib.empty_trash().unwrap() >= 3 + 3);
        assert!(lib.trash().unwrap().is_empty());
        assert!(lib.restore("../../etc").is_err());
    }

    #[test]
    fn kinds_come_from_the_extension() {
        assert_eq!(Kind::of_file("Glass bell.preset"), Kind::Preset);
        // A kit is a folder holding kit.txt (kit.rs), never a file.
        assert_eq!(Kind::of_file("Boom bap.KIT"), Kind::Other);
        assert_eq!(Kind::of_file("Up down.arp"), Kind::Pattern);
        assert_eq!(Kind::of_file("Sequence01.MID"), Kind::Midi);
        assert_eq!(Kind::of_file("song.midi"), Kind::Midi);
        assert_eq!(Kind::of_file("Friday.set"), Kind::Set);
        assert_eq!(Kind::of_file("notes.txt"), Kind::Other);
        assert_eq!(Place::from_label("Instruments"), Some(Place::Instruments));
    }

    #[test]
    fn the_trash_lists_the_newest_first_even_in_the_same_second() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        // Twelve deletes in one second: the ids' counters pass 9 to 10,
        // which a plain string compare would put out of order.
        let mut want = Vec::new();
        for i in 1..=12 {
            let name = format!("Take {i}.wav");
            let f = lib.write_new(&s, &name, b"x").unwrap();
            lib.delete(&f).unwrap();
            want.insert(0, name);
        }
        let t = lib.trash().unwrap();
        if t.first().map(|x| x.deleted) == t.last().map(|x| x.deleted) {
            let got: Vec<_> = t.iter().map(|x| x.name.clone()).collect();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn a_cut_off_write_leaves_no_file_under_a_real_name() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Recordings);
        // A folder where the .part file would go makes the write fail.
        fs::create_dir(lib.root().join("Recordings").join("Take.wav.part")).unwrap();
        assert!(lib.write_new(&s, "Take.wav", b"x").is_err());
        assert!(lib.list(&s).unwrap().is_empty());
    }

    #[test]
    fn locs_round_trip_through_the_trash_line() {
        let l = Loc::new(Place::Samples, &["Drums", "Kick 1.wav"]).unwrap();
        assert_eq!(Loc::from_line(&l.to_line()), Some(l.clone()));
        assert_eq!(l.parent().unwrap().display(), "Samples / Drums");
        assert!(Loc::top(Place::Samples).contains(&l));
        assert!(!l.contains(&Loc::top(Place::Samples)));
        assert_eq!(Loc::from_line("Nowhere/x"), None);
        assert_eq!(Loc::from_line("Samples/../x"), None);
    }
}
