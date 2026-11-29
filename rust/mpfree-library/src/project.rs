//! Projects: one folder each in the library's Projects place, complete in
//! itself and readable on any computer.
//!
//! ```text
//! Projects/Night drive/
//!   project.txt            "mpfree-project 1", its check, then key = value lines (its lasting id among them)
//!   parts/<owner>.txt      one text file per engine (transport, sampler, synth, mixer ...)
//!   samples/<hash>.<ext>   every sound the project uses, copied in, named by content
//!   versions/<id>/         earlier saves: their project.txt and parts/
//!   manifest.txt           every part and sound with its size and hash (crate::manifest)
//! ```
//!
//! - **The browser owns the folder; each engine owns its part.** An engine
//!   implements [`Part`] (its text out, its text in). The browser never
//!   reads a part. A part no engine claims (a newer build's, a removed
//!   engine's) is kept when the project is saved again
//!   ([`Snapshot::keep_unknown`]).
//! - **Whole or nothing.** A save writes the new parts to a hidden
//!   folder, syncs them with `project.txt`'s new text beside them (a
//!   `.part` file), moves the old `parts/` into `versions/`, renames the
//!   new one into place and then the new `project.txt`. If power goes in between, opening the
//!   project finishes or undoes the save ([`Library::open_project`]): it
//!   never opens half of one.
//! - **Each save checks** (the SD card plan's B3c): project.txt's second
//!   line, `check = <32 hex digits>`, is a hash of the rest of it and of
//!   every part's bytes. A save whose check fails (a card pulled or the
//!   power cut while exFAT was writing) isn't opened: the newest earlier
//!   save that checks opens instead, and says so
//!   ([`Library::open_project_checked`]). A project.txt with no check
//!   line (a build from before checks) opens as it is.
//! - **Samples are copied in** and named by a 128-bit hash of their bytes
//!   and their length, so the same sound is stored once and a project
//!   never misses a sample because a drive is gone. Two different sounds
//!   with the same name are told apart by comparing their bytes.
//! - **Each project has a lasting id** ([`Meta::id`]): 32 hex digits made
//!   at its first save, kept by every save after it and by a rename, so a
//!   set list can find a song that was renamed or moved. A save into a
//!   new folder (Save As) gets a new id; a folder copied by hand carries
//!   its original's id, and the copy gets its own at its next save
//!   ([`Saved::copy_of`]).
//! - **Earlier saves are kept** ([`Library::versions`]), the newest
//!   `keep` of them, so going back is one tap.
//! - **Takes no save names any more go to the Trash** (the audio tracks
//!   rethink, phase 3b step 4). When a save lets the oldest earlier save
//!   go, the take files its audio tracks part named (the one part the
//!   library reads: its take lines' `file=`) are moved to the Trash,
//!   from where they can be put back, if they are audio track takes by
//!   name ([`is_take_file`]) and no part of this save or of an earlier one
//!   still kept mentions them. Never a file outside `samples/`, never a
//!   link, never on autosave's saves. Loop layers' recordings are kept
//!   the same way (phase 4c.6): the files its looper part names on its
//!   `layer` and `kept` lines ([`layer_files`]), `loop_<rec>.wav`.
//! - **Sounds an engine made** (a recording in RAM, a resample) come with
//!   the save as [`NewSample`]s, named by the engine for their content
//!   ([`Library::save_project_with`]). Each one the project's `samples/`
//!   doesn't have yet is written whole before any part is, so a part never
//!   names a sound that isn't there; one it has already is left as it is.

use crate::{name::valid_name, Library, Loc, Place, CARD_FOLDER, PROJECT_FILE};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The first line of `project.txt`.
pub const FORMAT: &str = "mpfree-project 1";
/// The largest part file.
pub const MAX_PART: usize = 4 << 20;
/// The most parts a project holds.
pub const MAX_PARTS: usize = 64;
/// Earlier saves kept by default.
pub const KEEP_VERSIONS: usize = 10;
/// `project.txt`'s line for what a project's parts mean together
/// (`format = 4`): mpfree opens only the format it writes. Every program
/// that writes a project for it writes the line (the pad player,
/// `mpfree-mpc-import`), so it lives here. The library's own first line
/// (`mpfree-project 1`) is the folder's format, not this.
pub const PARTS_FORMAT_KEY: &str = "format";
/// The project format written now: 4 since the pads part is the pad map
/// (the sampler refactor's step 15b; 3 since kits joined the list of
/// instruments, step 14). What it means is the pad player's
/// (`mpfree-app/src/project.rs`).
pub const PARTS_FORMAT: u32 = 4;
/// The project autosave writes to, at the top of Projects (Jay's pick, 14
/// Nov: one Autosave project). `Autosave 2` ... if a project of the
/// musician's own has the name ([`Library::autosave_project`]).
pub const AUTOSAVE: &str = "Autosave";
/// The project.txt key that marks autosave's project: `autosave = yes`.
pub const AUTOSAVE_KEY: &str = "autosave";

pub(crate) const PARTS: &str = "parts";
const NEW_PARTS: &str = ".parts-new";
/// The parts a save on the SD card has copied into `versions/` and is
/// letting go of: renamed so in place, never moved to another folder
/// there ([`Library::save_project_with`]).
const OLD_PARTS: &str = ".parts-old";
/// The SD card's projects folder, inside its [`CARD_FOLDER`]: `MPFree /
/// Projects` (the SD card plan's B3).
pub const CARD_PROJECTS: &str = "Projects";
/// The start of a sound's name in a project's samples folder while a save
/// writes it ([`write_samples`]).
const INCOMING: &str = ".incoming-";
pub(crate) const SAMPLES: &str = "samples";
const VERSIONS: &str = "versions";
/// The audio tracks' part, whose take lines name their files.
const TAKES_PART: &str = "audiotracks.txt";
/// The looper's part, whose layer and `kept` lines name loop layers'
/// recordings by their files (`mpfree_looper::save`, audio tracks phase
/// 4c.6).
const LOOPS_PART: &str = "looper.txt";
/// project.txt's second line's key: the save's check (B3c).
const CHECK_KEY: &str = "check";
/// [`Library::open_version`]'s id for the last save, read as it is
/// even when it doesn't check (screen 5b's Earlier saves lists it). No
/// earlier save has it: theirs never start with a dot.
pub const LAST_SAVE: &str = ".last";
/// The stick's work folder holding a copy of each SD card project's
/// last save, its `project.txt` and parts (not its sounds), by its id
/// (B3c): `.work/card-projects/<id>/`.
pub const CARD_COPIES: &str = "card-projects";
/// What a check's hash starts with, so a later way of checking can't be
/// mistaken for this one.
const CHECK_FORMAT: &[u8] = b"mpfree-check 1\n";

/// An engine's piece of a project.
pub trait Part {
    /// Its part file's name: `[a-z0-9._-]`, as the store's owners.
    fn owner(&self) -> &str;
    /// Its state as text.
    fn save(&self) -> String;
    /// Its state from text it saved before (or a newer build saved). An
    /// error leaves the engine as it was; the project still opens.
    fn load(&mut self, text: &str) -> Result<(), String>;
}

/// A part file's owner: 1 to 64 of `[a-z0-9._-]`, not starting with `.`.
pub fn valid_owner(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'))
}

/// How a sound an engine holds is written out (the sampler's WAV writer).
pub trait SampleData: Send + Sync {
    fn write_to(&self, out: &mut dyn Write) -> io::Result<()>;
}

/// Any `Fn(&mut dyn Write)` writes a sound: the app wraps the sampler's
/// WAV writer in one (`move |w: &mut dyn Write| wav::write(&sound, w)`).
impl<F> SampleData for F
where
    F: Fn(&mut dyn Write) -> io::Result<()> + Send + Sync,
{
    fn write_to(&self, out: &mut dyn Write) -> io::Result<()> {
        self(out)
    }
}

/// A sound to keep in a project's `samples/` with a save.
#[derive(Clone)]
pub struct NewSample {
    /// Its file name there, given by the engine and the same for the same
    /// sound (the sampler names it by the sound's id), so a file already
    /// there is this sound and is not written again.
    pub file: String,
    pub data: Arc<dyn SampleData>,
    /// The file it is copied from ([`NewSample::file`]).
    pub from: Option<PathBuf>,
    /// It may wait ([`NewSample::may_wait`]): when its file can't be
    /// opened, the save goes on without it and names it in
    /// [`Saved::waiting`].
    pub may_wait: bool,
}

impl NewSample {
    pub fn new(file: impl Into<String>, data: Arc<dyn SampleData>) -> NewSample {
        NewSample {
            file: file.into(),
            data,
            from: None,
            may_wait: false,
        }
    }

    /// The SD card plan's screen 4b: a project on the card saved on the
    /// stick while the card is out. A take whose file is on the card can't
    /// be read then: the save goes on without it (it is copied in at a
    /// later save, once the same card is back) instead of failing. Only a
    /// sound copied from a file ([`NewSample::file`]) can wait; one that
    /// opens is copied as any other, and a failure while copying still
    /// fails the save.
    pub fn may_wait(mut self) -> NewSample {
        self.may_wait = self.from.is_some();
        self
    }

    /// A sound already in a file (an audio track's take in its
    /// [`Library::work_dir`]), copied in whole with the save as any other
    /// (the project keeps its own copy). A link is not followed.
    pub fn file(file: impl Into<String>, path: PathBuf) -> NewSample {
        let from = path.clone();
        let mut s = NewSample::new(
            file,
            Arc::new(move |w: &mut dyn Write| {
                let mut f = OpenOptions::new()
                    .read(true)
                    .custom_flags(0x20000) // O_NOFOLLOW
                    .open(&path)?;
                io::copy(&mut f, w).map(|_| ())
            }),
        );
        s.from = Some(from);
        s
    }
}

impl std::fmt::Debug for NewSample {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NewSample({:?})", self.file)
    }
}

impl PartialEq for NewSample {
    fn eq(&self, o: &NewSample) -> bool {
        self.file == o.file && std::ptr::addr_eq(Arc::as_ptr(&self.data), Arc::as_ptr(&o.data))
    }
}

/// A file being written that may grow no bigger than [`crate::MAX_FILE`].
pub(crate) struct Capped<'a> {
    pub(crate) f: &'a mut File,
    pub(crate) n: u64,
}

impl Write for Capped<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.n += b.len() as u64;
        if self.n > crate::MAX_FILE {
            return Err(bad(io::ErrorKind::InvalidInput, "sample too big"));
        }
        self.f.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.f.flush()
    }
}

/// What `project.txt` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub name: String,
    /// Beats per minute.
    pub tempo: f64,
    /// Seconds since 1970 (UTC).
    pub created: u64,
    pub saved: u64,
    /// The build that saved it.
    pub app: String,
    /// The project's lasting id: 32 lowercase hex digits, or empty when it
    /// has none yet (never saved, or saved by a build from before ids).
    /// [`Library::save_project_with`] decides it: a caller leaves it empty.
    pub id: String,
    /// The folder it was saved in, beside its id: a folder copied by hand
    /// still names its original, which is how a save tells the copy from
    /// the original ([`Saved::copy_of`]).
    pub folder: String,
    /// Any other `key = value` lines, kept as they were.
    pub extra: Vec<(String, String)>,
}

impl Default for Meta {
    fn default() -> Meta {
        Meta {
            name: String::new(),
            tempo: 120.0,
            created: 0,
            saved: 0,
            app: String::new(),
            id: String::new(),
            folder: String::new(),
            extra: Vec::new(),
        }
    }
}

impl Meta {
    /// Whether this is autosave's project: its project.txt says
    /// `autosave = yes`.
    pub fn is_autosave(&self) -> bool {
        self.extra
            .iter()
            .any(|(k, v)| k == AUTOSAVE_KEY && v == "yes")
    }

    /// Marks this as autosave's project ([`Meta::is_autosave`]).
    pub fn mark_autosave(&mut self) {
        if !self.is_autosave() {
            self.extra
                .push((AUTOSAVE_KEY.to_string(), "yes".to_string()));
        }
    }

    /// Takes autosave's mark off: the work is saved into a project of
    /// the musician's (a set's song keeping its changes made on stage).
    pub fn clear_autosave(&mut self) {
        self.extra.retain(|(k, _)| k != AUTOSAVE_KEY);
    }

    pub fn to_text(&self) -> String {
        let mut s = format!(
            "{FORMAT}\nname = {}\ntempo = {}\ncreated = {}\nsaved = {}\napp = {}\n",
            one_line(&self.name),
            self.tempo,
            self.created,
            self.saved,
            one_line(&self.app)
        );
        if valid_id(&self.id) {
            s.push_str(&format!("id = {}\n", self.id));
            if !one_line(&self.folder).is_empty() {
                s.push_str(&format!("folder = {}\n", one_line(&self.folder)));
            }
        }
        for (k, v) in &self.extra {
            s.push_str(&format!("{} = {}\n", one_line(k), one_line(v)));
        }
        s
    }

    pub fn parse(text: &str) -> io::Result<Meta> {
        let mut lines = text.lines();
        if lines.next().map(str::trim) != Some(FORMAT) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("not an {FORMAT} file"),
            ));
        }
        let mut m = Meta::default();
        for line in lines.map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "name" => m.name = v.to_string(),
                "tempo" => {
                    if let Some(t) = v.parse::<f64>().ok().filter(|t| (1.0..=999.0).contains(t)) {
                        m.tempo = t;
                    }
                }
                "created" => m.created = v.parse().unwrap_or(0),
                "saved" => m.saved = v.parse().unwrap_or(0),
                "app" => m.app = v.to_string(),
                // An id that isn't 32 hex digits is no id: the next save
                // gives the project one.
                "id" => {
                    let v = v.to_ascii_lowercase();
                    m.id = if valid_id(&v) { v } else { String::new() };
                }
                "folder" => m.folder = v.to_string(),
                // Each save writes its own ([`project_text`]).
                CHECK_KEY => {}
                _ => m.extra.push((k.to_string(), v.to_string())),
            }
        }
        Ok(m)
    }
}

fn one_line(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Whether `s` is a project id: 32 lowercase hex digits ([`Meta::id`]).
pub fn valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A new project id: 128 random bits as 32 hex digits. The bits come from
/// the hasher keys the standard library seeds from the system's random
/// source, mixed with the time and a count, so two ids made in the same
/// moment still differ.
pub fn new_id() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher as _};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let mut id = String::with_capacity(32);
    for half in 0..2u8 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(now);
        h.write_u64(n);
        h.write_u8(half);
        id.push_str(&format!("{:016x}", h.finish()));
    }
    id
}

/// How a save went ([`Library::save_project_with`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// The project's lasting id now ([`Meta::id`]).
    pub id: String,
    /// The project was a copy of this one, made outside mpfree (a folder
    /// copied by hand, so it carried the other's id): it has its own id
    /// now, and the other keeps its id.
    pub copy_of: Option<String>,
    /// Audio track takes moved to the Trash, as neither this save nor an
    /// earlier one still kept names them.
    pub cleared: usize,
    /// Sounds that waited ([`NewSample::may_wait`]): their files couldn't
    /// be opened (on the SD card, which is out), so this save hasn't got
    /// them yet.
    pub waiting: Vec<String>,
    /// A save on the SD card whose copy on the stick (its `project.txt`
    /// and parts, B3c) couldn't be made: why. The save itself landed.
    pub no_stick_copy: Option<String>,
}

/// A whole project as text: its meta and its parts by owner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub meta: Meta,
    pub parts: Vec<(String, String)>,
}

impl Snapshot {
    /// The parts of these engines, as they are now.
    pub fn from_parts(meta: Meta, parts: &[&dyn Part]) -> Snapshot {
        Snapshot {
            meta,
            parts: parts
                .iter()
                .map(|p| (p.owner().to_string(), p.save()))
                .collect(),
        }
    }

    pub fn part(&self, owner: &str) -> Option<&str> {
        self.parts
            .iter()
            .find(|(o, _)| o == owner)
            .map(|(_, t)| t.as_str())
    }

    /// Adds the parts of `old` that this snapshot has none of, so a part
    /// no engine claims survives a save.
    pub fn keep_unknown(&mut self, old: &Snapshot) {
        for (o, t) in &old.parts {
            if self.part(o).is_none() {
                self.parts.push((o.clone(), t.clone()));
            }
        }
    }

    /// Gives each engine its part; returns the owners whose load failed,
    /// with why. Engines with no part keep their state.
    pub fn load_into(&self, parts: &mut [&mut dyn Part]) -> Vec<(String, String)> {
        let mut failed = Vec::new();
        for p in parts.iter_mut() {
            if let Some(t) = self.part(p.owner()) {
                if let Err(e) = p.load(t) {
                    failed.push((p.owner().to_string(), e));
                }
            }
        }
        failed
    }
}

/// A project opened ([`Library::open_project_checked`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub snap: Snapshot,
    /// Its last save didn't check, so this earlier one opened.
    pub fell_back: Option<FellBack>,
}

/// An open that fell back to an earlier save (the SD card plan's screen
/// 5b): the last save didn't check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FellBack {
    /// When the last save was made, if its project.txt still says.
    pub last: Option<u64>,
    /// The earlier save that opened: its id in `versions/` (empty for
    /// the stick's copy) and when it was made.
    pub version: String,
    pub saved: u64,
    /// What opened is the stick's copy of an SD card project's last good
    /// save (B3c), newer than any earlier save on the card that checks.
    pub from_stick: bool,
}

/// Whether a save's project.txt and parts are the ones it wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveCheck {
    Checks,
    /// A project.txt with no check line: a build from before checks.
    NoCheck,
    /// Not the save written: project.txt isn't whole, or a part changed,
    /// went or came.
    DoesntCheck,
}

/// A save's check: a hash of project.txt's lines after the check line
/// and of each part, by owner, with its length.
fn check_hash<'a>(rest: &str, parts: impl Iterator<Item = (&'a str, &'a [u8])>) -> String {
    let mut h = Hasher::new();
    h.update(CHECK_FORMAT);
    h.update(rest.as_bytes());
    for (owner, bytes) in parts {
        h.update(owner.as_bytes());
        h.update(format!("\n{}\n", bytes.len()).as_bytes());
        h.update(bytes);
    }
    h.hex()
}

/// project.txt as a save writes it: `meta`'s text with its check, the
/// second line, for `parts` (as written: one file an owner, the last
/// text given for it).
pub(crate) fn project_text(meta: &Meta, parts: &[(String, String)]) -> String {
    let text = meta.to_text();
    let (first, rest) = text.split_once('\n').unwrap_or((text.as_str(), ""));
    let by_owner: std::collections::BTreeMap<&str, &[u8]> = parts
        .iter()
        .map(|(o, t)| (o.as_str(), t.as_bytes()))
        .collect();
    let check = check_hash(rest, by_owner.into_iter());
    format!("{first}\n{CHECK_KEY} = {check}\n{rest}")
}

/// Whether project.txt's `text` and the parts in `parts_dir` check.
fn save_checks(text: &[u8], parts_dir: &Path) -> SaveCheck {
    let Ok(text) = std::str::from_utf8(text) else {
        return SaveCheck::DoesntCheck;
    };
    let Some((first, after)) = text.split_once('\n') else {
        return SaveCheck::DoesntCheck;
    };
    if first.trim() != FORMAT {
        return SaveCheck::DoesntCheck;
    }
    let (line, rest) = after.split_once('\n').unwrap_or((after, ""));
    let Some(want) = line
        .split_once('=')
        .filter(|(k, _)| k.trim() == CHECK_KEY)
        .map(|(_, v)| v.trim())
    else {
        return SaveCheck::NoCheck;
    };
    let Ok(parts) = part_bytes(parts_dir) else {
        return SaveCheck::DoesntCheck;
    };
    let got = check_hash(rest, parts.iter().map(|(o, b)| (o.as_str(), b.as_slice())));
    if got == want {
        SaveCheck::Checks
    } else {
        SaveCheck::DoesntCheck
    }
}

/// The part files in `parts_dir`, by owner, as bytes. Anything there by a
/// part's name that isn't a file of a part's size is an error.
fn part_bytes(parts_dir: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut parts = Vec::new();
    for e in fs::read_dir(parts_dir)? {
        let e = e?;
        let Some(name) = e.file_name().into_string().ok() else {
            continue;
        };
        let Some(owner) = name.strip_suffix(".txt").filter(|o| valid_owner(o)) else {
            continue;
        };
        let m = fs::symlink_metadata(e.path())?;
        if !m.is_file() || m.len() > MAX_PART as u64 {
            return Err(bad(io::ErrorKind::InvalidData, format!("part {name}")));
        }
        parts.push((owner.to_string(), fs::read(e.path())?));
    }
    parts.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(parts)
}

/// An earlier save.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub id: String,
    pub saved: u64,
}

pub(crate) fn bad(kind: io::ErrorKind, s: impl Into<String>) -> io::Error {
    io::Error::new(kind, s.into())
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

pub(crate) fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_unsynced(path, bytes)?.sync_all()
}

/// Writes a file without waiting for the disk: a save writes all its files
/// this way, then makes them durable together with [`sync_files`] before
/// anything is renamed into place.
fn write_unsynced(path: &Path, bytes: &[u8]) -> io::Result<File> {
    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .custom_flags(0x20000) // O_NOFOLLOW
        .open(path)?;
    f.write_all(bytes)?;
    Ok(f)
}

/// Makes every file written so far durable, with as few flushes of the disk
/// as the program allows: one call of the flush set with
/// [`crate::set_flush`] (the pad player sets the system's `sync`, which
/// writes everything out and commits once, where a sync of each file
/// commits once per file: on the MPC's USB stick, about a second each), or
/// else a sync of each file.
fn sync_files(files: &[File]) -> io::Result<()> {
    if let Some(flush) = crate::flush() {
        flush();
        return Ok(());
    }
    for f in files {
        f.sync_all()?;
    }
    Ok(())
}

pub(crate) fn real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_dir())
}

/// Two 64-bit FNV-1a hashes with different seeds, read in chunks.
#[derive(Clone, Copy)]
pub(crate) struct Hasher {
    a: u64,
    b: u64,
    len: u64,
}

impl Hasher {
    pub(crate) fn new() -> Hasher {
        Hasher {
            a: 0xcbf2_9ce4_8422_2325,
            b: 0x6c62_272e_07bb_0142,
            len: 0,
        }
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) {
        for &x in bytes {
            self.a = (self.a ^ u64::from(x)).wrapping_mul(0x0000_0100_0000_01b3);
            self.b = (self.b ^ u64::from(x))
                .wrapping_mul(0x0000_0100_0000_01b3)
                .rotate_left(5);
        }
        self.len += bytes.len() as u64;
    }

    fn name(&self) -> String {
        format!("{}-{}", self.hex(), self.len)
    }

    /// The two hashes as 32 hex digits (no length).
    pub(crate) fn hex(&self) -> String {
        format!("{:016x}{:016x}", self.a, self.b)
    }
}

fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let (fa, fb) = (File::open(a)?, File::open(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let (mut ra, mut rb) = (BufReader::new(fa), BufReader::new(fb));
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let n = ra.read(&mut ba)?;
        if n == 0 {
            return Ok(true);
        }
        rb.read_exact(&mut bb[..n])?;
        if ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

impl Library {
    /// A project's `samples/` folder, where its saves keep its sounds (an
    /// engine that keeps files of its own learns where they went once a
    /// save has finished: the audio tracks' takes).
    pub fn samples_dir(&self, project: &Loc) -> io::Result<PathBuf> {
        Ok(self.project_dir(project)?.join(SAMPLES))
    }

    pub(crate) fn project_dir(&self, project: &Loc) -> io::Result<PathBuf> {
        if !Library::is_project_loc(project) {
            return Err(bad(
                io::ErrorKind::InvalidInput,
                "a project is a folder at the top of Projects, or of the SD card's MPFree / Projects",
            ));
        }
        self.path(project)
    }

    /// The SD card's projects folder: `MPFree / Projects` on the card (the
    /// SD card plan's B3).
    pub fn card_projects() -> Loc {
        Loc::top(Place::Card)
            .join(CARD_FOLDER)
            .and_then(|l| l.join(CARD_PROJECTS))
            .expect("valid names")
    }

    /// Whether `loc` names a project's folder: one at the top of
    /// Projects, or at the top of the SD card's `MPFree / Projects`.
    pub fn is_project_loc(loc: &Loc) -> bool {
        match loc.place {
            Place::Projects => loc.names().len() == 1,
            Place::Card => {
                loc.names().len() == 3 && loc.names()[..2] == [CARD_FOLDER, CARD_PROJECTS]
            }
            _ => false,
        }
    }

    /// A name for a new project that needs no typing:
    /// `Project 2026-11-11 21.04`, or ` 2` ... if taken.
    pub fn new_project_name(&self, now_utc: u64) -> String {
        let (y, mo, d, h, mi) = civil(now_utc);
        let base = format!("Project {y:04}-{mo:02}-{d:02} {h:02}.{mi:02}");
        crate::unique_folder_name(&base, |n| self.project_name_taken(n))
    }

    /// A name for a new project beside project `name`, kept as it was:
    /// `Night drive 2`, or ` 3` ... if taken.
    pub fn copy_project_name(&self, name: &str) -> String {
        crate::unique_folder_name(name, |n| self.project_name_taken(n))
    }

    /// Whether a project folder called `name` is in the stick's Projects
    /// or, while the card is in, the card's MPFree / Projects: Projects
    /// lists both (the SD card plan's screen 5a), so a new name is free on
    /// both.
    fn project_name_taken(&self, name: &str) -> bool {
        [Loc::top(Place::Projects), Library::card_projects()]
            .iter()
            .any(|top| top.join(name).is_ok_and(|l| self.exists(&l)))
    }

    /// The project autosave writes to: `Projects/Autosave` when it is not
    /// there yet or is autosave's own (`autosave = yes`), else `Autosave 2`,
    /// `Autosave 3` ...: autosave never writes over a project of the
    /// musician's.
    pub fn autosave_project(&self) -> io::Result<Loc> {
        for n in 1..=99 {
            let name = match n {
                1 => AUTOSAVE.to_string(),
                n => format!("{AUTOSAVE} {n}"),
            };
            let loc = Loc::top(Place::Projects).join(&name)?;
            let dir = self.project_dir(&loc)?;
            if fs::symlink_metadata(&dir).is_err() {
                return Ok(loc);
            }
            let ours = fs::read_to_string(dir.join(PROJECT_FILE))
                .ok()
                .and_then(|t| Meta::parse(&t).ok())
                .is_some_and(|m| m.is_autosave());
            if ours && real_dir(&dir) {
                return Ok(loc);
            }
        }
        Err(bad(
            io::ErrorKind::AlreadyExists,
            "every name for the autosave is taken",
        ))
    }

    /// Autosave's project and its project.txt, if there is one
    /// ([`Library::autosave_project`]).
    pub fn autosave_meta(&self) -> Option<(Loc, Meta)> {
        let loc = self.autosave_project().ok()?;
        let meta = self.project_meta(&loc).ok()?;
        meta.is_autosave().then_some((loc, meta))
    }

    /// Sets autosave's project aside as a project of its own, named for
    /// when it was written (`Unsaved 2026-11-14 06.50`, or ` 2` ... if
    /// taken), so that autosave can't write over it. It keeps its mark:
    /// it opens as unsaved work, as autosave's own does.
    pub fn keep_autosave(&self, autosave: &Loc, saved: u64) -> io::Result<Loc> {
        let (y, mo, d, h, mi) = civil(saved);
        let base = format!("Unsaved {y:04}-{mo:02}-{d:02} {h:02}.{mi:02}");
        let name = crate::unique_folder_name(&base, |n| {
            Loc::top(Place::Projects)
                .join(n)
                .is_ok_and(|l| self.exists(&l))
        });
        self.rename(autosave, &name)
    }

    /// A project's project.txt (not its parts).
    pub fn project_meta(&self, project: &Loc) -> io::Result<Meta> {
        Meta::parse(&fs::read_to_string(
            self.project_dir(project)?.join(PROJECT_FILE),
        )?)
    }

    /// Saves a project: makes its folder the first time, then saves
    /// whole or not at all, keeping the newest `keep` earlier saves.
    pub fn save_project(&self, project: &Loc, snap: &Snapshot, keep: usize) -> io::Result<Saved> {
        self.save_project_with(project, snap, keep, &[])
    }

    /// [`Library::save_project`], first writing each of `samples` the
    /// project's `samples/` doesn't have yet (whole: a `.part` file,
    /// synced, renamed). If one can't be written, nothing of the save is:
    /// the last save stands.
    ///
    /// The save decides the project's lasting id ([`Meta::id`]): the one
    /// its folder's project.txt has (every save into a folder keeps it),
    /// else the one `snap` comes with, else a new one. If another project
    /// carries that id and is still in the folder it was saved in, this
    /// one is a copy of it made outside mpfree, and gets a new id
    /// ([`Saved::copy_of`]). Autosave's project has no id.
    pub fn save_project_with(
        &self,
        project: &Loc,
        snap: &Snapshot,
        keep: usize,
        samples: &[NewSample],
    ) -> io::Result<Saved> {
        // On the SD card, only while it is open for saving, in its own
        // MPFree / Projects (made the first time).
        let on_card = project.place == Place::Card;
        if on_card {
            self.check_writable(project)?;
            let top = self.path(&Library::card_projects())?;
            if !real_dir(&top) {
                fs::create_dir(&top)?;
                sync_dir(top.parent().expect("in MPFree"))?;
            }
        }
        let dir = self.project_dir(project)?;
        for s in samples {
            if !valid_name(&s.file) {
                return Err(bad(
                    io::ErrorKind::InvalidInput,
                    format!("bad sample name {:?}", s.file),
                ));
            }
        }
        if snap.parts.len() > MAX_PARTS {
            return Err(bad(io::ErrorKind::InvalidInput, "too many parts"));
        }
        for (o, t) in &snap.parts {
            if !valid_owner(o) || t.len() > MAX_PART {
                return Err(bad(
                    io::ErrorKind::InvalidInput,
                    format!("part {o:?} has a bad name or is too big"),
                ));
            }
        }
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.file_type().is_dir() => {}
            Ok(_) => return Err(bad(io::ErrorKind::AlreadyExists, "not a project folder")),
            Err(_) => {
                fs::create_dir(&dir)?;
                sync_dir(dir.parent().expect("in Projects"))?;
            }
        }
        self.recover(&dir)?;
        let mut meta = snap.meta.clone();
        let saved = self.lasting_id(project, &dir, &mut meta);
        for sub in [SAMPLES, VERSIONS] {
            if !real_dir(&dir.join(sub)) {
                fs::create_dir(dir.join(sub))?;
            }
        }
        // 0. The sounds the parts name that aren't there yet, and 1. the new
        // parts in a hidden folder: all written first, then made durable
        // together (one flush, not one per file), and only then the sounds
        // renamed into place, so a sound's name never holds half a file.
        let (incoming, waiting) = write_samples(&dir.join(SAMPLES), samples)?;
        let new = dir.join(NEW_PARTS);
        let written = (|| {
            if real_dir(&new) {
                fs::remove_dir_all(&new)?;
            }
            fs::create_dir(&new)?;
            let mut files = Vec::with_capacity(snap.parts.len() + 2);
            for (o, t) in &snap.parts {
                files.push(write_unsynced(&new.join(format!("{o}.txt")), t.as_bytes())?);
            }
            files.push(File::open(&new)?);
            sync_files(&files)?;
            // What syncfs doesn't promise elsewhere: the folder itself.
            sync_dir(&new)
        })();
        if let Err(e) = written {
            for (tmp, _) in &incoming {
                let _ = fs::remove_file(tmp);
            }
            return Err(e);
        }
        place_samples(&dir.join(SAMPLES), &incoming)?;
        // 1b. project.txt for the new parts, beside them and whole, so a
        // save cut off once they are in is finished by the next open
        // (recover: it goes in if it checks against the parts in place).
        let part = dir.join(format!("{PROJECT_FILE}.part"));
        write_synced(&part, project_text(&meta, &snap.parts).as_bytes())?;
        // 2. The old save into versions/, with its project.txt.
        let parts = dir.join(PARTS);
        if real_dir(&parts) {
            let id = format!("{}-{}", snap.meta.saved, std::process::id());
            let id = crate::unique_folder_name(&id, |n| dir.join(VERSIONS).join(n).exists());
            let v = dir.join(VERSIONS).join(&id);
            if on_card {
                // On the SD card nothing moves to another folder until
                // Akai's kernel's exFAT move is checked: the old parts are
                // copied whole into a hidden folder in versions/, synced,
                // and that renamed to its id (a shorter name, so exFAT
                // renames it in place); then the old parts are renamed
                // aside in place, and go once the new are in (recover
                // finishes a save cut off anywhere here).
                let tmp = dir.join(VERSIONS).join(format!(".{id}.part"));
                fs::create_dir(&tmp)?;
                if let Ok(old) = fs::read(dir.join(PROJECT_FILE)) {
                    write_synced(&tmp.join(PROJECT_FILE), &old)?;
                }
                crate::copy_tree(&parts, &tmp.join(PARTS), 0)?;
                sync_dir(&tmp)?;
                fs::rename(&tmp, &v)?;
                sync_dir(&dir.join(VERSIONS))?;
                fs::rename(&parts, dir.join(OLD_PARTS))?;
            } else {
                fs::create_dir(&v)?;
                if let Ok(old) = fs::read(dir.join(PROJECT_FILE)) {
                    write_synced(&v.join(PROJECT_FILE), &old)?;
                }
                sync_dir(&v)?;
                fs::rename(&parts, v.join(PARTS))?;
                sync_dir(&dir.join(VERSIONS))?;
            }
        }
        // 3. The new parts into place, then project.txt.
        fs::rename(&new, &parts)?;
        sync_dir(&dir)?;
        if real_dir(&dir.join(OLD_PARTS)) {
            crate::remove_tree(&dir.join(OLD_PARTS), 0)?;
            sync_dir(&dir)?;
        }
        fs::rename(&part, dir.join(PROJECT_FILE))?;
        sync_dir(&dir)?;
        let let_go = self.prune_versions(&dir, keep);
        let mut saved = saved;
        if !meta.is_autosave() {
            saved.cleared = self.clear_takes(project, &dir, let_go);
        }
        saved.waiting = waiting;
        if on_card && !meta.is_autosave() {
            // B3c: the save's small files kept on the stick too, for an
            // open whose save on the card doesn't check. The save stands
            // either way; the browser says when the copy wasn't made.
            saved.no_stick_copy = self
                .keep_card_copy(&dir, &saved.id)
                .err()
                .map(|e| e.to_string());
        }
        Ok(saved)
    }

    /// A copy of the card project in `dir`'s last save (its project.txt
    /// and parts) on the stick, in [`CARD_COPIES`] under its id: made whole
    /// beside, synced, then put in place of the one before.
    fn keep_card_copy(&self, dir: &Path, id: &str) -> io::Result<()> {
        if !valid_id(id) {
            return Ok(());
        }
        let top = self.work_dir(CARD_COPIES)?;
        let (tmp, old, at) = (
            top.join(format!(".{id}.part")),
            top.join(format!(".{id}.old")),
            top.join(id),
        );
        for p in [&tmp, &old] {
            if real_dir(p) {
                crate::remove_tree(p, 0)?;
            }
        }
        fs::create_dir(&tmp)?;
        write_synced(&tmp.join(PROJECT_FILE), &fs::read(dir.join(PROJECT_FILE))?)?;
        crate::copy_tree(&dir.join(PARTS), &tmp.join(PARTS), 0)?;
        sync_dir(&tmp)?;
        if real_dir(&at) {
            fs::rename(&at, &old)?;
        }
        fs::rename(&tmp, &at)?;
        sync_dir(&top)?;
        if real_dir(&old) {
            crate::remove_tree(&old, 0)?;
        }
        Ok(())
    }

    /// Removes a card project's copy on the stick (B3c): the project
    /// was deleted for good. A copy that can't be removed stays, unused.
    pub(crate) fn drop_card_copy(&self, id: &str) {
        let top = self.root().join(crate::WORK).join(CARD_COPIES);
        if valid_id(id) && real_dir(&top.join(id)) {
            let _ = crate::remove_tree(&top.join(id), 0);
            let _ = sync_dir(&top);
        }
    }

    /// The stick's copy of a card project's last save (B3c), if it
    /// checks: found by the project's id when its project.txt still says
    /// it, else by the folder it was saved in. With when it was made.
    fn card_copy(&self, id: Option<&str>, folder: &str) -> Option<(Snapshot, u64)> {
        let top = self.root().join(crate::WORK).join(CARD_COPIES);
        let dirs: Vec<PathBuf> = match id.filter(|i| valid_id(i)) {
            Some(id) => vec![top.join(id)],
            None => fs::read_dir(&top)
                .ok()?
                .filter_map(Result::ok)
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .map(|e| e.path())
                .collect(),
        };
        dirs.into_iter()
            .filter(|d| real_dir(d))
            .filter_map(|d| {
                let t = fs::read(d.join(PROJECT_FILE)).ok()?;
                if save_checks(&t, &d.join(PARTS)) != SaveCheck::Checks {
                    return None;
                }
                let snap = snapshot_of(t, &d.join(PARTS)).ok()?;
                (id.is_some() || snap.meta.folder == folder).then_some(snap)
            })
            .max_by_key(|s| s.meta.saved)
            .map(|s| {
                let saved = s.meta.saved;
                (s, saved)
            })
    }

    /// Moves to the Trash each of `takes` (take files an earlier save let
    /// go of named) that is an audio track take by name, a file in the
    /// project's `samples/`, and mentioned in no part kept: this save's
    /// and each earlier one's. If a kept part can't be read, nothing is
    /// moved. How many were.
    fn clear_takes(&self, project: &Loc, dir: &Path, mut takes: Vec<String>) -> usize {
        takes.retain(|n| valid_name(n) && is_take_file(n));
        takes.sort();
        takes.dedup();
        if takes.is_empty() {
            return 0;
        }
        let mut kept = vec![dir.join(PARTS)];
        let Ok(versions) = fs::read_dir(dir.join(VERSIONS)) else {
            return 0;
        };
        for e in versions {
            let Ok(e) = e else {
                return 0;
            };
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                kept.push(e.path().join(PARTS));
            }
        }
        let mut texts = Vec::new();
        for parts in kept {
            let Ok(rd) = fs::read_dir(&parts) else {
                if parts.exists() {
                    return 0;
                }
                continue;
            };
            for e in rd {
                let Ok(e) = e else {
                    return 0;
                };
                match fs::read(e.path()) {
                    Ok(b) => texts.push(String::from_utf8_lossy(&b).into_owned()),
                    Err(_) => return 0,
                }
            }
        }
        let samples = dir.join(SAMPLES);
        let mut cleared = 0;
        for name in takes {
            if texts.iter().any(|t| t.contains(name.as_str()))
                || !fs::symlink_metadata(samples.join(&name)).is_ok_and(|m| m.is_file())
            {
                continue;
            }
            let at = project.join(SAMPLES).and_then(|l| l.join(&name));
            if at.and_then(|l| self.delete(&l)).is_ok() {
                cleared += 1;
            }
        }
        cleared
    }

    /// The id a save of `project` (in `dir`) writes, put in `meta` with
    /// the folder's name ([`Library::save_project_with`]).
    fn lasting_id(&self, project: &Loc, dir: &Path, meta: &mut Meta) -> Saved {
        if meta.is_autosave() {
            meta.id.clear();
            meta.folder.clear();
            return Saved::default();
        }
        let folder = project.name().to_string();
        let kept = read_meta(&dir.join(PROJECT_FILE))
            .map(|m| m.id)
            .filter(|id| valid_id(id))
            .or_else(|| Some(meta.id.clone()).filter(|id| valid_id(id)));
        let top = project
            .parent()
            .unwrap_or_else(|| Loc::top(Place::Projects));
        let copy_of = kept
            .as_deref()
            .and_then(|id| self.home_of(&top, id, &folder));
        let id = match kept {
            Some(id) if copy_of.is_none() => id,
            _ => new_id(),
        };
        meta.id = id.clone();
        meta.folder = folder;
        Saved {
            id,
            copy_of,
            ..Saved::default()
        }
    }

    /// The project in `top` (Projects, or the SD card's MPFree /
    /// Projects), other than `except`, that has `id` and is still in the
    /// folder it was saved in ([`Meta::folder`]), if there is one. Reads
    /// each project's project.txt.
    fn home_of(&self, top: &Loc, id: &str, except: &str) -> Option<String> {
        let top = self.path(top).ok()?;
        let mut found: Vec<String> = fs::read_dir(top)
            .ok()?
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if name == except || name.starts_with('.') {
                    return None;
                }
                let m = read_meta(&e.path().join(PROJECT_FILE))?;
                (m.id == id && m.folder == name).then_some(name)
            })
            .collect();
        found.sort_by(|a, b| crate::natural_cmp(a, b));
        found.into_iter().next()
    }

    /// Finishes a save that was cut off: new parts written but not moved
    /// in yet go in; new parts half written go away.
    fn recover(&self, dir: &Path) -> io::Result<()> {
        let (parts, new) = (dir.join(PARTS), dir.join(NEW_PARTS));
        // A save on the SD card cut off after its old parts were copied
        // into versions/ and renamed aside: the new parts were whole, so
        // they go in, and then the old go. With no new parts (never so
        // far), the old are put back.
        let old = dir.join(OLD_PARTS);
        if real_dir(&old) {
            if !real_dir(&parts) {
                if real_dir(&new) {
                    fs::rename(&new, &parts)?;
                } else {
                    fs::rename(&old, &parts)?;
                }
                sync_dir(dir)?;
            }
            if real_dir(&old) {
                crate::remove_tree(&old, 0)?;
                sync_dir(dir)?;
            }
        }
        // A copy into versions/ on the card cut off before it was named.
        if let Ok(rd) = fs::read_dir(dir.join(VERSIONS)) {
            for e in rd.filter_map(Result::ok) {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.')
                    && name.ends_with(".part")
                    && e.file_type().is_ok_and(|t| t.is_dir())
                {
                    crate::remove_tree(&e.path(), 0)?;
                }
            }
        }
        if real_dir(&new) {
            if real_dir(&parts) {
                // Cut off before step 2 finished: the old save stands.
                fs::remove_dir_all(&new)?;
            } else {
                // Cut off between steps 2 and 3: the new parts were whole.
                fs::rename(&new, &parts)?;
            }
            sync_dir(dir)?;
        }
        // project.txt for the parts now in place, written before the cut:
        // in, if it checks against them (that save's parts got in whole);
        // else it goes, and the last save stands.
        let part = dir.join(format!("{PROJECT_FILE}.part"));
        if fs::symlink_metadata(&part).is_ok_and(|m| m.is_file()) {
            if fs::read(&part).is_ok_and(|t| save_checks(&t, &parts) == SaveCheck::Checks) {
                fs::rename(&part, dir.join(PROJECT_FILE))?;
                sync_dir(dir)?;
            } else {
                let _ = fs::remove_file(&part);
            }
        }
        // Sounds a cut-off save wrote but never named (write_samples):
        // files only, never a link.
        if let Ok(rd) = fs::read_dir(dir.join(SAMPLES)) {
            for e in rd.filter_map(Result::ok) {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(INCOMING)
                    && name.ends_with(".part")
                    && e.file_type().is_ok_and(|t| t.is_file())
                {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        Ok(())
    }

    /// Lets go of all but the newest `keep` earlier saves: the take files
    /// their audio tracks parts named, and the loop layers' recordings
    /// their looper parts named.
    fn prune_versions(&self, dir: &Path, keep: usize) -> Vec<String> {
        let mut takes = Vec::new();
        let mut v = self.read_versions(dir);
        if v.len() > keep {
            for old in v.drain(keep..) {
                let at = dir.join(VERSIONS).join(&old.id);
                if let Ok(t) = fs::read_to_string(at.join(PARTS).join(TAKES_PART)) {
                    takes.extend(take_files(&t).map(str::to_string));
                }
                if let Ok(t) = fs::read_to_string(at.join(PARTS).join(LOOPS_PART)) {
                    takes.extend(layer_files(&t).map(str::to_string));
                }
                let _ = fs::remove_dir_all(dir.join(VERSIONS).join(&old.id));
            }
            let _ = sync_dir(&dir.join(VERSIONS));
        }
        takes
    }

    fn read_versions(&self, dir: &Path) -> Vec<Version> {
        let mut out: Vec<Version> = fs::read_dir(dir.join(VERSIONS))
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .filter_map(|e| {
                        let id = e.file_name().into_string().ok()?;
                        if id.starts_with('.') {
                            return None;
                        }
                        let saved = fs::read_to_string(e.path().join(PROJECT_FILE))
                            .ok()
                            .and_then(|t| Meta::parse(&t).ok())
                            .map(|m| m.saved)
                            .unwrap_or(0);
                        Some(Version { id, saved })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by(|a, b| {
            b.saved
                .cmp(&a.saved)
                .then_with(|| crate::natural_cmp(&b.id, &a.id))
        });
        out
    }

    /// Earlier saves of a project, newest first.
    pub fn versions(&self, project: &Loc) -> io::Result<Vec<Version>> {
        Ok(self.read_versions(&self.project_dir(project)?))
    }

    /// Opens a project (finishing a save that was cut off first): its
    /// last save, or, when that doesn't check, the newest earlier save
    /// that does ([`Library::open_project_checked`]).
    pub fn open_project(&self, project: &Loc) -> io::Result<Snapshot> {
        self.open_project_checked(project).map(|o| o.snap)
    }

    /// Opens a project (finishing a save that was cut off first) and says
    /// whether its last save opened (the SD card plan's screen 5b).
    ///
    /// The last save opens if it checks, or has no check (a build from
    /// before checks saved it). If it doesn't check, the newest earlier
    /// save that does opens instead, and nothing is deleted: the next
    /// save keeps the one that didn't check as an earlier save. If none
    /// does, nothing opens.
    ///
    /// A project on an SD card open read only is read as it is: nothing
    /// is finished on a card that can't be written, and a save cut off
    /// after its old parts went aside is read from its new parts (whole
    /// by then) with its new project.txt, so it opens as the save that
    /// was being made.
    pub fn open_project_checked(&self, project: &Loc) -> io::Result<Opened> {
        let dir = self.project_dir(project)?;
        if !real_dir(&dir) {
            return Err(bad(
                io::ErrorKind::NotFound,
                format!("no project {}", project.name()),
            ));
        }
        let (text, parts) = self.last_save(project, &dir)?;
        let text = match text {
            Ok(t) if save_checks(&t, &parts) != SaveCheck::DoesntCheck => {
                return Ok(Opened {
                    snap: snapshot_of(t, &parts)?,
                    fell_back: None,
                })
            }
            Ok(t) => Some(t),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let last_meta = text
            .and_then(|t| String::from_utf8(t).ok())
            .and_then(|t| Meta::parse(&t).ok());
        let last = last_meta.as_ref().map(|m| m.saved).filter(|&s| s > 0);
        let earlier = self.read_versions(&dir).into_iter().find_map(|v| {
            let at = dir.join(VERSIONS).join(&v.id);
            let t = fs::read(at.join(PROJECT_FILE)).ok()?;
            if save_checks(&t, &at.join(PARTS)) == SaveCheck::DoesntCheck {
                return None;
            }
            Some((snapshot_of(t, &at.join(PARTS)).ok()?, v))
        });
        // A card project: the stick's copy of its last good save (B3c),
        // if it is newer than the newest earlier save that checks.
        if project.place == Place::Card {
            let id = last_meta.as_ref().map(|m| m.id.as_str());
            if let Some((snap, saved)) = self.card_copy(id, project.name()) {
                if earlier.as_ref().is_none_or(|(_, v)| saved > v.saved) {
                    return Ok(Opened {
                        snap,
                        fell_back: Some(FellBack {
                            last,
                            version: String::new(),
                            saved,
                            from_stick: true,
                        }),
                    });
                }
            }
        }
        if let Some((snap, v)) = earlier {
            return Ok(Opened {
                snap,
                fell_back: Some(FellBack {
                    last,
                    version: v.id,
                    saved: v.saved,
                    from_stick: false,
                }),
            });
        }
        Err(bad(
            io::ErrorKind::InvalidData,
            "its last save doesn\u{2019}t check, and no earlier save does",
        ))
    }

    /// The last save's project.txt and the folder of its parts, a save
    /// cut off finished first. On an SD card open read only nothing is
    /// finished: a save cut off after its old parts went aside is read
    /// from its new parts with its new project.txt, if that checks.
    fn last_save(&self, project: &Loc, dir: &Path) -> io::Result<(io::Result<Vec<u8>>, PathBuf)> {
        if project.place == Place::Card && !self.can_change(project) {
            let parts = [PARTS, NEW_PARTS, OLD_PARTS]
                .into_iter()
                .map(|p| dir.join(p))
                .find(|p| real_dir(p))
                .unwrap_or_else(|| dir.join(PARTS));
            let new = fs::read(dir.join(format!("{PROJECT_FILE}.part")))
                .ok()
                .filter(|t| save_checks(t, &parts) == SaveCheck::Checks);
            return Ok((
                new.map_or_else(|| fs::read(dir.join(PROJECT_FILE)), Ok),
                parts,
            ));
        }
        self.recover(dir)?;
        Ok((fs::read(dir.join(PROJECT_FILE)), dir.join(PARTS)))
    }

    /// An earlier save, to open in its place (saving it then makes it the
    /// newest save; nothing is lost). [`LAST_SAVE`] is the last save, read
    /// as it is, whether it checks or not.
    pub fn open_version(&self, project: &Loc, id: &str) -> io::Result<Snapshot> {
        let dir = self.project_dir(project)?;
        if id == LAST_SAVE {
            if !real_dir(&dir) {
                return Err(bad(io::ErrorKind::NotFound, "no such project"));
            }
            let (text, parts) = self.last_save(project, &dir)?;
            return snapshot_of(text?, &parts);
        }
        if !valid_name(id) {
            return Err(bad(io::ErrorKind::InvalidInput, "no such version"));
        }
        read_snapshot(&dir.join(VERSIONS).join(id))
    }

    /// Copies a sound from the library into a project's samples; returns
    /// its file name there (the name parts refer to it by).
    pub fn add_sample(&self, project: &Loc, sample: &Loc) -> io::Result<String> {
        let src = self.file_path(sample)?;
        self.add_sample_file(project, &src, sample.name())
    }

    /// As [`Library::add_sample`], from a file the app made (a recording
    /// in RAM written out, a resample). `name` gives the extension.
    pub fn add_sample_file(&self, project: &Loc, src: &Path, name: &str) -> io::Result<String> {
        let dir = self.project_dir(project)?;
        if project.place == Place::Card {
            self.check_writable(project)?;
        }
        if !real_dir(&dir) {
            return Err(bad(io::ErrorKind::NotFound, "save the project first"));
        }
        let samples = dir.join(SAMPLES);
        if !real_dir(&samples) {
            fs::create_dir(&samples)?;
        }
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .filter(|e| {
                !e.is_empty() && e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            .unwrap_or_else(|| "bin".into());
        // Longer than any name it is renamed to (32 hex digits, the
        // length, a ~k and the extension), so on the SD card exFAT
        // renames it in place.
        let tmp = samples.join(format!(
            "{INCOMING}{}-{}.part",
            std::process::id(),
            "0".repeat(64)
        ));
        let r = (|| {
            let mut i = OpenOptions::new()
                .read(true)
                .custom_flags(0x20000)
                .open(src)?;
            if i.metadata()?.len() > crate::MAX_FILE {
                return Err(bad(io::ErrorKind::InvalidInput, "sample too big"));
            }
            let mut o = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o644)
                .open(&tmp)?;
            let mut h = Hasher::new();
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                let n = i.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
                o.write_all(&buf[..n])?;
            }
            o.sync_all()?;
            let mut file = format!("{}.{ext}", h.name());
            let mut k = 2;
            loop {
                let dst = samples.join(&file);
                if !dst.exists() {
                    fs::rename(&tmp, &dst)?;
                    sync_dir(&samples)?;
                    return Ok(file);
                }
                if same_bytes(&tmp, &dst)? {
                    fs::remove_file(&tmp)?;
                    return Ok(file);
                }
                file = format!("{}~{k}.{ext}", h.name());
                k += 1;
            }
        })();
        if r.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        r
    }

    /// Where a project's sample is, for the sampler to read.
    pub fn sample_path(&self, project: &Loc, file: &str) -> io::Result<PathBuf> {
        let dir = self.project_dir(project)?;
        if !valid_name(file) {
            return Err(bad(io::ErrorKind::InvalidInput, "bad sample name"));
        }
        let p = dir.join(SAMPLES).join(file);
        match fs::symlink_metadata(&p) {
            Ok(m) if m.is_file() => Ok(p),
            _ => Err(bad(
                io::ErrorKind::NotFound,
                format!("sample {file} is missing"),
            )),
        }
    }
}

/// Writes each of `samples` that `dir` doesn't have yet to a hidden file
/// of its own, without waiting for the disk; returns each hidden file with
/// the name it goes to ([`place_samples`], once they are durable). If one
/// can't be written, none is kept.
type Incoming = Vec<(PathBuf, PathBuf)>;

/// Writes each sound the project hasn't got yet to a hidden file beside
/// its name, all synced together: those files and their names, and the
/// names of the sounds that waited ([`NewSample::may_wait`]).
fn write_samples(dir: &Path, samples: &[NewSample]) -> io::Result<(Incoming, Vec<String>)> {
    let mut out: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut waiting = Vec::new();
    let mut files = Vec::new();
    let r = (|| {
        for (i, s) in samples.iter().enumerate() {
            let dst = dir.join(&s.file);
            match fs::symlink_metadata(&dst) {
                Ok(m) if m.is_file() => continue,
                Ok(_) => {
                    return Err(bad(
                        io::ErrorKind::AlreadyExists,
                        format!("{} is not a file", s.file),
                    ))
                }
                Err(_) => {}
            }
            if out.iter().any(|(_, d)| *d == dst) {
                continue;
            }
            // Its file on a drive that's out (screen 4b): it waits.
            if let (true, Some(from)) = (s.may_wait, &s.from) {
                if fs::File::open(from).is_err() {
                    if !waiting.contains(&s.file) {
                        waiting.push(s.file.clone());
                    }
                    continue;
                }
            }
            // Longer than the sound's own name, so renaming it to that
            // name needs no more of exFAT's name entries: the SD card's
            // rename is then one entry rewritten in place.
            let tmp = dir.join(format!(
                "{INCOMING}{}-{i}-{}.part",
                std::process::id(),
                s.file
            ));
            out.push((tmp.clone(), dst));
            let mut f = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o644)
                .custom_flags(0x20000) // O_NOFOLLOW
                .open(&tmp)?;
            {
                let mut w = io::BufWriter::with_capacity(256 * 1024, Capped { f: &mut f, n: 0 });
                s.data.write_to(&mut w)?;
                w.flush()?;
            }
            files.push(f);
        }
        sync_files(&files)
    })();
    if let Err(e) = r {
        for (tmp, _) in &out {
            let _ = fs::remove_file(tmp);
        }
        return Err(e);
    }
    Ok((out, waiting))
}

/// Renames the durable hidden files [`write_samples`] made to their names.
fn place_samples(dir: &Path, incoming: &[(PathBuf, PathBuf)]) -> io::Result<()> {
    for (i, (tmp, dst)) in incoming.iter().enumerate() {
        if let Err(e) = fs::rename(tmp, dst) {
            for (t, _) in &incoming[i..] {
                let _ = fs::remove_file(t);
            }
            return Err(e);
        }
    }
    if !incoming.is_empty() {
        sync_dir(dir)?;
    }
    Ok(())
}

/// A project.txt, read no further than 64 KiB (it is a few lines): None
/// when it isn't there or isn't one.
pub(crate) fn read_meta(path: &Path) -> Option<Meta> {
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(64 << 10)
        .read_to_string(&mut text)
        .ok()?;
    Meta::parse(&text).ok()
}

fn read_snapshot(dir: &Path) -> io::Result<Snapshot> {
    read_snapshot_from(dir, &dir.join(PARTS))
}

/// The project.txt in `dir` with the parts in `parts`.
fn read_snapshot_from(dir: &Path, parts_dir: &Path) -> io::Result<Snapshot> {
    snapshot_of(fs::read(dir.join(PROJECT_FILE))?, parts_dir)
}

/// A project.txt's text with the parts in `parts_dir`.
fn snapshot_of(text: Vec<u8>, parts_dir: &Path) -> io::Result<Snapshot> {
    let text = String::from_utf8(text)
        .map_err(|_| bad(io::ErrorKind::InvalidData, "project.txt isn't text"))?;
    let meta = Meta::parse(&text)?;
    let mut parts = Vec::new();
    if let Ok(rd) = fs::read_dir(parts_dir) {
        for e in rd.filter_map(Result::ok) {
            let Some(name) = e.file_name().into_string().ok() else {
                continue;
            };
            let Some(owner) = name.strip_suffix(".txt").filter(|o| valid_owner(o)) else {
                continue;
            };
            let m = fs::symlink_metadata(e.path())?;
            if !m.is_file() || m.len() > MAX_PART as u64 {
                continue;
            }
            let text = String::from_utf8_lossy(&fs::read(e.path())?).into_owned();
            parts.push((owner.to_string(), text));
        }
    }
    parts.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Snapshot { meta, parts })
}

/// UTC (year, month, day, hour, minute) from seconds since 1970.
pub fn civil(secs: u64) -> (i64, u32, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, (rem / 3600) as u32, (rem / 60 % 60) as u32)
}

/// Whether `name` is an audio track take's file by its name: `NAME_ID.wav`,
/// ID a recording's 32 lower-case hex digits, as the audio tracks name
/// them (`mpfree_audiotracks::files::file_name`, and `take_ID.wav` for a
/// take with no recording of its own).
pub fn is_take_file(name: &str) -> bool {
    name.strip_suffix(".wav")
        .and_then(|stem| stem.rsplit_once('_'))
        .is_some_and(|(who, id)| {
            !who.is_empty()
                && id.len() == 32
                && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// The files the audio tracks part's take lines name: the rest of each
/// `take=` line after ` file=` (`mpfree_audiotracks::save`).
pub fn take_files(part: &str) -> impl Iterator<Item = &str> {
    part.lines()
        .filter(|l| l.starts_with("take="))
        .filter_map(|l| {
            l.split_once(" file=")
                .map(|(_, f)| f.trim_end_matches('\r'))
        })
}

/// The files the looper's part names for loop layers' recordings: the
/// rest of each `layer` and `kept` line after ` file=`
/// (`mpfree_looper::save`; audio tracks phase 4c.6). A layer named by its
/// content (`loop-<hex>.wav`) is listed too, and [`is_take_file`] leaves
/// it out: only a recording's `loop_<rec>.wav` goes to the Trash.
pub fn layer_files(part: &str) -> impl Iterator<Item = &str> {
    part.lines()
        .filter(|l| l.starts_with("layer ") || l.starts_with("kept "))
        .filter_map(|l| {
            l.split_once(" file=")
                .map(|(_, f)| f.trim_end_matches('\r'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::temp;

    struct Engine {
        owner: &'static str,
        state: String,
    }

    impl Part for Engine {
        fn owner(&self) -> &str {
            self.owner
        }
        fn save(&self) -> String {
            self.state.clone()
        }
        fn load(&mut self, text: &str) -> Result<(), String> {
            if text.starts_with("bad") {
                return Err("bad state".into());
            }
            self.state = text.to_string();
            Ok(())
        }
    }

    fn meta(name: &str, saved: u64) -> Meta {
        Meta {
            name: name.into(),
            tempo: 92.5,
            created: 1,
            saved,
            app: "test".into(),
            extra: vec![("key".into(), "C minor".into())],
            ..Meta::default()
        }
    }

    #[test]
    fn meta_round_trips_and_keeps_lines_it_does_not_know() {
        let m = meta("Night drive", 5);
        assert_eq!(Meta::parse(&m.to_text()).unwrap(), m);
        assert!(Meta::parse("hello\nname = x").is_err());
        let m = Meta::parse("mpfree-project 1\ntempo = 5000\nname = a\nb").unwrap();
        assert_eq!((m.tempo, m.name.as_str()), (120.0, "a"));
    }

    #[test]
    fn save_and_open_give_back_every_part() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Night drive").unwrap();
        let seq = Engine {
            owner: "transport",
            state: "bpm = 92.5\n".into(),
        };
        let smp = Engine {
            owner: "sampler",
            state: "pad 1 = kick.wav\n".into(),
        };
        let snap = Snapshot::from_parts(meta("Night drive", 10), &[&seq, &smp]);
        let saved = lib.save_project(&p, &snap, KEEP_VERSIONS).unwrap();
        // The browser lists it as a project.
        let l = lib.list(&Loc::top(Place::Projects)).unwrap();
        assert_eq!(l[0].kind, crate::Kind::Project);
        let back = lib.open_project(&p).unwrap();
        // The save gave it its lasting id, beside the folder it is in.
        assert!(valid_id(&saved.id), "{saved:?}");
        assert_eq!(
            back.meta,
            Meta {
                id: saved.id.clone(),
                folder: "Night drive".into(),
                ..snap.meta.clone()
            }
        );
        assert_eq!(back.part("transport"), Some("bpm = 92.5\n"));
        let mut seq2 = Engine {
            owner: "transport",
            state: String::new(),
        };
        let mut other = Engine {
            owner: "synth",
            state: "kept".into(),
        };
        assert!(back.load_into(&mut [&mut seq2, &mut other]).is_empty());
        assert_eq!(seq2.state, "bpm = 92.5\n");
        assert_eq!(other.state, "kept");
    }

    /// Autosave writes to `Projects/Autosave`, its own (marked) project,
    /// and never over a project of the musician's with that name.
    #[test]
    fn autosave_has_its_own_project_and_never_takes_the_musicians() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let top = Loc::top(Place::Projects);
        assert_eq!(lib.autosave_project().unwrap(), top.join(AUTOSAVE).unwrap());
        assert_eq!(lib.autosave_meta(), None, "none yet");
        // The musician's own project called Autosave stays theirs.
        let theirs = Snapshot {
            meta: meta(AUTOSAVE, 3),
            parts: vec![("transport".into(), "mine".into())],
        };
        lib.save_project(&top.join(AUTOSAVE).unwrap(), &theirs, KEEP_VERSIONS)
            .unwrap();
        assert_eq!(
            lib.autosave_project().unwrap(),
            top.join("Autosave 2").unwrap()
        );
        assert_eq!(lib.autosave_meta(), None);
        // A marked one is autosave's, saved again in place.
        let mut m = meta("Autosave of Night drive", 7);
        assert!(!m.is_autosave());
        m.mark_autosave();
        m.mark_autosave();
        assert!(m.is_autosave());
        assert_eq!(m.extra.iter().filter(|(k, _)| k == AUTOSAVE_KEY).count(), 1);
        let ours = Snapshot {
            meta: m.clone(),
            parts: vec![("transport".into(), "unsaved".into())],
        };
        let at = lib.autosave_project().unwrap();
        lib.save_project(&at, &ours, 0).unwrap();
        lib.save_project(&at, &ours, 0).unwrap();
        assert_eq!(lib.autosave_project().unwrap(), at);
        assert_eq!(lib.autosave_meta(), Some((at.clone(), m)));
        assert!(
            lib.versions(&at).unwrap().is_empty(),
            "no earlier saves kept"
        );
        assert_eq!(
            lib.open_project(&top.join(AUTOSAVE).unwrap())
                .unwrap()
                .part("transport"),
            Some("mine"),
            "the musician's project is untouched"
        );
        // Set aside, it is a project of its own, still marked, and the
        // next autosave starts a new one in its place.
        let t = 1_794_637_200; // 2026-11-14 06:20 UTC
        let kept = lib.keep_autosave(&at, t).unwrap();
        assert_eq!(kept, top.join("Unsaved 2026-11-14 06.20").unwrap());
        assert!(lib.open_project(&kept).unwrap().meta.is_autosave());
        assert_eq!(lib.autosave_meta(), None);
        assert_eq!(lib.autosave_project().unwrap(), at);
        lib.save_project(&at, &ours, 0).unwrap();
        assert_eq!(
            lib.keep_autosave(&at, t).unwrap(),
            top.join("Unsaved 2026-11-14 06.20 2").unwrap(),
            "never over one set aside before"
        );
    }

    #[test]
    fn parts_no_engine_claims_survive_a_save() {
        let old = Snapshot {
            meta: meta("a", 1),
            parts: vec![
                ("future".into(), "x".into()),
                ("transport".into(), "old".into()),
            ],
        };
        let mut new = Snapshot {
            meta: meta("a", 2),
            parts: vec![("transport".into(), "new".into())],
        };
        new.keep_unknown(&old);
        assert_eq!(new.part("transport"), Some("new"));
        assert_eq!(new.part("future"), Some("x"));
    }

    #[test]
    fn each_save_keeps_the_last_ones_as_versions() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        for i in 1..=5u64 {
            let snap = Snapshot {
                meta: meta("Song", i),
                parts: vec![("transport".into(), format!("take {i}"))],
            };
            lib.save_project(&p, &snap, 3).unwrap();
        }
        let v = lib.versions(&p).unwrap();
        assert_eq!(v.iter().map(|v| v.saved).collect::<Vec<_>>(), [4, 3, 2]);
        assert_eq!(
            lib.open_project(&p).unwrap().part("transport"),
            Some("take 5")
        );
        let old = lib.open_version(&p, &v[2].id).unwrap();
        assert_eq!(old.part("transport"), Some("take 2"));
        assert!(lib.open_version(&p, "../../x").is_err());
    }

    #[test]
    fn takes_no_kept_save_names_go_to_the_trash_and_nothing_else_does() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        let dir = lib.root().join("Projects").join("Song");
        let id = |c: char| c.to_string().repeat(32);
        let (vocal, keys) = (
            format!("Vocal_{}.wav", id('a')),
            format!("Keys_{}.wav", id('b')),
        );
        let on_pad = format!("take_{}.wav", id('c'));
        let link = format!("Bass_{}.wav", id('d'));
        let not_a_take = "kick.wav".to_string();
        let line = |f: &str| {
            format!(
                "take=0 rec={} track=0 frames=1 channels=1 file={f}\n",
                id('e')
            )
        };
        let save = |t: u64, takes: &[&String], autosave: bool| {
            let mut m = meta("Song", t);
            if autosave {
                m.mark_autosave();
            }
            let snap = Snapshot {
                meta: m,
                parts: vec![
                    (
                        "audiotracks".into(),
                        takes.iter().map(|f| line(f)).collect(),
                    ),
                    ("sampler".into(), format!("pad 1 = {on_pad}\n")),
                ],
            };
            lib.save_project(&p, &snap, 2).unwrap()
        };
        let all = [&vocal, &keys, &on_pad, &link, &not_a_take];
        assert_eq!(save(1, &all, false).cleared, 0);
        let samples = dir.join(SAMPLES);
        for f in [&vocal, &keys, &on_pad, &not_a_take] {
            fs::write(samples.join(f), b"RIFF").unwrap();
        }
        let outside = d.join("Bass.wav");
        fs::write(&outside, b"RIFF").unwrap();
        std::os::unix::fs::symlink(&outside, samples.join(&link)).unwrap();
        // The first save is kept as an earlier one until the fourth.
        assert_eq!(save(2, &[&vocal], false).cleared, 0);
        assert_eq!(save(3, &[&vocal], false).cleared, 0);
        assert!(samples.join(&keys).exists());
        let saved = save(4, &[&vocal], false);
        assert_eq!(saved.cleared, 1);
        // Keys went: a take by name, in samples/, named by no part kept.
        // The one a pad plays, the one this save names, one not named as
        // a take and the link (and what it points at) stay.
        assert!(!samples.join(&keys).exists());
        for f in [&vocal, &on_pad, &not_a_take, &link] {
            assert!(fs::symlink_metadata(samples.join(f)).is_ok(), "{f}");
        }
        assert!(outside.exists());
        // In the Trash, and back from it.
        let t = lib.trash().unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].name, keys);
        assert_eq!(
            lib.restore(&t[0].id).unwrap(),
            p.join(SAMPLES).unwrap().join(&keys).unwrap()
        );
        assert!(samples.join(&keys).exists());
        // Autosave's saves never clear.
        let _ = fs::remove_dir_all(&dir);
        save(5, &[&keys], true);
        fs::write(samples.join(&keys), b"RIFF").unwrap();
        for t in 6..=9 {
            assert_eq!(save(t, &[], true).cleared, 0);
        }
        assert!(samples.join(&keys).exists());
    }

    /// Audio tracks phase 4c.6: a loop layer's recording no kept save
    /// names goes to the Trash as a take does; one a kept save names on a
    /// `kept` line (held for an Undo) stays, and goes once that save is
    /// let go too; a layer named by its content never goes.
    #[test]
    fn loop_layers_no_kept_save_names_go_to_the_trash() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        let samples = lib.root().join("Projects").join("Song").join(SAMPLES);
        let rec = |c: char| format!("loop_{}.wav", c.to_string().repeat(32));
        let (a, b, c) = (rec('a'), rec('b'), rec('c'));
        let by_content = format!("loop-{}.wav", "d".repeat(32));
        let save = |t: u64, layers: &[&String], kept: &[&String]| {
            let mut text = "mpfree-looper 2\nrate=44100 selected=0\nloop=0 frames=1 ticks=1 origin=0 level=1 muted=0 bars=1 after=play fade_old=1\n".to_string();
            for f in layers {
                text += &format!("layer level=1 pan=0 muted=0 solo=0 faded=1 size=1 valid=0,1 view=0:1 replace=- file={f}\n");
            }
            for f in kept {
                text += &format!("kept file={f}\n");
            }
            let snap = Snapshot {
                meta: meta("Song", t),
                parts: vec![("looper".into(), text)],
            };
            lib.save_project(&p, &snap, 1).unwrap()
        };
        assert_eq!(save(1, &[&a, &b, &by_content], &[]).cleared, 0);
        for f in [&a, &b, &c, &by_content] {
            fs::write(samples.join(f), b"RIFF").unwrap();
        }
        // Save 2: loop 0 cleared, B held for its Undo; save 1 is kept.
        assert_eq!(save(2, &[&c], &[&b]).cleared, 0);
        // Save 3 lets save 1 go: A and the layer named by its content were
        // only there, B is on save 2's kept line.
        assert_eq!(save(3, &[&c], &[]).cleared, 1);
        assert!(!samples.join(&a).exists());
        for f in [&b, &c, &by_content] {
            assert!(samples.join(f).exists(), "{f}");
        }
        // Save 4 lets save 2 go: B was named there only.
        assert_eq!(save(4, &[&c], &[]).cleared, 1);
        assert!(!samples.join(&b).exists());
        assert!(samples.join(&c).exists());
        let mut t: Vec<String> = lib.trash().unwrap().into_iter().map(|t| t.name).collect();
        t.sort();
        assert_eq!(t, [a.clone(), b.clone()]);
        assert_eq!(
            layer_files(&format!(
                "layer x=1 file={a}\r\nkept file={b}\nloop=0 file=no\n"
            ))
            .collect::<Vec<_>>(),
            [a.as_str(), b.as_str()]
        );
    }

    #[test]
    fn a_take_file_is_known_by_its_name_and_found_in_its_part() {
        let id = "0123456789abcdef0123456789abcdef";
        assert!(is_take_file(&format!("Vocal take_{id}.wav")));
        assert!(is_take_file(&format!("take_{id}.wav")));
        for no in [
            format!("_{id}.wav"),
            format!("Vocal_{id}.WAV"),
            format!("Vocal_{}.wav", id.to_uppercase()),
            format!("Vocal_{}.wav", &id[1..]),
            "kick.wav".into(),
            format!("Vocal_{id}.wav.recording"),
        ] {
            assert!(!is_take_file(&no), "{no}");
        }
        let part = format!(
            "audiotracks 3\ntrack=0 name=a\ntake=0 rec={id} file=a b_{id}.wav\r\nregion take=0\ntake=1 rec={id}\n"
        );
        assert_eq!(
            take_files(&part).collect::<Vec<_>>(),
            [format!("a b_{id}.wav")]
        );
    }

    #[test]
    fn a_save_cut_off_at_any_step_opens_whole() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        let snap = |s: &str, t: u64| Snapshot {
            meta: meta("Song", t),
            parts: vec![("transport".into(), s.into())],
        };
        lib.save_project(&p, &snap("one", 1), 10).unwrap();
        let dir = lib.root().join("Projects").join("Song");
        // Cut off while writing the new parts: the old save stands.
        fs::create_dir(dir.join(NEW_PARTS)).unwrap();
        fs::write(dir.join(NEW_PARTS).join("transport.txt"), "half").unwrap();
        assert_eq!(lib.open_project(&p).unwrap().part("transport"), Some("one"));
        assert!(!dir.join(NEW_PARTS).exists());
        // Cut off after the old parts went to versions/: the new ones go
        // in, with the project.txt written for them before the cut.
        fs::create_dir(dir.join(NEW_PARTS)).unwrap();
        fs::write(dir.join(NEW_PARTS).join("transport.txt"), "two").unwrap();
        let two = project_text(&meta("Song", 2), &snap("two", 2).parts);
        fs::write(dir.join("project.txt.part"), &two).unwrap();
        fs::create_dir(dir.join(VERSIONS).join("x")).unwrap();
        fs::copy(
            dir.join(PROJECT_FILE),
            dir.join(VERSIONS).join("x").join(PROJECT_FILE),
        )
        .unwrap();
        fs::rename(dir.join(PARTS), dir.join(VERSIONS).join("x").join(PARTS)).unwrap();
        let back = lib.open_project(&p).unwrap();
        assert_eq!((back.part("transport"), back.meta.saved), (Some("two"), 2));
        assert!(!dir.join("project.txt.part").exists());
        // Cut off with the new parts in, before their project.txt: it goes
        // in too.
        let three = project_text(&meta("Song", 3), &snap("three", 3).parts);
        fs::write(dir.join("project.txt.part"), &three).unwrap();
        fs::write(dir.join(PARTS).join("transport.txt"), "three").unwrap();
        let back = lib.open_project(&p).unwrap();
        assert_eq!(
            (back.part("transport"), back.meta.saved),
            (Some("three"), 3)
        );
        // A project.txt.part left over that isn't the parts' is cleared.
        fs::write(dir.join("project.txt.part"), "junk").unwrap();
        assert_eq!(lib.open_project(&p).unwrap().meta.name, "Song");
        assert!(!dir.join("project.txt.part").exists());
        fs::write(dir.join("project.txt.part"), &two).unwrap();
        assert_eq!(lib.open_project(&p).unwrap().meta.saved, 3);
        assert!(!dir.join("project.txt.part").exists());
    }

    /// The SD card plan's screen 5b: a last save that doesn't check (a
    /// part or project.txt not as written) isn't opened; the newest
    /// earlier save that checks opens instead, and says so. Nothing is
    /// deleted, and the next save keeps the one that didn't check as an
    /// earlier save. A project.txt from before checks opens as it is.
    #[test]
    fn a_last_save_that_doesnt_check_opens_the_one_before() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        for t in 1..=3 {
            lib.save_project(&p, &song("Song", t), 10).unwrap();
        }
        let dir = lib.root().join("Projects").join("Song");
        let text = fs::read_to_string(dir.join(PROJECT_FILE)).unwrap();
        assert!(
            text.lines().nth(1).unwrap().starts_with("check = "),
            "{text}"
        );
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!((o.snap.meta.saved, o.fell_back), (3, None));
        // A part cut short by a card pulled while exFAT wrote it.
        fs::write(dir.join(PARTS).join("transport.txt"), "bpm").unwrap();
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!(o.snap.part("transport"), Some("bpm = 2\n"));
        let v = lib.versions(&p).unwrap();
        assert_eq!(
            o.fell_back,
            Some(FellBack {
                last: Some(3),
                version: v[0].id.clone(),
                saved: 2,
                from_stick: false,
            })
        );
        assert_eq!(lib.open_project(&p).unwrap().meta.saved, 2);
        // A part that came, or went: the same.
        fs::write(dir.join(PARTS).join("transport.txt"), "bpm = 3\n").unwrap();
        assert!(lib.open_project_checked(&p).unwrap().fell_back.is_none());
        fs::write(dir.join(PARTS).join("mixer.txt"), "x").unwrap();
        assert!(lib.open_project_checked(&p).unwrap().fell_back.is_some());
        fs::remove_file(dir.join(PARTS).join("mixer.txt")).unwrap();
        fs::remove_file(dir.join(PARTS).join("transport.txt")).unwrap();
        assert!(lib.open_project_checked(&p).unwrap().fell_back.is_some());
        fs::write(dir.join(PARTS).join("transport.txt"), "bpm = 3\n").unwrap();
        // project.txt cut short, or a line of it changed.
        let cut = &text[..text.len() - 4];
        fs::write(dir.join(PROJECT_FILE), cut).unwrap();
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!(o.fell_back.map(|f| (f.last, f.saved)), Some((Some(3), 2)));
        let two_lines: String = text.lines().take(2).map(|l| format!("{l}\n")).collect();
        fs::write(dir.join(PROJECT_FILE), two_lines).unwrap();
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!(o.fell_back.map(|f| (f.last, f.saved)), Some((None, 2)));
        fs::write(
            dir.join(PROJECT_FILE),
            text.replace("tempo = 92.5", "tempo = 92.6"),
        )
        .unwrap();
        assert_eq!(
            lib.open_project_checked(&p)
                .unwrap()
                .fell_back
                .map(|f| f.last),
            Some(Some(3))
        );
        fs::remove_file(dir.join(PROJECT_FILE)).unwrap();
        assert!(lib.open_project_checked(&p).unwrap().fell_back.is_some());
        // Read as it is from Earlier saves (screen 5b).
        fs::write(dir.join(PROJECT_FILE), &text).unwrap();
        fs::write(dir.join(PARTS).join("transport.txt"), "bpm").unwrap();
        assert_eq!(
            lib.open_version(&p, LAST_SAVE).unwrap().part("transport"),
            Some("bpm")
        );
        fs::write(dir.join(PARTS).join("transport.txt"), "bpm = 3\n").unwrap();
        // Nothing deleted, and the next save keeps it as an earlier save.
        fs::write(
            dir.join(PROJECT_FILE),
            text.replace("tempo = 92.5", "tempo = 92.6"),
        )
        .unwrap();
        assert_eq!(lib.versions(&p).unwrap().len(), 2);
        lib.save_project(&p, &song("Song", 4), 10).unwrap();
        let v = lib.versions(&p).unwrap();
        assert_eq!(v.iter().map(|v| v.saved).collect::<Vec<_>>(), [3, 2, 1]);
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!((o.snap.meta.saved, o.fell_back), (4, None));
        // An earlier save that doesn't check either is passed over.
        let v2 = dir
            .join(VERSIONS)
            .join(&v[0].id)
            .join(PARTS)
            .join("transport.txt");
        fs::write(&v2, "bpm = 9\n").unwrap();
        fs::write(dir.join(PARTS).join("transport.txt"), "x").unwrap();
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!(o.fell_back.map(|f| f.saved), Some(2));
        // None that checks: nothing opens.
        for v in lib.versions(&p).unwrap() {
            let at = dir
                .join(VERSIONS)
                .join(&v.id)
                .join(PARTS)
                .join("transport.txt");
            fs::write(at, "x").unwrap();
        }
        let e = lib.open_project_checked(&p).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        // A project.txt from before checks opens as it is.
        fs::write(dir.join(PROJECT_FILE), meta("Song", 4).to_text()).unwrap();
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!((o.snap.part("transport"), o.fell_back), (Some("x"), None));
        // The check line isn't kept as one of project.txt's other lines.
        let m = Meta::parse(&project_text(&meta("Song", 4), &[])).unwrap();
        assert_eq!(m, meta("Song", 4));
    }

    #[test]
    fn samples_are_stored_once_by_content() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let s = Loc::top(Place::Samples);
        let a = lib.write_new(&s, "Kick.wav", b"same bytes").unwrap();
        let b = lib.write_new(&s, "Kick copy.WAV", b"same bytes").unwrap();
        let c = lib.write_new(&s, "Snare.wav", b"other bytes").unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        assert!(lib.add_sample(&p, &a).is_err(), "needs a saved project");
        lib.save_project(
            &p,
            &Snapshot {
                meta: meta("Song", 1),
                parts: vec![],
            },
            10,
        )
        .unwrap();
        let fa = lib.add_sample(&p, &a).unwrap();
        let fb = lib.add_sample(&p, &b).unwrap();
        let fc = lib.add_sample(&p, &c).unwrap();
        assert_eq!(fa, fb);
        assert_ne!(fa, fc);
        assert!(fa.ends_with("-10.wav"));
        assert_eq!(
            fs::read(lib.sample_path(&p, &fa).unwrap()).unwrap(),
            b"same bytes"
        );
        assert!(lib.sample_path(&p, "../../x").is_err());
        let n = fs::read_dir(lib.root().join("Projects/Song/samples"))
            .unwrap()
            .count();
        assert_eq!(n, 2);
    }

    #[test]
    fn bad_parts_and_places_are_refused() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        for owner in ["", "../x", "Synth", ".hidden"] {
            let s = Snapshot {
                meta: meta("Song", 1),
                parts: vec![(owner.into(), "x".into())],
            };
            assert!(lib.save_project(&p, &s, 10).is_err(), "{owner}");
        }
        let not_projects = Loc::top(Place::Samples).join("Song").unwrap();
        assert!(lib
            .save_project(&not_projects, &Snapshot::default(), 10)
            .is_err());
        let nested = p.join("Inner").unwrap();
        assert!(lib.save_project(&nested, &Snapshot::default(), 10).is_err());
    }

    #[test]
    fn new_names_need_no_typing() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        // 2026-11-11 21:04:00 UTC.
        let t = 1_794_431_040;
        assert_eq!(civil(t), (2026, 11, 11, 21, 4));
        assert_eq!(lib.new_project_name(t), "Project 2026-11-11 21.04");
        lib.new_folder(&Loc::top(Place::Projects), "Project 2026-11-11 21.04")
            .unwrap();
        assert_eq!(lib.new_project_name(t), "Project 2026-11-11 21.04 2");
        // A copy beside a project: the next free number.
        lib.new_folder(&Loc::top(Place::Projects), "Night drive")
            .unwrap();
        assert_eq!(lib.copy_project_name("Night drive"), "Night drive 2");
        lib.new_folder(&Loc::top(Place::Projects), "Night drive 2")
            .unwrap();
        assert_eq!(lib.copy_project_name("Night drive"), "Night drive 3");
    }

    /// A sound that writes `bytes`, counting how often it is written, or
    /// fails partway.
    struct Sound {
        bytes: Vec<u8>,
        fail: bool,
        writes: std::sync::atomic::AtomicUsize,
    }

    impl SampleData for Sound {
        fn write_to(&self, out: &mut dyn Write) -> io::Result<()> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            out.write_all(&self.bytes[..self.bytes.len() / 2])?;
            if self.fail {
                return Err(io::Error::other("the disk is full"));
            }
            out.write_all(&self.bytes[self.bytes.len() / 2..])
        }
    }

    fn sound(bytes: &[u8], fail: bool) -> Arc<Sound> {
        Arc::new(Sound {
            bytes: bytes.to_vec(),
            fail,
            writes: Default::default(),
        })
    }

    fn writes(s: &Sound) -> usize {
        s.writes.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[test]
    fn sounds_an_engine_made_are_written_with_the_save_once() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        let take = sound(b"RIFF a take", false);
        let kick = sound(b"RIFF a kick", false);
        let snap = |t: u64| Snapshot {
            meta: meta("Song", t),
            parts: vec![("sampler".into(), "pad 1 = take.wav".into())],
        };
        let new = |f: &str, s: &Arc<Sound>| NewSample::new(f, s.clone() as Arc<dyn SampleData>);
        // The first save makes the folder, the sound and the part.
        lib.save_project_with(&p, &snap(1), 10, &[new("take.wav", &take)])
            .unwrap();
        let path = lib.sample_path(&p, "take.wav").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"RIFF a take");
        // Saved again with another sound: only the new one is written.
        lib.save_project_with(
            &p,
            &snap(2),
            10,
            &[new("take.wav", &take), new("kick.wav", &kick)],
        )
        .unwrap();
        assert_eq!((writes(&take), writes(&kick)), (1, 1));
        assert_eq!(
            fs::read(lib.sample_path(&p, "kick.wav").unwrap()).unwrap(),
            b"RIFF a kick"
        );
        // Nothing half written is left about.
        let names: Vec<String> = fs::read_dir(lib.root().join("Projects/Song/samples"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        // The worker's save job does the same.
        let hat = sound(b"RIFF a hat", false);
        crate::worker::run(
            &lib,
            crate::Job::SaveProject {
                project: p.clone(),
                snap: snap(3),
                keep: 10,
                samples: vec![new("hat.wav", &hat), new("take.wav", &take)],
            },
        )
        .unwrap();
        assert_eq!((writes(&hat), writes(&take)), (1, 1));
        assert!(lib.sample_path(&p, "hat.wav").is_ok());
        // A closure writes one too.
        let bytes = b"RIFF a closure".to_vec();
        let f = NewSample::new(
            "closure.wav",
            Arc::new(move |w: &mut dyn Write| w.write_all(&bytes)),
        );
        lib.save_project_with(&p, &snap(4), 10, &[f]).unwrap();
        assert_eq!(
            fs::read(lib.sample_path(&p, "closure.wav").unwrap()).unwrap(),
            b"RIFF a closure"
        );
    }

    /// With the program's flush set, a save with many sounds and parts
    /// flushes the disk twice (sounds and parts together, then the project
    /// file), not once per file: on the MPC's stick each flush costs about
    /// a second.
    #[test]
    fn a_save_flushes_the_disk_a_few_times_not_once_per_file() {
        // Counted per thread: other tests save at the same time.
        thread_local! {
            static FLUSHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        }
        fn count() {
            FLUSHES.with(|n| n.set(n.get() + 1));
        }
        // The only test in this crate that sets one.
        crate::set_flush(count);
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        let sounds: Vec<NewSample> = (0..16)
            .map(|i| {
                NewSample::new(
                    format!("pad-{i}.wav"),
                    sound(format!("RIFF pad {i}").as_bytes(), false) as Arc<dyn SampleData>,
                )
            })
            .collect();
        let snap = Snapshot {
            meta: meta("Song", 1),
            parts: (0..12)
                .map(|i| (format!("part{i}"), format!("text {i}")))
                .collect(),
        };
        let before = FLUSHES.with(|n| n.get());
        lib.save_project_with(&p, &snap, 10, &sounds).unwrap();
        let flushes = FLUSHES.with(|n| n.get()) - before;
        assert!(flushes <= 2, "{flushes} flushes");
        for i in 0..16 {
            let path = lib.sample_path(&p, &format!("pad-{i}.wav")).unwrap();
            assert_eq!(fs::read(path).unwrap(), format!("RIFF pad {i}").as_bytes());
        }
        let names: Vec<String> = fs::read_dir(lib.root().join("Projects/Song/samples"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 16, "nothing hidden left: {names:?}");
        assert_eq!(lib.open_project(&p).unwrap().parts.len(), 12);
        // A sound a cut-off save left half written goes at the next save;
        // a link with such a name is left alone.
        let samples = lib.root().join("Projects/Song/samples");
        fs::write(samples.join(".incoming-77-3.part"), b"RIFF half").unwrap();
        std::os::unix::fs::symlink(
            samples.join("pad-0.wav"),
            samples.join(".incoming-77-4.part"),
        )
        .unwrap();
        lib.save_project_with(&p, &snap, 10, &sounds).unwrap();
        assert!(!samples.join(".incoming-77-3.part").exists());
        assert!(fs::symlink_metadata(samples.join(".incoming-77-4.part")).is_ok());
    }

    #[test]
    fn takes_in_a_work_folder_are_copied_in_and_cleared() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let work = lib.work_dir("audiotracks").unwrap();
        assert_eq!(work, lib.root().join(".work/audiotracks"));
        assert!(lib.work_dir("../x").is_err());
        assert!(lib.work_dir("Bad").is_err());
        fs::write(work.join("take-1.wav"), b"RIFF take one").unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        let snap = Snapshot {
            meta: meta("Song", 1),
            parts: vec![("audiotracks".into(), "take take-1.wav".into())],
        };
        let take = NewSample::file("take-1.wav", work.join("take-1.wav"));
        lib.save_project_with(&p, &snap, 10, &[take]).unwrap();
        let kept = lib.sample_path(&p, "take-1.wav").unwrap();
        assert_eq!(fs::read(&kept).unwrap(), b"RIFF take one");
        // The project has its own copy: clearing the work folder leaves it.
        fs::create_dir(work.join("folder")).unwrap();
        assert_eq!(lib.clear_work("audiotracks").unwrap(), 1);
        assert!(!work.join("take-1.wav").exists());
        assert!(work.join("folder").is_dir());
        assert_eq!(fs::read(&kept).unwrap(), b"RIFF take one");
        // A file that has gone fails the save, which leaves the last one.
        let gone = NewSample::file("take-2.wav", work.join("take-2.wav"));
        assert!(lib.save_project_with(&p, &snap, 10, &[gone]).is_err());
        assert!(lib.sample_path(&p, "take-2.wav").is_err());
        assert_eq!(lib.open_project(&p).unwrap().meta.saved, 1);
        // The work folder isn't a place: the browser never shows it.
        assert!(Place::ALL.iter().all(|pl| pl.folder() != ".work"));
    }

    #[test]
    fn a_sound_that_cannot_be_written_leaves_the_last_save_standing() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Song").unwrap();
        let ok = Snapshot {
            meta: meta("Song", 1),
            parts: vec![("sampler".into(), "first".into())],
        };
        lib.save_project(&p, &ok, 10).unwrap();
        let broken = sound(b"RIFF half of it", true);
        let snap = Snapshot {
            meta: meta("Song", 2),
            parts: vec![("sampler".into(), "names broken.wav".into())],
        };
        let e = lib
            .save_project_with(&p, &snap, 10, &[NewSample::new("broken.wav", broken)])
            .unwrap_err();
        assert!(e.to_string().contains("the disk is full"), "{e}");
        assert_eq!(lib.open_project(&p).unwrap().part("sampler"), Some("first"));
        assert!(lib.sample_path(&p, "broken.wav").is_err());
        assert_eq!(
            fs::read_dir(lib.root().join("Projects/Song/samples"))
                .unwrap()
                .count(),
            0,
            "no part file left"
        );
        // A name that could leave the folder is refused before anything.
        for bad in ["../x.wav", ".hidden.wav", "a/b.wav", "x.wav.part", ""] {
            let s = NewSample::new(bad, sound(b"x", false) as Arc<dyn SampleData>);
            assert!(lib.save_project_with(&p, &snap, 10, &[s]).is_err(), "{bad}");
        }
        assert_eq!(lib.open_project(&p).unwrap().part("sampler"), Some("first"));
    }

    /// Copies a project's folder the way a computer would, outside mpfree.
    fn copy_by_hand(from: &Path, to: &Path) {
        fs::create_dir(to).unwrap();
        for e in fs::read_dir(from).unwrap().map(Result::unwrap) {
            if e.file_type().unwrap().is_dir() {
                copy_by_hand(&e.path(), &to.join(e.file_name()));
            } else {
                fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }

    fn song(name: &str, saved: u64) -> Snapshot {
        Snapshot {
            meta: meta(name, saved),
            parts: vec![("transport".into(), format!("bpm = {saved}\n"))],
        }
    }

    fn id_of(lib: &Library, p: &Loc) -> String {
        lib.project_meta(p).unwrap().id
    }

    #[test]
    fn an_id_reads_back_and_a_bad_one_is_no_id() {
        let m = Meta {
            id: "0123456789abcdef0123456789abcdef".into(),
            folder: "Night drive".into(),
            ..meta("Night drive", 5)
        };
        let text = m.to_text();
        assert!(text.contains("\nid = 0123456789abcdef0123456789abcdef\nfolder = Night drive\n"));
        assert_eq!(Meta::parse(&text).unwrap(), m);
        // Written by hand in capitals: still the id.
        let up = Meta::parse("mpfree-project 1\nid = 0123456789ABCDEF0123456789ABCDEF\n").unwrap();
        assert_eq!(up.id, "0123456789abcdef0123456789abcdef");
        // Not 32 hex digits: no id (the next save gives one), and the
        // line isn't kept as an unknown one either.
        for bad in [
            "xyz",
            "0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
        ] {
            let m = Meta::parse(&format!("mpfree-project 1\nid = {bad}\n")).unwrap();
            assert_eq!((m.id.as_str(), m.extra.len()), ("", 0), "{bad}");
            assert!(!m.to_text().contains("id ="), "{bad}");
        }
        // No id, no folder line.
        let none = Meta {
            folder: "x".into(),
            ..meta("x", 1)
        };
        assert!(!none.to_text().contains("folder"));
        // Ids are new every time.
        let (a, b) = (new_id(), new_id());
        assert!(valid_id(&a) && valid_id(&b) && a != b, "{a} {b}");
    }

    /// A project keeps its id through every save, a rename and an open of
    /// an earlier save; a save into a new folder (Save As) gets a new one.
    #[test]
    fn a_project_keeps_its_id_and_save_as_gets_a_new_one() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let top = Loc::top(Place::Projects);
        let p = top.join("Song").unwrap();
        let first = lib.save_project(&p, &song("Song", 1), 10).unwrap();
        assert!(valid_id(&first.id) && first.copy_of.is_none(), "{first:?}");
        let again = lib.save_project(&p, &song("Song", 2), 10).unwrap();
        assert_eq!(again, first);
        // Opened as it was saved first (that save's project.txt is
        // older), then saved: still the project's id.
        let v = lib.versions(&p).unwrap();
        let old = lib.open_version(&p, &v[0].id).unwrap();
        assert_eq!(lib.save_project(&p, &old, 10).unwrap().id, first.id);
        // Renamed in the browser: the same song.
        let moved = lib.rename(&p, "Song (live)").unwrap();
        assert_eq!(id_of(&lib, &moved), first.id);
        let after = lib
            .save_project(&moved, &song("Song (live)", 3), 10)
            .unwrap();
        assert_eq!(after, first);
        assert_eq!(lib.project_meta(&moved).unwrap().folder, "Song (live)");
        // Save As: the app's snapshot carries no id, and the new folder
        // has none, so the copy is a song of its own.
        let copy = top.join("Song B").unwrap();
        let b = lib.save_project(&copy, &song("Song B", 4), 10).unwrap();
        assert!(
            valid_id(&b.id) && b.id != first.id && b.copy_of.is_none(),
            "{b:?}"
        );
        // Saved as a project already there: that project's newest save,
        // with its id.
        let onto = lib.save_project(&copy, &song("Song B", 5), 10).unwrap();
        assert_eq!(onto.id, b.id);
        // An id a caller brings is used for a folder that has none...
        let brought = Snapshot {
            meta: Meta {
                id: "00000000000000000000000000000001".into(),
                ..meta("Brought", 6)
            },
            ..song("Brought", 6)
        };
        let c = top.join("Brought").unwrap();
        assert_eq!(
            lib.save_project(&c, &brought, 10).unwrap().id,
            brought.meta.id
        );
        // ...but never one a project in its own folder has.
        let twin = Snapshot {
            meta: Meta {
                id: first.id.clone(),
                ..meta("Twin", 7)
            },
            ..song("Twin", 7)
        };
        let t = lib
            .save_project(&top.join("Twin").unwrap(), &twin, 10)
            .unwrap();
        assert_ne!(t.id, first.id);
        assert_eq!(t.copy_of.as_deref(), Some("Song (live)"));
    }

    /// A folder copied by hand carries its original's id: the original
    /// keeps it, and the copy gets its own at its next save, saying so.
    #[test]
    fn a_folder_copied_by_hand_gets_its_own_id_at_its_next_save() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let top = Loc::top(Place::Projects);
        let (song_loc, copy_loc) = (top.join("Song").unwrap(), top.join("Song copy").unwrap());
        let a = lib.save_project(&song_loc, &song("Song", 1), 10).unwrap();
        copy_by_hand(&lib.path(&song_loc).unwrap(), &lib.path(&copy_loc).unwrap());
        assert_eq!(id_of(&lib, &copy_loc), a.id);
        // The original saves as ever.
        assert_eq!(
            lib.save_project(&song_loc, &song("Song", 2), 10).unwrap(),
            a
        );
        // The copy is told apart.
        let c = lib
            .save_project(&copy_loc, &song("Song copy", 3), 10)
            .unwrap();
        assert!(valid_id(&c.id) && c.id != a.id, "{c:?}");
        assert_eq!(c.copy_of.as_deref(), Some("Song"));
        assert_eq!(id_of(&lib, &copy_loc), c.id);
        // Once: after that both keep theirs.
        assert_eq!(
            lib.save_project(&copy_loc, &song("Song copy", 4), 10)
                .unwrap()
                .copy_of,
            None
        );
        assert_eq!(id_of(&lib, &copy_loc), c.id);
        assert_eq!(
            lib.save_project(&song_loc, &song("Song", 5), 10).unwrap(),
            a
        );
    }

    /// Copied by hand and the original renamed by hand too: neither is in
    /// the folder it was saved in, so the first saved keeps the id and the
    /// other gets its own when it is saved.
    #[test]
    fn with_no_original_in_its_folder_the_first_saved_keeps_the_id() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let top = Loc::top(Place::Projects);
        let song_loc = top.join("Song").unwrap();
        let a = lib.save_project(&song_loc, &song("Song", 1), 10).unwrap();
        let dir = lib.path(&song_loc).unwrap();
        copy_by_hand(&dir, &lib.path(&top.join("Song copy").unwrap()).unwrap());
        fs::rename(&dir, lib.path(&top.join("Song old").unwrap()).unwrap()).unwrap();
        let old = lib
            .save_project(&top.join("Song old").unwrap(), &song("Song old", 2), 10)
            .unwrap();
        assert_eq!(old, a);
        let c = lib
            .save_project(&top.join("Song copy").unwrap(), &song("Song copy", 3), 10)
            .unwrap();
        assert_ne!(c.id, a.id);
        assert_eq!(c.copy_of.as_deref(), Some("Song old"));
    }

    /// The SD card plan's B3: a project saved on the card, in its own
    /// MPFree / Projects, whole there (its sounds too), its earlier saves
    /// kept, and nothing on the card moved to another folder: old parts
    /// are copied into versions/ and renamed in place. Only while the card
    /// is open for saving.
    #[test]
    fn a_project_saves_whole_on_the_sd_card_with_nothing_moved_across_folders() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let card = d.join("card");
        fs::create_dir_all(card.join(CARD_FOLDER)).unwrap();
        fs::write(card.join("Akai song.xpj"), b"theirs").unwrap();
        lib.set_card(Some(card.clone()));
        let p = Library::card_projects().join("Night drive").unwrap();
        assert!(Library::is_project_loc(&p));
        assert!(!Library::is_project_loc(
            &Loc::top(Place::Card).join("Night drive").unwrap()
        ));
        // Read only: refused, nothing written.
        let e = lib
            .save_project(&p, &song("Night drive", 1), 3)
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        assert!(!card.join("MPFree/Projects").exists());
        // Open for saving: MPFree / Projects is made, and the project is
        // whole there with its sound.
        lib.set_card_saves(true);
        let kick = NewSample::new(
            "Kick.wav",
            Arc::new(|w: &mut dyn Write| w.write_all(b"RIFFkick")),
        );
        for t in 1..=5 {
            lib.save_project_with(&p, &song("Night drive", t), 3, std::slice::from_ref(&kick))
                .unwrap();
        }
        let dir = card.join("MPFree/Projects/Night drive");
        assert_eq!(fs::read(dir.join("samples/Kick.wav")).unwrap(), b"RIFFkick");
        assert_eq!(
            lib.open_project(&p).unwrap().part("transport"),
            Some("bpm = 5\n")
        );
        let v = lib.versions(&p).unwrap();
        assert_eq!(v.iter().map(|v| v.saved).collect::<Vec<_>>(), [4, 3, 2]);
        assert_eq!(
            lib.open_version(&p, &v[0].id).unwrap().part("transport"),
            Some("bpm = 4\n")
        );
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, [PARTS, PROJECT_FILE, SAMPLES, VERSIONS]);
        assert!(fs::read_dir(dir.join(VERSIONS)).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with('.')));
        assert_eq!(fs::read(card.join("Akai song.xpj")).unwrap(), b"theirs");
        // A save cut off after the old parts went aside: the new parts
        // were whole, so they go in at the next open, and the old go.
        fs::rename(dir.join(PARTS), dir.join(OLD_PARTS)).unwrap();
        fs::create_dir(dir.join(NEW_PARTS)).unwrap();
        fs::write(dir.join(NEW_PARTS).join("transport.txt"), "bpm = 6\n").unwrap();
        let six = song("Night drive", 6);
        fs::write(
            dir.join("project.txt.part"),
            project_text(&six.meta, &six.parts),
        )
        .unwrap();
        fs::create_dir_all(dir.join(VERSIONS).join(".9-9.part/parts")).unwrap();
        // On a card open read only it reads as the save being made, and
        // nothing on the card changes.
        lib.set_card_saves(false);
        let before = crate::tests::tree(&card);
        assert_eq!(
            lib.open_project(&p).unwrap().part("transport"),
            Some("bpm = 6\n")
        );
        assert_eq!(
            lib.versions(&p).unwrap().len(),
            3,
            "a half-made copy isn't a save"
        );
        assert_eq!(crate::tests::tree(&card), before);
        lib.set_card_saves(true);
        assert_eq!(
            lib.open_project(&p).unwrap().part("transport"),
            Some("bpm = 6\n")
        );
        assert!(!dir.join(OLD_PARTS).exists() && !dir.join(NEW_PARTS).exists());
        assert!(!dir.join("project.txt.part").exists());
        assert_eq!(lib.project_meta(&p).unwrap().saved, 6);
        assert!(!dir.join(VERSIONS).join(".9-9.part").exists());
        assert!(dir.join(PARTS).join("transport.txt").is_file());
        // A sound added to the saved project, renamed in from a longer
        // hidden name.
        let src = d.join("snare.wav");
        fs::write(&src, b"RIFFsnare").unwrap();
        let name = lib.add_sample_file(&p, &src, "snare.wav").unwrap();
        assert_eq!(
            fs::read(lib.sample_path(&p, &name).unwrap()).unwrap(),
            b"RIFFsnare"
        );
        // Copied on the card outside mpfree: a copy, with an id of its own.
        let a = lib.save_project(&p, &song("Night drive", 7), 3).unwrap();
        crate::copy_tree(&dir, &card.join("MPFree/Projects/Night drive copy"), 0).unwrap();
        let c = Library::card_projects().join("Night drive copy").unwrap();
        let s = lib
            .save_project(&c, &song("Night drive copy", 8), 3)
            .unwrap();
        assert_ne!(s.id, a.id);
        assert_eq!(s.copy_of.as_deref(), Some("Night drive"));
        // While read only, a sound can't be added either.
        lib.set_card_saves(false);
        assert!(lib.add_sample_file(&p, &src, "snare.wav").is_err());
    }

    /// B3c: each save on the SD card keeps its project.txt and parts (not
    /// its sounds) on the stick, by its id. When the card's last save
    /// doesn't check, the stick's copy opens if it is newer than any
    /// earlier save on the card that checks, even on a card open read
    /// only; it goes when the project is deleted for good. Projects on the
    /// stick have none.
    #[test]
    fn a_card_projects_small_files_are_kept_on_the_stick() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let card = d.join("card");
        fs::create_dir_all(card.join(CARD_FOLDER)).unwrap();
        lib.set_card(Some(card.clone()));
        lib.set_card_saves(true);
        let p = Library::card_projects().join("Night drive").unwrap();
        let s1 = lib.save_project(&p, &song("Night drive", 1), 3).unwrap();
        assert_eq!(s1.no_stick_copy, None);
        let s2 = lib.save_project(&p, &song("Night drive", 2), 3).unwrap();
        assert_eq!(s2.id, s1.id);
        let top = lib.root().join(crate::WORK).join(CARD_COPIES);
        let copy = top.join(&s2.id);
        assert_eq!(
            fs::read_to_string(copy.join(PARTS).join("transport.txt")).unwrap(),
            "bpm = 2\n"
        );
        let names: Vec<String> = fs::read_dir(&top)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(
            names,
            std::slice::from_ref(&s2.id),
            "nothing half made left"
        );
        // The card's last save cut short: the stick's copy opens, newer
        // than the earlier save on the card.
        let dir = card.join("MPFree/Projects/Night drive");
        let text = fs::read_to_string(dir.join(PROJECT_FILE)).unwrap();
        fs::write(dir.join(PARTS).join("transport.txt"), "bpm").unwrap();
        let want = Some(FellBack {
            last: Some(2),
            version: String::new(),
            saved: 2,
            from_stick: true,
        });
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!(
            (o.snap.part("transport"), &o.fell_back),
            (Some("bpm = 2\n"), &want)
        );
        lib.set_card_saves(false);
        let before = crate::tests::tree(&card);
        assert_eq!(lib.open_project_checked(&p).unwrap().fell_back, want);
        assert_eq!(crate::tests::tree(&card), before);
        lib.set_card_saves(true);
        // project.txt gone too: found by the folder it was saved in.
        fs::remove_file(dir.join(PROJECT_FILE)).unwrap();
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!(
            o.fell_back.map(|f| (f.last, f.from_stick)),
            Some((None, true))
        );
        // A copy that doesn't check isn't used: the save before on the
        // card opens.
        fs::write(dir.join(PROJECT_FILE), &text).unwrap();
        fs::write(copy.join(PARTS).join("transport.txt"), "x").unwrap();
        let o = lib.open_project_checked(&p).unwrap();
        assert_eq!(
            o.fell_back.map(|f| (f.saved, f.from_stick)),
            Some((1, false))
        );
        // The next save puts a new copy in place of the old.
        lib.save_project(&p, &song("Night drive", 3), 3).unwrap();
        assert_eq!(
            fs::read_to_string(copy.join(PARTS).join("transport.txt")).unwrap(),
            "bpm = 3\n"
        );
        // Deleted for good: its copy goes too.
        lib.delete_for_good(&p).unwrap();
        assert!(!copy.exists());
        // A project on the stick keeps none.
        let stick = Loc::top(Place::Projects).join("Song").unwrap();
        lib.save_project(&stick, &song("Song", 1), 3).unwrap();
        assert_eq!(fs::read_dir(&top).unwrap().count(), 0);
    }

    /// A project saved by a build from before ids gets one at its first
    /// save here; autosave's project never has one.
    #[test]
    fn older_projects_get_an_id_and_autosave_has_none() {
        let d = temp();
        let lib = Library::at(&d).unwrap();
        let p = Loc::top(Place::Projects).join("Old song").unwrap();
        lib.save_project(&p, &song("Old song", 1), 10).unwrap();
        // As an older build writes it: no id line.
        let dir = lib.path(&p).unwrap();
        fs::write(dir.join(PROJECT_FILE), meta("Old song", 1).to_text()).unwrap();
        assert_eq!(id_of(&lib, &p), "");
        let s = lib.save_project(&p, &song("Old song", 2), 10).unwrap();
        assert!(valid_id(&s.id) && s.copy_of.is_none(), "{s:?}");
        assert_eq!(id_of(&lib, &p), s.id);
        let mut auto = song("Autosave of Old song", 3);
        auto.meta.mark_autosave();
        let at = lib.autosave_project().unwrap();
        assert_eq!(lib.save_project(&at, &auto, 0).unwrap(), Saved::default());
        let m = lib.project_meta(&at).unwrap();
        assert_eq!((m.id.as_str(), m.folder.as_str()), ("", ""));
    }
}
