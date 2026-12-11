//! The creator's command line: `mpfree-stick help` lists the commands.
//! The `mpfree-stick` program is this, and the creator's window runs itself
//! as this (`mpfree-creator --cli ...`) with the rights to write a disk.

use crate::dev::DevTools;
use crate::stick::{self, Build, Disk, Programs};
use crate::{disks, recipe, ssh, update, Msg, CREATOR};
use mpfree_diskimage::ext4::Ext4;
use mpfree_diskimage::{gpt, Offset, ReadAt, WriteAt};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const HELP: &str = "\
mpfree-stick: makes an MPFree boot stick for the MPC One (Gen 1) from your own Akai update file.
MPFree has only been tested on the MPC One (Gen 1). Nothing here reads or writes the MPC itself.

  mpfree-stick check UPDATE [--any-update]
      Checks Akai's update file (read-only).
  mpfree-stick disks
      Lists the USB disks (read-only).
  mpfree-stick write UPDATE --device DISK --yes-erase DISK [OPTIONS] [--fresh-data | --keep-data]
      Makes the stick. Erases partitions 1, 2, 3 and 5 and the partition table. Partition 4 (your
      settings, files and backups) is kept if the stick already has MPFree on it, unless --fresh-data.
      With --keep-data, nothing is written unless partition 4 is MPFree's (kept, or new and never
      started): not if it holds data this version can't keep, nor on a stick that isn't MPFree's.
      DISK may be an image file of 16 GB or more, for trying it out, or mpfree (twice) to make the one
      MPFree stick that is in again: it says which disk that is before it writes.
  mpfree-stick build UPDATE --out FILE [OPTIONS]
      Makes a small stick image file (partition 4 only 64 MiB), for tests.
  mpfree-stick inspect --device DISK
      What is on an MPFree stick: its partitions, what made it, the setup mode, the backups (read-only).
  mpfree-stick copy-backup --device DISK --to FOLDER
      Copies the newest eMMC backup off the stick into FOLDER, checked against its SHA256SUMS
      (read-only on the stick).
  mpfree-stick setup-mode --device DISK install|remove
      Sets what the setup partition's autorun.sh does on the MPC: install the startup hook, or remove it.
  mpfree-stick setup-log --device DISK
      Prints what autorun.sh did on the MPC (read-only).
  mpfree-stick logs --device DISK
      Prints what the stick's systems saved on its log partition, MAC addresses and USB serial
      numbers hidden (read-only).
  mpfree-stick make-ssh-key FOLDER [--name NAME]
      Makes an SSH key pair for developer SSH (NAME defaults to mpfree_ed25519).

UPDATE may be a folder: the supported update in it is used. DISK may be mpfree for the one MPFree
stick that is in. Reading or writing a disk needs root or an administrator.

Options for write and build:
  --programs FOLDER  mpfree, mpfree-screen-log and mpfree-startup built for the MPC (default:
                     $MPFREE_STICK_PROGRAMS, stick-programs/ next to this program, or the clone's armv7
                     release build)
  --kits FILE        partition 3's kits.bin (default: MPFree's own kits, from the Drums synth, then
                     the free kits in the programs folder's free-kits when it has one)
  --ssh-key FILE     developer SSH, off without it: your public key file (key-only root, port 2222)
  --any-update       developer option: take an Akai update MPFree does not know
  --work FOLDER      where Akai's system is unpacked while the stick is made (default: the temporary
                     folder; needs about 1.5 GB)
  --dev-tools FOLDER developer tools for Akai's system, on partition 5 under /mpfree-dev with SHA256SUMS
                     and MPFREE-DEV.txt (plain files and folders, no links, at most 64 MiB and 512
                     files). MPFree never reads them; Akai's system mounts them noexec (run with sh)
  --record FOLDER    also saves this run's report as report.txt and, with --ssh-key, the stick's host
                     key as known_hosts, in a new FOLDER/creator-stick-<UTC>/ (for the device rounds)
  --new-backup       the stick's first start backs the MPC up again even if partition 4 has a backup
                     (from an earlier first start), keeping the backups it has. Without it, a backup of
                     this MPC already there is used, and the first start shows when it was made
  --no-backup        the stick's first start makes no backup of the MPC (about 10 to 20 minutes saved;
                     MPFree's Prefs can make one later)
  --no-akai-kits     the stick's first start brings in none of Akai's kits and samples (about 10 minutes
                     saved; MPFree's Prefs can bring them in later). Without a backup, they are read
                     straight from the MPC through the read-only window
  --akai-kits        with --keep-data: the first start brings in Akai's kits and samples if they were
                     left out before

Developer options for how the MPC's startup hook starts the stick (without them, the soft-reboot):
  --kexec-file       the hook restarts into Akai's own kernel from the MPC (file-based kexec) with this
                     stick as its root, and soft-reboots if that is refused
  --loadpin-off      with --kexec-file: that kernel's command line also has loadpin.enforce=0
  --chain            with --kexec-file --loadpin-off: on that kernel the stick's system restarts once
                     more, into its own kernel and a device tree made for this MPC (its eMMC and SD card
                     controllers disabled, Ethernet's PHY ID). One try per power-on
  --live-dtb FILE    with --chain: the MPC's running tree, read on its installed system
                     (collect-over-ssh.sh --kexec-preflight's live.dtb, with its release.txt beside it)

  --status FILE      (before the command) also writes each progress line to FILE, for the window
";

/// Progress and notes: to stdout, and to the status file if there is one.
struct Out {
    status: Option<File>,
    /// Every line, for `--record`'s report.
    log: Vec<String>,
}

impl Out {
    fn line(&mut self, line: &str) {
        println!("{line}");
        self.log.push(line.to_string());
        if let Some(f) = &mut self.status {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }

    fn say(&mut self, m: Msg) {
        self.line(&m.line());
    }
}

struct Args {
    words: Vec<String>,
}

impl Args {
    fn flag(&mut self, name: &str) -> bool {
        match self.words.iter().position(|w| w == name) {
            Some(i) => {
                self.words.remove(i);
                true
            }
            None => false,
        }
    }

    fn value(&mut self, name: &str) -> io::Result<Option<String>> {
        match self.words.iter().position(|w| w == name) {
            Some(i) if i + 1 < self.words.len() => {
                let v = self.words.remove(i + 1);
                self.words.remove(i);
                Ok(Some(v))
            }
            Some(_) => Err(usage(&format!("{name} needs a value"))),
            None => Ok(None),
        }
    }

    fn need(&mut self, name: &str) -> io::Result<String> {
        self.value(name)?
            .ok_or_else(|| usage(&format!("{name} is needed")))
    }

    fn positional(&mut self, what: &str) -> io::Result<String> {
        match self.words.iter().position(|w| !w.starts_with("--")) {
            Some(i) => Ok(self.words.remove(i)),
            None => Err(usage(&format!("{what} is needed"))),
        }
    }

    fn done(&self) -> io::Result<()> {
        match self.words.first() {
            Some(w) => Err(usage(&format!("{w} is not understood here"))),
            None => Ok(()),
        }
    }
}

fn usage(msg: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{msg} (mpfree-stick help lists the commands)"),
    )
}

/// A stick, or an image file standing in for one.
enum Target {
    File(File, u64),
    Disk(disks::OpenDisk),
}

impl Target {
    fn open(dev: &str, write: bool) -> io::Result<Target> {
        // `mpfree`: the one MPFree stick that is in (never for `write`, which needs the disk named).
        let found;
        let dev = if dev == "mpfree" {
            found = disks::find_mpfree()?;
            found.as_str()
        } else {
            dev
        };
        let p = Path::new(dev);
        if p.is_file() {
            let f = std::fs::OpenOptions::new()
                .read(true)
                .write(write)
                .open(p)?;
            let len = f.metadata()?.len();
            return Ok(Target::File(f, len));
        }
        let d = if write {
            disks::open_write(dev)?
        } else {
            disks::open_read(dev)?
        };
        Ok(Target::Disk(d))
    }

    fn bytes(&self) -> u64 {
        match self {
            Target::File(_, n) => *n,
            Target::Disk(d) => d.info.bytes,
        }
    }

    fn finish(self) -> io::Result<()> {
        match self {
            Target::File(f, _) => f.sync_all(),
            Target::Disk(d) => d.finish(),
        }
    }
}

impl ReadAt for Target {
    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        match self {
            Target::File(f, _) => f.read_at(buf, offset),
            Target::Disk(d) => d.read_at(buf, offset),
        }
    }
}

impl WriteAt for Target {
    fn write_at(&self, buf: &[u8], offset: u64) -> io::Result<()> {
        match self {
            Target::File(f, _) => f.write_at(buf, offset),
            Target::Disk(d) => d.write_at(buf, offset),
        }
    }
}

impl Disk for Target {
    fn sync(&self) -> io::Result<()> {
        match self {
            Target::File(f, _) => f.sync_all(),
            Target::Disk(d) => d.sync(),
        }
    }
}

/// MPFree's programs for the MPC: `MPFREE_STICK_PROGRAMS`, else
/// `stick-programs/` next to this program (as a release ships it), else a
/// clone's ARM build.
pub fn default_programs() -> Option<PathBuf> {
    let has = |p: &Path| {
        crate::stick::PROGRAM_FILES
            .iter()
            .all(|f| p.join(f).is_file())
    };
    if let Some(p) = std::env::var_os("MPFREE_STICK_PROGRAMS") {
        return Some(PathBuf::from(p)).filter(|p| has(p));
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("stick-programs"),
        dir.join("../Resources/stick-programs"),
        dir.join("../armv7-unknown-linux-gnueabihf/release"),
        dir.join("../../../target/armv7-unknown-linux-gnueabihf/release"),
    ]
    .into_iter()
    .find(|p| has(p))
}

/// What write and build share: the update checked and unpacked, the
/// programs, the kits and developer SSH.
struct Inputs {
    source: stick::Source,
    programs: Programs,
    kits: Vec<u8>,
    ssh: Option<stick::Ssh>,
    ssh_fingerprint: Option<String>,
    dev: Option<DevTools>,
    work: PathBuf,
    choices: stick::Choices,
}

/// What `write` and `build` ask for, read from their words alone: nothing is
/// opened, read or written. The window's tests hand every command line it
/// makes to [`parse_write`], the same parser `write` runs, so the window and
/// the command line can't drift apart unnoticed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// The update file, or a folder to find the supported update in.
    pub update: PathBuf,
    /// `--programs`
    pub programs: Option<PathBuf>,
    /// `--kits`
    pub kits: Option<PathBuf>,
    /// `--ssh-key`: developer SSH.
    pub ssh_key: Option<PathBuf>,
    /// `--dev-tools`
    pub dev_tools: Option<PathBuf>,
    /// `--any-update`
    pub any_update: bool,
    /// How the MPC's hook starts the stick.
    pub route: AskedRoute,
    /// `--new-backup`
    pub new_backup: bool,
    /// `--no-backup`
    pub no_backup: bool,
    /// `--no-akai-kits`
    pub no_akai_kits: bool,
    /// `--akai-kits`
    pub akai_kits: bool,
    /// `--work`
    pub work: Option<PathBuf>,
    /// `--record`
    pub record: Option<PathBuf>,
}

/// The route asked for, as offline-kexec-stick.py takes them: a
/// [`stick::Route`] once `--live-dtb`'s file is read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AskedRoute {
    /// No route option: the soft-reboot.
    #[default]
    SoftReboot,
    /// `--kexec-file`, with or without `--loadpin-off`.
    KexecFile { loadpin_off: bool },
    /// `--kexec-file --loadpin-off --chain --live-dtb FILE`.
    Chain { live_dtb: PathBuf },
}

/// What `write` does with partition 4 (the musician's settings, files and
/// backups).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Data {
    /// No option: kept if the stick already has MPFree's data on it, else new.
    #[default]
    KeptIfMpfree,
    /// `--fresh-data`: new, whatever the stick holds.
    Fresh,
    /// `--keep-data`: kept, or nothing is written.
    Keep,
}

/// What a `write` command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteAsked {
    /// `--device` (and `--yes-erase`): the disk, or `mpfree` for the one
    /// MPFree stick that is in.
    pub device: String,
    pub data: Data,
    pub asked: Asked,
}

/// Reads a `write` command line, the words after `write`, exactly as
/// `mpfree-stick write` does, without opening anything: a wrong or unknown
/// word is the same error `write` stops with.
pub fn parse_write(words: &[String]) -> io::Result<WriteAsked> {
    write_asked(&mut Args {
        words: words.to_vec(),
    })
}

fn write_asked(a: &mut Args) -> io::Result<WriteAsked> {
    let device = a.need("--device")?;
    let yes = a.need("--yes-erase")?;
    if yes != device {
        return Err(usage("--yes-erase must name the same disk as --device"));
    }
    let data = match (a.flag("--fresh-data"), a.flag("--keep-data")) {
        (true, true) => return Err(usage("--fresh-data and --keep-data: choose one")),
        (true, false) => Data::Fresh,
        (false, true) => Data::Keep,
        (false, false) => Data::KeptIfMpfree,
    };
    let asked = parse_asked(a)?;
    a.done()?;
    Ok(WriteAsked {
        device,
        data,
        asked,
    })
}

/// The options `write` and `build` share, then the update file (the word
/// left over once every option and its value are taken).
fn parse_asked(a: &mut Args) -> io::Result<Asked> {
    let programs = a.value("--programs")?.map(PathBuf::from);
    let kits = a.value("--kits")?.map(PathBuf::from);
    let ssh_key = a.value("--ssh-key")?.map(PathBuf::from);
    let dev_tools = a.value("--dev-tools")?.map(PathBuf::from);
    let any_update = a.flag("--any-update");
    let route = parse_route(a)?;
    let new_backup = a.flag("--new-backup");
    let no_backup = a.flag("--no-backup");
    let no_akai_kits = a.flag("--no-akai-kits");
    let akai_kits = a.flag("--akai-kits");
    if new_backup && no_backup {
        return Err(usage(
            "--new-backup and --no-backup ask for opposite things",
        ));
    }
    if akai_kits && no_akai_kits {
        return Err(usage(
            "--akai-kits and --no-akai-kits ask for opposite things",
        ));
    }
    let work = a.value("--work")?.map(PathBuf::from);
    let record = a.value("--record")?.map(PathBuf::from);
    let update = PathBuf::from(a.positional("the update file")?);
    Ok(Asked {
        update,
        programs,
        kits,
        ssh_key,
        dev_tools,
        any_update,
        route,
        new_backup,
        no_backup,
        no_akai_kits,
        akai_kits,
        work,
        record,
    })
}

/// The developer routes, as offline-kexec-stick.py takes them.
fn parse_route(a: &mut Args) -> io::Result<AskedRoute> {
    let kexec_file = a.flag("--kexec-file");
    let loadpin_off = a.flag("--loadpin-off");
    let chain = a.flag("--chain");
    let live = a.value("--live-dtb")?.map(PathBuf::from);
    if loadpin_off && !kexec_file {
        return Err(usage(
            "--loadpin-off goes with --kexec-file (it changes only that route's command line)",
        ));
    }
    if chain && !(kexec_file && loadpin_off) {
        return Err(usage("--chain goes with --kexec-file and --loadpin-off: only a kernel with LoadPin not enforcing lets the stick's system load its own kernel and device tree"));
    }
    if live.is_some() != chain {
        return Err(usage(
            "--chain needs --live-dtb FILE (the MPC's running tree, for the chain's device tree), and --live-dtb goes only with --chain",
        ));
    }
    Ok(match (kexec_file, live) {
        (false, _) => AskedRoute::SoftReboot,
        (true, None) => AskedRoute::KexecFile { loadpin_off },
        (true, Some(live_dtb)) => AskedRoute::Chain { live_dtb },
    })
}

fn read_small(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    let len = std::fs::metadata(path).map_err(named)?.len();
    if len > max as u64 {
        return Err(usage(&format!(
            "{} is larger than {max} bytes",
            path.display()
        )));
    }
    std::fs::read(path).map_err(named)
}

/// The running tree must have been read on an MPC running the update's own
/// release: the pre-flight's release.txt beside it says which.
fn check_live_release(live: &Path, release: &str, out: &mut Out) -> io::Result<()> {
    let beside = live.with_file_name("release.txt");
    match std::fs::read_to_string(&beside) {
        Ok(t) if t.trim() == release => out.say(Msg::Note(format!(
            "chain: the running tree {} was read on the MPC running {release}, the update's release",
            live.display()
        ))),
        Ok(t) => {
            return Err(usage(&format!(
                "--live-dtb: {} says the MPC ran {}, not the update's {release}; read the tree again on the MPC's installed {release}",
                beside.display(),
                t.trim()
            )))
        }
        Err(_) => out.say(Msg::Note(format!(
            "chain: no release.txt beside {}; it must be read on the MPC running {release}, the update's release",
            live.display()
        ))),
    }
    Ok(())
}

/// Partition 3's kits when `--kits` isn't given: MPFree's own, then the free
/// kits from public-domain libraries when the programs folder has them (a
/// release's does: `mpfree_factory::freekits`).
fn default_kits(programs: &Path, out: &mut Out) -> io::Result<Vec<u8>> {
    use mpfree_factory::freekits;
    let p = programs.join(freekits::STICK_FILE);
    let free = match std::fs::read(&p) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(io::Error::new(e.kind(), format!("{}: {e}", p.display()))),
    };
    let kits = freekits::stick_kits(free.as_deref()).map_err(crate::bad)?;
    if free.is_some() {
        out.say(Msg::Note(format!(
            "kits: MPFree's own, then the free kits in {}",
            p.display()
        )));
    }
    Ok(kits)
}

/// The update file: the path given, or the update to use in a folder.
fn update_path(given: &Path, any_update: bool, out: &mut Out) -> io::Result<PathBuf> {
    let p = given.to_path_buf();
    if !p.is_dir() {
        return Ok(p);
    }
    let found = update::find_in_dir(&p, any_update)?;
    out.say(Msg::Note(format!(
        "in {}: {}",
        p.display(),
        found.display()
    )));
    Ok(found)
}

fn inputs(asked: &Asked, out: &mut Out) -> io::Result<Inputs> {
    let named = |p: &Path, e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", p.display()));
    let programs_dir = match &asked.programs {
        Some(p) => p.clone(),
        None => default_programs().ok_or_else(|| {
            usage("MPFree's programs for the MPC were not found next to this program; give --programs FOLDER")
        })?,
    };
    let kits = match &asked.kits {
        Some(p) => std::fs::read(p).map_err(|e| named(p, e))?,
        None => default_kits(&programs_dir, out)?,
    };
    let route = match &asked.route {
        AskedRoute::SoftReboot => stick::Route::SoftReboot,
        AskedRoute::KexecFile { loadpin_off } => stick::Route::KexecFile {
            loadpin_off: *loadpin_off,
        },
        AskedRoute::Chain { live_dtb } => stick::Route::Chain {
            live_dtb: read_small(live_dtb, crate::dtb::MAX_SIZE)?,
        },
    };
    let choices = stick::Choices {
        new_backup: asked.new_backup,
        no_backup: asked.no_backup,
        no_akai_kits: asked.no_akai_kits,
        akai_kits: asked.akai_kits,
        route,
    };
    let update_path = update_path(&asked.update, asked.any_update, out)?;
    let work = asked.work.clone().unwrap_or_else(std::env::temp_dir);
    // Everything that needs no unpacking is checked first.
    let programs = Programs::from_dir(&programs_dir)?;
    out.say(Msg::Note(format!(
        "programs for the MPC: {}",
        programs_dir.display()
    )));
    let (ssh, ssh_fingerprint) = match &asked.ssh_key {
        Some(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| named(p, e))?;
            let (s, fingerprint) = ssh::for_stick(&text)?;
            out.say(Msg::Note(format!(
                "developer SSH on: root, key only, port 2222; the stick's host key is {fingerprint}"
            )));
            (Some(s), Some(fingerprint))
        }
        None => (None, None),
    };
    let dev = match &asked.dev_tools {
        Some(d) => Some(DevTools::from_dir(d)?),
        None => None,
    };
    let source = stick::open_update(&update_path, &work, asked.any_update, &mut |m| out.say(m))?;
    if let AskedRoute::Chain { live_dtb } = &asked.route {
        check_live_release(live_dtb, &source.release, out)?;
    }
    Ok(Inputs {
        source,
        programs,
        kits,
        ssh,
        ssh_fingerprint,
        dev,
        work,
        choices,
    })
}

fn report(made: &stick::Made, out: &mut Out) {
    for n in &made.notes {
        out.say(Msg::Note(n.clone()));
    }
    for (i, p) in made.layout.table.parts.iter().enumerate() {
        if let Some(p) = p {
            out.say(Msg::Note(format!(
                "partition {}: {} at {} MiB, {} MiB",
                i + 1,
                p.name,
                (p.first * stick::SECTOR) >> 20,
                (p.sectors() * stick::SECTOR) >> 20
            )));
        }
    }
    out.say(Msg::Note(format!(
        "checked by reading back: SHA-256 {}",
        update::hex(&made.head_sha256)
    )));
}

fn inspect(disk: &Target, out: &mut Out) -> io::Result<()> {
    let table = gpt::read(disk)?;
    let r = recipe::Recipe::load();
    for (i, p) in table.parts.iter().enumerate() {
        if let Some(p) = p {
            out.line(&format!(
                "partition {}: {:<18} {:>8} MiB at {} MiB",
                i + 1,
                p.name,
                (p.sectors() * stick::SECTOR) >> 20,
                (p.first * stick::SECTOR) >> 20
            ));
        }
    }
    let Some((_, root)) = stick::root_part(&table) else {
        out.line("not an MPFree stick (no mpfree-test-root partition)");
        return Ok(());
    };
    let fs = Ext4::open(Offset {
        inner: disk,
        start: root.start_bytes(),
        len: root.len_bytes(),
    })?;
    match fs.lookup(stick::ABOUT_FILE)? {
        Some(i) => out.line(&format!(
            "made: {}",
            String::from_utf8_lossy(&fs.read_file(&i)?)
                .trim()
                .replace('\n', "; ")
        )),
        None => out.line("made: (no made-by.txt: not made by the creator)"),
    }
    if let Ok((_, mut img)) = stick::read_setup(disk) {
        let mode = stick::setup_read(&mut img, "mode.txt")?.unwrap_or_default();
        out.line(&format!(
            "setup mode: {}",
            String::from_utf8_lossy(&mode).trim()
        ));
        let sums = match stick::setup_read(&mut img, "mpfree-dev/SHA256SUMS") {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        out.line(&match sums {
            Some(s) => format!(
                "developer tools: {} files under /mpfree-dev (SHA256SUMS)",
                String::from_utf8_lossy(&s).lines().count()
            ),
            None => "developer tools: none".into(),
        });
        let log = stick::setup_read(&mut img, "setup-log.txt")?;
        out.line(&format!(
            "setup log: {}",
            if log.is_some() {
                "there (setup-log)"
            } else {
                "none yet"
            }
        ));
    }
    match table.by_name(&r.data_name) {
        Some((_, p)) => {
            let mut head = [0u8; 64];
            disk.read_at(&mut head, p.start_bytes())?;
            if head.starts_with(stick::MARK.as_bytes()) {
                out.line(
                    "partition 4: new; MPFree makes its filesystem at the first start on the MPC",
                );
            } else {
                match Ext4::open(Offset {
                    inner: disk,
                    start: p.start_bytes(),
                    len: p.len_bytes(),
                }) {
                    Ok(data) => {
                        out.line(&format!("partition 4: {} ext4", data.label));
                        let mut names: Vec<String> = match data.lookup("/backup")? {
                            Some(b) => data
                                .read_dir(&b)?
                                .into_iter()
                                .filter_map(|e| String::from_utf8(e.name).ok())
                                .filter(|n| n.starts_with("mpc-one-emmc-"))
                                .collect(),
                            None => Vec::new(),
                        };
                        names.sort();
                        if names.is_empty() {
                            out.line("backups: none yet");
                        }
                        for n in names {
                            out.line(&format!("backup: {n}"));
                        }
                    }
                    Err(e) => out.line(&format!("partition 4: not readable ({e})")),
                }
            }
        }
        None => out.line("partition 4: missing"),
    }
    Ok(())
}

/// Who owns the folder a backup is copied into, so that the copy belongs to
/// them and not to root: the copy runs with administrator rights (pkexec,
/// sudo, or the macOS password prompt), and the musician must be able to
/// move or delete it. Folders made on the way get the same owner.
struct Owner {
    #[cfg(unix)]
    ids: Option<(u32, u32)>,
    made: Vec<PathBuf>,
}

impl Owner {
    fn of(to: &Path) -> Owner {
        let mut made = Vec::new();
        let mut at = Some(to);
        while let Some(p) = at {
            if p.exists() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    let ids = std::fs::metadata(p).ok().map(|m| (m.uid(), m.gid()));
                    return Owner { ids, made };
                }
                #[cfg(not(unix))]
                return Owner { made };
            }
            made.push(p.to_path_buf());
            at = p.parent();
        }
        Owner {
            #[cfg(unix)]
            ids: None,
            made,
        }
    }

    /// Gives the folders made on the way, the backup folder and its files to
    /// the owner, where they belong to someone else (only root can).
    fn give(&self, dest: &Path) -> io::Result<()> {
        #[cfg(unix)]
        if let Some((uid, gid)) = self.ids {
            use std::os::unix::fs::MetadataExt;
            let mut paths: Vec<PathBuf> = self.made.clone();
            paths.push(dest.to_path_buf());
            for e in std::fs::read_dir(dest)? {
                paths.push(e?.path());
            }
            for p in paths {
                let m = std::fs::symlink_metadata(&p)?;
                if (m.uid(), m.gid()) != (uid, gid) {
                    std::os::unix::fs::lchown(&p, Some(uid), Some(gid))?;
                }
            }
        }
        #[cfg(not(unix))]
        let _ = (dest, &self.made);
        Ok(())
    }
}

/// Every file the stick's systems saved on partition 2 (the log
/// partition), printed with MAC addresses and USB serial numbers hidden.
fn logs(disk: &Target, out: &mut Out) -> io::Result<()> {
    let table = gpt::read(disk)?;
    let (_, p) = table.by_name(stick::LOG_NAME).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "this is not an MPFree stick (no log partition)",
        )
    })?;
    let fs = Ext4::open(Offset {
        inner: disk,
        start: p.start_bytes(),
        len: p.len_bytes(),
    })?;
    let mut stack = vec![("".to_string(), fs.inode(mpfree_diskimage::ext4::ROOT)?)];
    let mut shown = 0u64;
    while let Some((path, dir)) = stack.pop() {
        let mut entries = fs.read_dir(&dir)?;
        entries.sort_by(|a, b| b.name.cmp(&a.name));
        for e in entries {
            let name = String::from_utf8_lossy(&e.name).into_owned();
            if name == "lost+found" && path.is_empty() {
                continue;
            }
            let ino = fs.inode(e.ino)?;
            let full = format!("{path}/{name}");
            match ino.kind() {
                Some(mpfree_diskimage::ext4::Kind::Dir) => stack.push((full, ino)),
                Some(mpfree_diskimage::ext4::Kind::File) => {
                    out.line(&format!("===== {full} ({} bytes)", ino.size));
                    if ino.size > 4 << 20 || shown > 64 << 20 {
                        out.line("(left out: too big to print)");
                        continue;
                    }
                    shown += ino.size;
                    let text = String::from_utf8_lossy(&fs.read_file(&ino)?).into_owned();
                    for l in text.lines() {
                        out.line(&redact(l));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// A log line with MAC addresses and USB serial numbers replaced.
pub fn redact(line: &str) -> String {
    let mut s = line.to_string();
    for key in ["SerialNumber: ", "ID_SERIAL_SHORT=", "ID_SERIAL="] {
        if let Some(i) = s.find(key) {
            let start = i + key.len();
            let end = s[start..]
                .find(char::is_whitespace)
                .map_or(s.len(), |n| start + n);
            s.replace_range(start..end, "<SERIAL>");
        }
    }
    let b = s.as_bytes();
    let hex = |c: u8| c.is_ascii_hexdigit();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let mac = i + 17 <= b.len()
            && (0..6).all(|k| hex(b[i + 3 * k]) && hex(b[i + 3 * k + 1]))
            && (0..5).all(|k| b[i + 3 * k + 2] == b':')
            && (i == 0 || !hex(b[i - 1]))
            && (i + 17 == b.len() || !hex(b[i + 17]));
        if mac {
            out.push_str("<MAC>");
            i += 17;
        } else {
            let c = s[i..].chars().next().unwrap_or(' ');
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// `YYYYMMDDTHHMMSSZ` for seconds since 1970 (UTC), as the Python
/// builder names its folders.
pub fn utc_stamp(secs: u32) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// `--record FOLDER`: a new `FOLDER/creator-stick-<UTC>/` (the stick's
/// time) holding report.txt, every line this run printed and then the lines
/// the device round's tools read (the kernel release, the log partition's
/// PARTUUID), and, with developer SSH, known_hosts: the stick's host key
/// under the name the tools check it by (`mpfree-kexec-test`). The folder
/// and its files belong to the owner of the folder it is made in, not root.
fn record(
    base: &Path,
    made: &stick::Made,
    i: &Inputs,
    target: &str,
    out: &mut Out,
    done: &str,
) -> io::Result<()> {
    let dir = base.join(format!("creator-stick-{}", utc_stamp(made.values.time)));
    let owner = Owner::of(&dir);
    std::fs::create_dir_all(base)?;
    std::fs::create_dir(&dir)
        .map_err(|e| io::Error::new(e.kind(), format!("--record: {}: {e}", dir.display())))?;
    let v = &made.values;
    let mut text = format!(
        "{CREATOR}: mpfree-stick, the stick {target}\nfrom {} (Akai build {})\n\n",
        i.source.path.display(),
        i.source.update.build
    );
    for l in &out.log {
        text.push_str(l);
        text.push('\n');
    }
    text.push_str(&format!("done {done}\n\n"));
    text.push_str(&format!("its kernel release: {}\n", v.release));
    text.push_str(&format!("partition 2 logs PARTUUID {}\n", v.log_uuid));
    text.push_str(&format!("partition 3 kits PARTUUID {}\n", v.kits_uuid));
    text.push_str(&format!("partition 4 data PARTUUID {}\n", v.data_uuid));
    text.push_str("pad player user: mpfree (the creator's recipe, --app-user)\n");
    text.push_str(&match &i.ssh_fingerprint {
        Some(f) => format!("developer SSH: on (root, key only, port 2222); host key {f}\n"),
        None => "developer SSH: off (no --ssh-key)\n".into(),
    });
    std::fs::write(dir.join("report.txt"), text)?;
    if let Some(s) = &i.ssh {
        let mut f = s.host_public.split_whitespace();
        let (Some(kind), Some(key)) = (f.next(), f.next()) else {
            return Err(crate::bad("the stick's host key line is not a public key"));
        };
        std::fs::write(
            dir.join("known_hosts"),
            format!("mpfree-kexec-test {kind} {key}\n"),
        )?;
    }
    if let Err(e) = owner.give(&dir) {
        out.say(Msg::Note(format!(
            "the record could not be given to the folder's owner ({e})"
        )));
    }
    out.say(Msg::Note(format!("recorded in {}", dir.display())));
    Ok(())
}

/// The status file the window reads. The window makes it, as the person
/// using the computer, in the temporary folder, and this runs as root
/// (pkexec): opening it with O_CREAT there is refused, even to root, where
/// `fs.protected_regular` is on (the default on Fedora and other systemd
/// systems), because root doesn't own it. So an existing file is opened
/// without O_CREAT, and only a missing one is made.
fn open_status(p: &Path) -> io::Result<File> {
    match std::fs::OpenOptions::new().append(true).open(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p),
        r => r,
    }
}

fn main_inner(words: Vec<String>, out: &mut Out) -> io::Result<String> {
    let mut a = Args { words };
    if let Some(p) = a.value("--status")? {
        out.status = Some(
            open_status(Path::new(&p))
                .map_err(|e| io::Error::new(e.kind(), format!("the status file {p}: {e}")))?,
        );
    }
    let cmd = if a.words.is_empty() {
        "help".to_string()
    } else {
        a.words.remove(0)
    };
    match cmd.as_str() {
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(String::new())
        }
        "--version" | "version" => Ok(CREATOR.to_string()),
        "check" => {
            let any = a.flag("--any-update");
            let path = update_path(Path::new(&a.positional("the update file")?), any, out)?;
            out.say(Msg::Note(format!(
                "update file SHA-256: {}",
                update::hex(&update::file_sha256(&path)?)
            )));
            let work = a
                .value("--work")?
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            a.done()?;
            let src = stick::open_update(&path, &work, any, &mut |m| out.say(m))?;
            Ok(format!(
                "the update is good: Akai build {}, kernel {}, panel turned {} degrees",
                src.update.build, src.release, src.rotation
            ))
        }
        "disks" => {
            a.done()?;
            let list = disks::list()?;
            for d in &list {
                out.line(&format!(
                    "disk {}\t{}\t{}\t{}",
                    d.id,
                    d.bytes,
                    d.name.trim(),
                    if d.mounted.is_empty() {
                        "-".to_string()
                    } else {
                        d.mounted.join(", ")
                    }
                ));
            }
            Ok(format!("{} USB disk(s)", list.len()))
        }
        "build" => {
            let out_path = PathBuf::from(a.need("--out")?);
            let asked = parse_asked(&mut a)?;
            a.done()?;
            let i = inputs(&asked, out)?;
            let b = Build {
                source: &i.source,
                programs: &i.programs,
                kits: &i.kits,
                ssh: i.ssh.as_ref(),
                dev: i.dev.as_ref(),
                creator: CREATOR,
                choices: i.choices.clone(),
            };
            let made = stick::build_image(&b, &out_path, &mut |m| out.say(m))?;
            report(&made, out);
            let done = format!("made {}", out_path.display());
            if let Some(base) = &asked.record {
                record(base, &made, &i, &out_path.display().to_string(), out, &done)?;
            }
            Ok(done)
        }
        "write" => {
            // Every word is read before anything is opened: a wrong one stops
            // here, not after Akai's system is unpacked.
            let w = write_asked(&mut a)?;
            let mut dev = w.device.clone();
            // mpfree: the one USB disk that holds an MPFree stick already, found
            // before anything is unpacked, and said before it is written.
            if dev == "mpfree" {
                dev = disks::find_mpfree()?;
                out.say(Msg::Note(format!("the one MPFree stick that is in: {dev}")));
            }
            let (fresh, keep) = (w.data == Data::Fresh, w.data == Data::Keep);
            let i = inputs(&w.asked, out)?;
            let target = Target::open(&dev, true)?;
            // An update that must keep the backup never erases it: a partition 4
            // that holds a filesystem this version can't keep stops it here.
            if keep && stick::existing_data(&target).is_none() && stick::holds_data(&target) {
                return Err(io::Error::other(
                    "this stick's saved data (partition 4) is not in a form this version of MPFree \
                     can keep, so nothing was written. Copy the backup to this computer first, \
                     then make the stick again with \"Erase it and start fresh\"",
                ));
            }
            // Nor does it erase a stick that isn't MPFree's: the window offers an
            // update by what the system shows without administrator rights (a
            // drive named MPFREE, on macOS and Windows), and an update asks for
            // no erase tick. Only MPFree's data partition, or a new one never
            // started, may be written over without it.
            if keep && stick::existing_data(&target).is_none() && !stick::marked_data(&target) {
                return Err(io::Error::other(format!(
                    "{}. To put MPFree on it, make the stick again and tick \"Yes, erase this stick\"",
                    stick::NOT_AN_MPFREE_STICK
                )));
            }
            out.say(Msg::Note(format!(
                "writing {dev} ({:.1} GB)",
                target.bytes() as f64 / 1e9
            )));
            let b = Build {
                source: &i.source,
                programs: &i.programs,
                kits: &i.kits,
                ssh: i.ssh.as_ref(),
                dev: i.dev.as_ref(),
                creator: CREATOR,
                choices: i.choices.clone(),
            };
            let made = stick::write_disk(&b, &target, target.bytes(), &i.work, fresh, &mut |m| {
                out.say(m)
            })?;
            report(&made, out);
            target.finish()?;
            let done = "the stick is ready: put it in the MPC and follow the creator's next steps"
                .to_string();
            if let Some(base) = &w.asked.record {
                record(base, &made, &i, &dev, out, &done)?;
            }
            Ok(done)
        }
        "inspect" => {
            let dev = a.need("--device")?;
            a.done()?;
            let t = Target::open(&dev, false)?;
            inspect(&t, out)?;
            Ok(String::new())
        }
        "copy-backup" => {
            let dev = a.need("--device")?;
            let to = PathBuf::from(a.need("--to")?);
            a.done()?;
            let t = Target::open(&dev, false)?;
            let owner = Owner::of(&to);
            let dest = stick::copy_backup(&t, &to, &mut |m| out.say(m))?;
            if let Err(e) = owner.give(&dest) {
                out.say(Msg::Note(format!(
                    "the copy could not be given to the folder's owner ({e})"
                )));
            }
            Ok(format!("the backup is in {}", dest.display()))
        }
        "setup-mode" => {
            let dev = a.need("--device")?;
            let mode = a.positional("install or remove")?;
            a.done()?;
            let t = Target::open(&dev, true)?;
            stick::set_mode(&t, t.bytes(), &mode)?;
            t.finish()?;
            Ok(format!("the setup partition now says {mode}"))
        }
        "setup-log" => {
            let dev = a.need("--device")?;
            a.done()?;
            let t = Target::open(&dev, false)?;
            let (_, mut img) = stick::read_setup(&t)?;
            match stick::setup_read(&mut img, "setup-log.txt")? {
                Some(log) => {
                    print!("{}", String::from_utf8_lossy(&log));
                    Ok(String::new())
                }
                None => Ok("no setup log yet: autorun.sh has not run on the MPC".into()),
            }
        }
        "logs" => {
            let dev = a.need("--device")?;
            a.done()?;
            let t = Target::open(&dev, false)?;
            logs(&t, out)?;
            Ok(String::new())
        }
        "make-ssh-key" => {
            let dir = PathBuf::from(a.positional("the folder")?);
            let name = a
                .value("--name")?
                .unwrap_or_else(|| "mpfree_ed25519".into());
            a.done()?;
            let (k, p) = ssh::make_user_key(&dir, &name)?;
            Ok(format!("made {} and {}", k.display(), p.display()))
        }
        other => Err(usage(&format!("unknown command {other}"))),
    }
}

/// Runs one command; the exit status (0: done, 1: an error, said as `error ...`).
pub fn main(args: Vec<String>) -> i32 {
    let mut out = Out {
        status: None,
        log: Vec::new(),
    };
    match main_inner(args, &mut out) {
        Ok(msg) => {
            if !msg.is_empty() {
                out.line(&format!("done {msg}"));
            }
            0
        }
        Err(e) => {
            out.line(&format!("error {e}"));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::redact;

    /// As root (pkexec or sudo), a backup copied into someone's folder is
    /// theirs, with the folders made on the way. Needs root to try.
    #[cfg(unix)]
    #[test]
    fn the_copy_belongs_to_the_folders_owner() {
        use std::os::unix::fs::MetadataExt;
        let base = std::env::temp_dir().join(format!("mpfree-owner-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        if std::os::unix::fs::chown(&base, Some(4321), Some(4321)).is_err() {
            std::fs::remove_dir_all(&base).unwrap();
            eprintln!("skipped: needs root");
            return;
        }
        let to = base.join("MPFree backups").join("more");
        let owner = super::Owner::of(&to);
        let dest = to.join("mpc-one-emmc-20261115T120000Z");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("SHA256SUMS"), b"x").unwrap();
        owner.give(&dest).unwrap();
        for p in [
            base.join("MPFree backups"),
            to.clone(),
            dest.clone(),
            dest.join("SHA256SUMS"),
        ] {
            let m = std::fs::metadata(&p).unwrap();
            assert_eq!((m.uid(), m.gid()), (4321, 4321), "{}", p.display());
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_free_kits_follow_mpfrees_own_when_the_programs_folder_has_them() {
        use mpfree_factory::{freekits, kitfile};
        let dir = std::env::temp_dir().join(format!("mpfree-free-kits-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut out = super::Out {
            status: None,
            log: Vec::new(),
        };
        // None there: MPFree's own kits only, as before.
        let own = super::default_kits(&dir, &mut out).unwrap();
        assert_eq!(own, mpfree_factory::drums::kits_file());
        assert!(out.log.is_empty());
        let s = kitfile::Sound {
            note: 36,
            name: "Kick".into(),
            audio: vec![1, -1, 2, -2],
        };
        let free = kitfile::kits_bytes(&[("Big Rusty Drums".into(), kitfile::kit_bytes(&[s]))]);
        std::fs::write(dir.join(freekits::STICK_FILE), &free).unwrap();
        let kits = kitfile::parse_kits(&super::default_kits(&dir, &mut out).unwrap()).unwrap();
        assert_eq!(kits.len(), mpfree_factory::drums::kits().len() + 1);
        assert_eq!(kits.last().unwrap().0, "Big Rusty Drums");
        assert!(out.log[0].contains("the free kits"));
        // A damaged file stops the build.
        std::fs::write(dir.join(freekits::STICK_FILE), &free[..free.len() - 1]).unwrap();
        assert!(super::default_kits(&dir, &mut out).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn utc_stamps_name_folders_as_the_python_builder_does() {
        assert_eq!(super::utc_stamp(0), "19700101T000000Z");
        assert_eq!(super::utc_stamp(951_782_400), "20000229T000000Z");
        assert_eq!(super::utc_stamp(1_794_791_045), "20261116T010405Z");
        assert_eq!(super::utc_stamp(4_102_444_799), "20991231T235959Z");
    }

    #[test]
    fn redact_hides_mac_addresses_and_usb_serial_numbers() {
        assert_eq!(
            redact("eth0: link up, address 0a:1B:2c:3d:4e:5f, 100 Mbps"),
            "eth0: link up, address <MAC>, 100 Mbps"
        );
        assert_eq!(redact("0a:1b:2c:3d:4e:5f"), "<MAC>");
        assert_eq!(
            redact("usb 1-1: SerialNumber: 4C530001230915117325 more"),
            "usb 1-1: SerialNumber: <SERIAL> more"
        );
        assert_eq!(redact("ID_SERIAL=SanDisk_Ultra_1234"), "ID_SERIAL=<SERIAL>");
        // Times and longer hex runs are not addresses.
        assert_eq!(redact("at 12:34:56.789"), "at 12:34:56.789");
        assert_eq!(
            redact("x0a:1b:2c:3d:4e:5f0"),
            "x0a:1b:2c:3d:4e:5f0",
            "an address only stands alone"
        );
        assert_eq!(redact("päd 1 – ok"), "päd 1 – ok");
    }

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    /// `write`'s words, read without opening anything: the options in any
    /// order, the update file wherever it stands among them.
    #[test]
    fn parse_write_reads_every_option() {
        use super::{parse_write, Asked, AskedRoute, Data, WriteAsked};
        use std::path::PathBuf;
        let w = parse_write(&words(
            "--device /dev/sdx --yes-erase /dev/sdx --programs P --kits K --ssh-key S.pub \
             --dev-tools D --any-update --kexec-file --loadpin-off --chain --live-dtb L \
             --new-backup --no-akai-kits --work W --record R --fresh-data U.img",
        ))
        .unwrap();
        let p = |s: &str| Some(PathBuf::from(s));
        assert_eq!(
            w,
            WriteAsked {
                device: "/dev/sdx".into(),
                data: Data::Fresh,
                asked: Asked {
                    update: "U.img".into(),
                    programs: p("P"),
                    kits: p("K"),
                    ssh_key: p("S.pub"),
                    dev_tools: p("D"),
                    any_update: true,
                    route: AskedRoute::Chain {
                        live_dtb: "L".into()
                    },
                    new_backup: true,
                    no_backup: false,
                    no_akai_kits: true,
                    akai_kits: false,
                    work: p("W"),
                    record: p("R"),
                },
            }
        );
        let w = parse_write(&words(
            "U.img --keep-data --device mpfree --yes-erase mpfree",
        ))
        .unwrap();
        assert_eq!((w.device.as_str(), w.data), ("mpfree", Data::Keep));
        assert_eq!(w.asked.route, AskedRoute::SoftReboot);
        assert_eq!(w.asked.update, PathBuf::from("U.img"));
        let w = parse_write(&words("--device d --yes-erase d U.img --kexec-file")).unwrap();
        assert_eq!(w.data, Data::KeptIfMpfree);
        assert_eq!(w.asked.route, AskedRoute::KexecFile { loadpin_off: false });
    }

    /// What `write` stops on before it opens anything.
    #[test]
    fn parse_write_refuses_what_write_refuses() {
        use super::parse_write;
        let refused = |s: &str| parse_write(&words(s)).expect_err(s).to_string();
        let base = "U.img --device d --yes-erase d";
        assert!(refused("U.img --device d --yes-erase e").contains("same disk"));
        assert!(refused("U.img --device d").contains("--yes-erase is needed"));
        assert!(refused(&format!("{base} --fresh-data --keep-data")).contains("choose one"));
        assert!(refused(&format!("{base} --new-backup --no-backup")).contains("opposite"));
        assert!(refused(&format!("{base} --akai-kits --no-akai-kits")).contains("opposite"));
        assert!(refused(&format!("{base} --loadpin-off")).contains("goes with --kexec-file"));
        assert!(
            refused(&format!("{base} --kexec-file --chain --live-dtb L"))
                .contains("--chain goes with")
        );
        assert!(
            refused(&format!("{base} --kexec-file --loadpin-off --chain"))
                .contains("--live-dtb FILE")
        );
        assert!(
            refused(&format!("{base} --keep-backup")).contains("--keep-backup is not understood")
        );
        assert!(refused(&format!("{base} V.img")).contains("V.img is not understood"));
        assert!(refused("--device d --yes-erase d").contains("the update file is needed"));
        assert!(refused(&format!("{base} --ssh-key")).contains("--ssh-key needs a value"));
    }
}
