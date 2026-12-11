//! MPFree Installer (the crate keeps its first name, the USB creator): a
//! small window that makes an MPFree boot stick for the MPC One (Gen 1) from
//! the owner's own Akai update file, on Linux, macOS and Windows. No
//! terminal, and no Akai files shipped. It never connects to the network
//! itself: Get it from Akai and the newer-version link open the browser.
//!
//! The window itself never writes a disk. For each step that does (making
//! the stick, switching it to remove MPFree) or reads one (copying the
//! backup off), it runs itself as the command line (`--cli`,
//! [`mpfree_stick::cli`]) with the rights to do so: pkexec on Linux, the
//! administrator password on macOS, an administrator prompt on Windows.
//! The command line writes its progress to a status file the window reads.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod embedded;

use eframe::egui::{self, RichText};
use mpfree_stick::disks::{self, DiskInfo};
use mpfree_stick::update::{Supported, Update};
use mpfree_stick::{ssh, Msg, CREATOR};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const MANUAL: &str =
    "https://github.com/jferments/mpfree/blob/main/docs/user/src/getting-started/installing.md";
/// The newest release: where a newer installer is, if there is one.
const RELEASES: &str = "https://github.com/jferments/mpfree/releases/latest";
/// Akai's download page for MPC firmware, where the MPC One's USB update
/// (a .img file) is (Akai's update walkthrough links it, 30 Nov 2026).
const AKAI: &str = "https://www.akaipro.com/downloads-and-support/downloads/firmware/mpc/";
/// The window's name, on its title bar, the Dock, the taskbar.
const NAME: &str = "MPFree Installer";
/// The app's icon (packaging/icon.py draws it).
const ICON: &[u8] = include_bytes!("../packaging/mpfree-installer.png");
/// MPFree's own type, as on the MPC's screen (rust/mpfree-ui/fonts: Inter,
/// Latin subsets, SIL Open Font License, which the files carry in their
/// name tables): Regular for text, SemiBold for titles and buttons.
const INTER: &[u8] = include_bytes!("../../mpfree-ui/fonts/Inter-Regular-Latin.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../../mpfree-ui/fonts/Inter-SemiBold-Latin.ttf");

/// Text in Inter SemiBold (egui's own "strong" only brightens the colour).
trait Bold {
    fn bold(self) -> Self;
}

impl Bold for RichText {
    fn bold(self) -> Self {
        self.family(egui::FontFamily::Name("bold".into()))
    }
}

/// What the done page says the first start does, from the two boxes.
fn first_start_text(no_backup: bool, no_akai_kits: bool) -> &'static str {
    match (no_backup, no_akai_kits) {
        (false, false) => {
            "MPFree backs up your MPC and copies in Akai's kits. This takes 20 to 30 minutes, once."
        }
        (false, true) => "MPFree backs up your MPC. This takes 10 to 20 minutes, once.",
        (true, false) => "MPFree copies in Akai's kits. This takes about 10 minutes, once.",
        (true, true) => "MPFree is ready to play about a minute after the MPC restarts.",
    }
}

/// What to do on the MPC with a stick it has not started MPFree from yet.
/// Short on purpose: the manual's Installing page has every detail.
const NEW_STICK_STEPS: [&str; 5] = [
    "Eject the stick and turn the MPC on without it.",
    "Turn on the developer panel: MENU > Preferences > Enhancements.",
    "Turn on developer mode: hold SHIFT, press MENU, choose Developer and switch it on.",
    "Put the stick in the MPC. When it asks to run autorun.sh, tap Yes. (If it doesn't ask within a minute, restart the MPC with the stick in.)",
    "The MPC turns developer mode off again and restarts into MPFree.",
];
const MIN_STICK: u64 = mpfree_stick::stick::MIN_STICK;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--cli") {
        std::process::exit(mpfree_stick::cli::main(args[1..].to_vec()));
    }
    // A release build carries MPFree's programs for the MPC inside itself
    // (build.rs): they are put in a private temporary folder for as long as
    // the window is open, and each step that makes a stick reads them there.
    let unpacked = if std::env::var_os("MPFREE_STICK_PROGRAMS").is_none() {
        embedded::unpack(embedded::EMBEDDED, &std::env::temp_dir()).unwrap_or_else(|e| {
            eprintln!("MPFree's programs for the MPC could not be unpacked: {e}");
            None
        })
    } else {
        None
    };
    let programs = unpacked
        .as_ref()
        .map(|u| u.dir.clone())
        .or_else(mpfree_stick::cli::default_programs);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(NAME)
        // Matches the .desktop file's name, so Linux desktops show its icon.
        .with_app_id("mpfree-installer")
        .with_inner_size([720.0, 860.0])
        .with_min_inner_size([540.0, 600.0]);
    // Debug builds' previews: tall enough for a screenshot of a whole page.
    #[cfg(debug_assertions)]
    if std::env::var_os("MPFREE_CREATOR_PREVIEW").is_some() {
        viewport = viewport.with_inner_size([720.0, 1340.0]);
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(ICON) {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        NAME,
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(Creator::new(programs)))
        }),
    )
    // `unpacked` is dropped here, removing the temporary folder.
}

/// How many finished eMMC backups (`mpc-one-emmc-<UTC>`, not a `.part`
/// copy in progress) a folder on this computer holds.
fn local_backups(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    name.starts_with("mpc-one-emmc-") && !name.ends_with(".part")
                })
                .count()
        })
        .unwrap_or(0)
}

/// A stick's name and size, as the list shows it.
fn stick_name(d: &DiskInfo) -> String {
    let name = if d.name.trim().is_empty() {
        "USB stick"
    } else {
        d.name.trim()
    };
    format!("{name}, {:.0} GB", d.bytes as f64 / 1e9)
}

/// One short line that tells a stick apart: the names of the drives on it
/// and the USB port it is in (the question before erasing has it all).
fn stick_details(d: &DiskInfo) -> String {
    let drives: Vec<&str> = d
        .drives
        .iter()
        .map(|v| v.label.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let mut s = if drives.is_empty() {
        "No drive this computer can read".to_string()
    } else {
        format!("Shows as {}", drives.join(", "))
    };
    if !d.place.is_empty() {
        s.push_str(&format!(" · {}", d.place));
    }
    s
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// What the window knows about the update file without unpacking it.
struct UpdateCheck {
    path: PathBuf,
    build: String,
    supported: Option<&'static Supported>,
    problem: Option<String>,
}

fn check_update(path: &Path) -> UpdateCheck {
    let mut c = UpdateCheck {
        path: path.to_path_buf(),
        build: String::new(),
        supported: None,
        problem: None,
    };
    match Update::open(path) {
        Ok(u) => {
            c.build = u.build.clone();
            c.supported = u.supported();
            if !u.for_mpc_one() {
                c.problem = Some("This update is not for the MPC One.".into());
            } else if let Err(e) = u.rootfs() {
                c.problem = Some(format!("This update can't be used: {e}"));
            }
        }
        Err(e) => {
            c.problem = Some(format!(
                "This isn't Akai's update for a USB stick ({e}). On Akai's download page, choose the USB update, a .img file."
            ))
        }
    }
    c
}

/// Of the update files found (newest first), the newest supported one, else
/// the newest at all.
fn best_update(found: &[PathBuf]) -> Option<UpdateCheck> {
    let checks: Vec<UpdateCheck> = found.iter().map(|p| check_update(p)).collect();
    let pick = checks
        .iter()
        .position(|c| c.supported.is_some() && c.problem.is_none())
        .or(if checks.is_empty() { None } else { Some(0) })?;
    checks.into_iter().nth(pick)
}

/// Akai update files in the usual places (newest first): a quick look at
/// the first bytes of each likely file.
fn find_updates() -> Vec<PathBuf> {
    let h = home();
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let look = |dir: &Path, depth: u32, found: &mut Vec<(std::time::SystemTime, PathBuf)>| {
        let mut stack = vec![(dir.to_path_buf(), depth)];
        while let Some((d, depth)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in rd.flatten() {
                let Ok(md) = e.metadata() else { continue };
                let p = e.path();
                if md.is_dir() {
                    let hidden = e.file_name().to_string_lossy().starts_with('.');
                    if depth > 0 && !hidden {
                        stack.push((p, depth - 1));
                    }
                } else if md.is_file() && (100 << 20..4 << 30).contains(&md.len()) {
                    let mut head = [0u8; 4];
                    let ok = std::fs::File::open(&p)
                        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
                        .is_ok();
                    if ok && &head == b"AZ01" {
                        found.push((md.modified().unwrap_or(std::time::UNIX_EPOCH), p));
                    }
                }
            }
        }
    };
    for (d, depth) in [("Downloads", 3), ("Desktop", 2), ("Documents", 2), ("", 0)] {
        look(&h.join(d), depth, &mut found);
    }
    found.sort();
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().rev().map(|(_, p)| p).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Make,
    Done,
    Backup,
    Remove,
}

#[derive(Clone, Copy, PartialEq)]
enum JobKind {
    Make,
    Backup,
    RemoveMode,
    InstallMode,
}

/// A command running with the rights to use the stick.
struct Job {
    kind: JobKind,
    child: Child,
    status: PathBuf,
    read: usize,
    progress: f32,
    line: String,
    log: Vec<String>,
    /// What the command printed (where it can be read: Linux), for the
    /// reason when the status file says nothing.
    printed: Arc<Mutex<Vec<String>>>,
}

/// Keeps the last lines a command prints, read on threads so that a full
/// pipe never stops it.
fn collect_output(child: &mut Child) -> Arc<Mutex<Vec<String>>> {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let readers: Vec<Box<dyn std::io::Read + Send>> = [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        child
            .stderr
            .take()
            .map(|e| Box::new(e) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    for r in readers {
        let lines = Arc::clone(&lines);
        std::thread::spawn(move || {
            use std::io::BufRead;
            for l in std::io::BufReader::new(r).lines().map_while(Result::ok) {
                let mut v = lines.lock().unwrap_or_else(|p| p.into_inner());
                v.push(l);
                if v.len() > 200 {
                    v.remove(0);
                }
            }
        });
    }
    lines
}

/// Why a command that left no `done` or `error` line ended: from what it
/// printed, else from its exit code (pkexec: 126 when the password prompt
/// was cancelled or failed, 127 when it is not allowed).
fn why_it_ended(code: Option<i32>, printed: &[String]) -> String {
    if let Some(l) = printed.iter().rev().find(|l| l.starts_with("error ")) {
        return l[6..].to_string();
    }
    match code {
        Some(126) => "The administrator password was not accepted, or the prompt was closed. Try again.".into(),
        Some(127) => "This computer did not allow the installer to use the stick (pkexec refused). Check that you are an administrator on this computer.".into(),
        _ => {
            let last = printed
                .iter()
                .rev()
                .find(|l| !l.trim().is_empty())
                .map(|l| format!(": {l}"))
                .unwrap_or_default();
            format!(
                "It stopped without saying why (exit code {}){last}.",
                code.map_or("none".into(), |c| c.to_string())
            )
        }
    }
}

impl Job {
    /// New lines from the status file; Some(result) once the command ended.
    fn poll(&mut self) -> Option<Result<String, String>> {
        if let Ok(text) = std::fs::read_to_string(&self.status) {
            if text.len() > self.read {
                let new = &text[self.read..];
                let complete = new.rfind('\n').map_or(0, |i| i + 1);
                for l in new[..complete].lines() {
                    self.log.push(l.to_string());
                    if let Some(Msg::Progress(f, t)) = Msg::parse(l) {
                        self.progress = f;
                        self.line = t;
                    }
                }
                self.read += complete;
            }
        }
        let ended = self.child.try_wait();
        match ended {
            Ok(None) => None,
            Ok(Some(_)) | Err(_) => {
                let code = ended.ok().flatten().and_then(|s| s.code());
                // Let the readers take the last lines.
                std::thread::sleep(Duration::from_millis(100));
                let _ = std::fs::read_to_string(&self.status).map(|t| {
                    for l in t[self.read.min(t.len())..].lines() {
                        self.log.push(l.to_string());
                    }
                });
                let _ = std::fs::remove_file(&self.status);
                let last = self
                    .log
                    .iter()
                    .rev()
                    .find(|l| l.starts_with("done ") || l.starts_with("error "));
                Some(match last {
                    Some(l) if l.starts_with("done ") => Ok(l[5..].to_string()),
                    Some(l) => Err(l[6..].to_string()),
                    None => {
                        let printed = self.printed.lock().unwrap_or_else(|p| p.into_inner());
                        Err(why_it_ended(code, &printed))
                    }
                })
            }
        }
    }
}

/// Runs this program as the command line with the rights to use disks.
fn run_privileged(args: &[String]) -> std::io::Result<Child> {
    let exe = std::env::current_exe()?;
    let mut full = vec!["--cli".to_string()];
    full.extend(args.iter().cloned());
    privileged(&exe, &full)
}

#[cfg(target_os = "linux")]
fn privileged(exe: &Path, args: &[String]) -> std::io::Result<Child> {
    // An AppImage runs from a FUSE mount that only its user can read, root
    // included; its runtime names the AppImage file itself in $APPIMAGE, and
    // root runs that instead (it mounts its own copy).
    let appimage = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file());
    let exe = appimage.as_deref().unwrap_or(exe);
    let root = std::fs::read_to_string("/proc/self/status")
        .map(|s| {
            s.lines()
                .any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(1) == Some("0"))
        })
        .unwrap_or(false);
    if root {
        Command::new(exe)
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
    } else {
        Command::new("pkexec")
            .arg(exe)
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| {
                std::io::Error::new(
                    e.kind(),
                    format!("pkexec: {e} (start the installer with sudo instead)"),
                )
            })
    }
}

#[cfg(target_os = "macos")]
fn privileged(exe: &Path, args: &[String]) -> std::io::Result<Child> {
    let sh = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut cmd = sh(&exe.display().to_string());
    for a in args {
        cmd.push(' ');
        cmd.push_str(&sh(a));
    }
    cmd.push_str(" > /dev/null 2>&1");
    let script = format!(
        "do shell script \"{}\" with prompt \"MPFree Installer needs your password to use the USB stick.\" with administrator privileges",
        cmd.replace('\\', "\\\\").replace('"', "\\\"")
    );
    Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .spawn()
}

#[cfg(windows)]
fn privileged(exe: &Path, args: &[String]) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;
    // Start-Process joins its arguments with spaces: each is quoted for the
    // program's own command line, then for PowerShell.
    let ps = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let list: Vec<String> = args
        .iter()
        .map(|a| ps(&format!("\"{}\"", a.trim_end_matches('\\'))))
        .collect();
    let script = format!(
        "Start-Process -FilePath {} -ArgumentList @({}) -Verb RunAs -WindowStyle Hidden -Wait",
        ps(&exe.display().to_string()),
        list.join(",")
    );
    // Windows PowerShell from the system folder: a program named powershell
    // next to the creator (in Downloads, say) is never the one run.
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Command::new(Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000) // no console window
        .spawn()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn privileged(_exe: &Path, _args: &[String]) -> std::io::Result<Child> {
    Err(std::io::Error::other("this system is not supported"))
}

#[derive(Default)]
struct Prefs {
    ssh: bool,
    ssh_key: String,
    any_update: bool,
    fresh_data: bool,
    /// Back the MPC up again at the first start (`--new-backup`), when
    /// updating a stick that keeps its partition 4.
    new_backup: bool,
    /// A new stick's first start makes no backup (`--no-backup`): its box
    /// is ticked by default.
    no_backup: bool,
    /// A new stick's first start brings in none of Akai's kits and samples
    /// (`--no-akai-kits`): its box is ticked by default.
    no_akai_kits: bool,
    /// An update brings in Akai's kits and samples if they were left out
    /// (`--akai-kits`).
    akai_again: bool,
    /// How the MPC's startup hook starts the stick (developer option).
    route: Route,
    /// With the chain: the MPC's running tree (`--live-dtb`).
    live_dtb: String,
}

/// The startup hook's routes into the stick, as `mpfree-stick` takes them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Route {
    #[default]
    SoftReboot,
    KexecFile,
    LoadpinOff,
    Chain,
}

impl Route {
    const ALL: [(Route, &'static str, &'static str); 4] = [
        (Route::SoftReboot, "Soft-reboot (the normal way)", "The MPC restarts into the stick's system. The only way MPFree supports."),
        (Route::KexecFile, "Akai's kernel by kexec-file (untested)", "Akai's kernel with the stick as its root; soft-reboots if refused (--kexec-file)."),
        (Route::LoadpinOff, "Akai's kernel, LoadPin off (untested)", "As above, with loadpin.enforce=0 (--kexec-file --loadpin-off)."),
        (Route::Chain, "Chain to the stick's own kernel (untested)", "As above, then the stick's own kernel and a device tree made for this MPC (--chain). One try per power-on."),
    ];

    fn flags(self) -> &'static [&'static str] {
        match self {
            Route::SoftReboot => &[],
            Route::KexecFile => &["--kexec-file"],
            Route::LoadpinOff => &["--kexec-file", "--loadpin-off"],
            Route::Chain => &["--kexec-file", "--loadpin-off", "--chain"],
        }
    }
}

/// Whether `path` holds a device tree, for the Preferences panel.
fn check_live_dtb(path: &str) -> Result<String, String> {
    if path.trim().is_empty() {
        return Err("Type where live.dtb is".into());
    }
    let p = Path::new(path.trim());
    let mut head = [0u8; 4];
    std::fs::File::open(p)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .map_err(|e| e.to_string())?;
    if head != [0xd0, 0x0d, 0xfe, 0xed] {
        return Err("Not a device tree".into());
    }
    Ok(
        match std::fs::read_to_string(p.with_file_name("release.txt")) {
            Ok(r) => format!("A device tree, read on an MPC running {}", r.trim()),
            Err(_) => {
                "A device tree (no release.txt beside it to say which release it was read on)"
                    .into()
            }
        },
    )
}

struct Creator {
    page: Page,
    update_text: String,
    update: Option<UpdateCheck>,
    others: Vec<PathBuf>,
    disks: Vec<DiskInfo>,
    disks_error: Option<String>,
    disks_rx: Option<mpsc::Receiver<std::io::Result<Vec<DiskInfo>>>>,
    disks_at: Instant,
    chosen: Option<String>,
    confirm: bool,
    understood: bool,
    job: Option<Job>,
    outcome: Option<(JobKind, Result<String, String>)>,
    last_log: Vec<String>,
    /// The Advanced section starts open (debug previews only).
    advanced_open: bool,
    /// The app's icon, for the header.
    icon: Option<egui::TextureHandle>,
    prefs: Prefs,
    key_note: Option<String>,
    backup_to: String,
    programs: Option<PathBuf>,
    jobs_started: u32,
    /// Debug builds' previews: a made-up stick that the disk list keeps.
    preview_disks: bool,
    /// Update files found on the last look (in the background, every few
    /// seconds until a good one is found), so a download shows up by itself.
    updates_rx: Option<mpsc::Receiver<Vec<PathBuf>>>,
    updates_at: Instant,
    /// Someone is typing where the update file is: a look doesn't replace it.
    typing: bool,
    /// Sticks the system shows a drive named MPFREE on, whose update the
    /// stick itself refused: not MPFree's, so they are erased only with the tick.
    not_mpfree: Vec<String>,
}

impl Creator {
    fn new(programs: Option<PathBuf>) -> Creator {
        let found = find_updates();
        let mut c = Creator {
            page: Page::Make,
            update_text: String::new(),
            update: None,
            others: Vec::new(),
            disks: Vec::new(),
            disks_error: None,
            disks_rx: None,
            disks_at: Instant::now() - Duration::from_secs(60),
            chosen: None,
            confirm: false,
            understood: false,
            job: None,
            outcome: None,
            last_log: Vec::new(),
            preview_disks: false,
            advanced_open: false,
            icon: None,
            prefs: Prefs::default(),
            key_note: None,
            backup_to: home().join("MPFree backups").display().to_string(),
            programs,
            jobs_started: 0,
            updates_rx: None,
            updates_at: Instant::now(),
            typing: false,
            not_mpfree: Vec::new(),
        };
        if let Some((p, _)) = ssh::default_public_key(&home()) {
            c.prefs.ssh_key = p.display().to_string();
        }
        if let Some(u) = best_update(&found) {
            c.update_text = u.path.display().to_string();
            c.update = Some(u);
        }
        c.others = found;
        // Debug builds only: open on another page, for screenshots of the layout.
        #[cfg(debug_assertions)]
        if let Ok(page) = std::env::var("MPFREE_CREATOR_PREVIEW") {
            c.page = match page.as_str() {
                "done" | "done-update" => Page::Done,
                "backup" => Page::Backup,
                "remove" => Page::Remove,
                _ => Page::Make,
            };
            if page == "done-update" {
                c.last_log = vec![format!("note {}", mpfree_stick::stick::KEPT_NOTE)];
            }
            if page == "advanced" {
                c.advanced_open = true;
            }
            // Screenshots show a good update file and a stick, made up.
            if page.starts_with("new") || page == "advanced" || page == "update" {
                let s = &mpfree_stick::update::SUPPORTED[0];
                c.update = Some(UpdateCheck {
                    path: home().join("Downloads").join("MPC-3.10.1-Gen1-update.img"),
                    build: s.build.into(),
                    supported: Some(s),
                    problem: None,
                });
            }
            if page.starts_with("new") || page == "advanced" {
                c.disks = vec![DiskInfo {
                    id: "/dev/sdz".into(),
                    name: "SanDisk Ultra".into(),
                    bytes: 30_752_000_000,
                    sector: 512,
                    mounted: Vec::new(),
                    mpfree: false,
                    drives: vec![disks::Drive {
                        label: "MY STICK".into(),
                        at: "/media/jay/MY STICK".into(),
                        used: Some((2_100_000_000, 30_700_000_000)),
                    }],
                    place: "USB port 3-1".into(),
                }];
                c.chosen = Some("/dev/sdz".into());
                c.preview_disks = true;
                c.confirm = page == "new-confirm";
            }
            if page == "update" {
                c.disks = vec![DiskInfo {
                    id: "/dev/sdz".into(),
                    name: "PNY USB 3.2.1 FD".into(),
                    bytes: 62_026_416_128,
                    sector: 512,
                    mounted: Vec::new(),
                    mpfree: true,
                    drives: vec![disks::Drive {
                        label: "MPFREE".into(),
                        at: "/media/jay/MPFREE".into(),
                        used: Some((1_200_000, 133_000_000)),
                    }],
                    place: "USB port 2-1".into(),
                }];
                c.chosen = Some("/dev/sdz".into());
                c.preview_disks = true;
            }
        }
        c
    }

    /// The stick picked in step 2, as the disk list last saw it.
    fn chosen_disk(&self) -> Option<&DiskInfo> {
        self.disks
            .iter()
            .find(|d| Some(&d.id) == self.chosen.as_ref())
    }

    /// Whether `d` looks like an MPFree stick (so step 3 offers to update
    /// it, keeping its data, with no erase tick), unless an update of it was
    /// refused because it isn't one.
    fn is_mpfree(&self, d: &DiskInfo) -> bool {
        d.mpfree && !self.not_mpfree.contains(&d.id)
    }

    /// Whether the update file in step 1 is one to make a stick from.
    fn update_good(&self) -> bool {
        self.update
            .as_ref()
            .is_some_and(|u| u.problem.is_none() && u.supported.is_some())
    }

    /// Until step 1 has a good update file, looks in Downloads (and the
    /// other usual places) again every few seconds, in the background, so a
    /// download from Akai's page shows up by itself once it finishes.
    fn refresh_updates(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.updates_rx {
            if let Ok(found) = rx.try_recv() {
                self.updates_rx = None;
                if found != self.others {
                    let best = best_update(&found);
                    self.others = found;
                    if !self.typing && !self.update_good() {
                        if let Some(u) = best.filter(|u| u.problem.is_none()) {
                            self.update_text = u.path.display().to_string();
                            self.update = Some(u);
                        }
                    }
                }
            }
        }
        if self.updates_rx.is_none()
            && self.job.is_none()
            && !self.update_good()
            && self.updates_at.elapsed() > Duration::from_secs(3)
        {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(find_updates());
                ctx.request_repaint();
            });
            self.updates_rx = Some(rx);
            self.updates_at = Instant::now();
        }
    }

    /// The update file to use: a file, or a folder holding it (typed or
    /// dropped), where the supported MPC One update is picked.
    fn set_update(&mut self, p: PathBuf) {
        if p.is_dir() {
            match mpfree_stick::update::find_in_dir(&p, self.prefs.any_update) {
                Ok(found) => return self.set_update(found),
                Err(e) => {
                    self.update_text = p.display().to_string();
                    self.update = Some(UpdateCheck {
                        path: p,
                        build: String::new(),
                        supported: None,
                        problem: Some(format!("{e}.")),
                    });
                    return;
                }
            }
        }
        self.update_text = p.display().to_string();
        self.update = Some(check_update(&p));
    }

    fn refresh_disks(&mut self, ctx: &egui::Context) {
        if self.preview_disks {
            return;
        }
        if let Some(rx) = &self.disks_rx {
            if let Ok(r) = rx.try_recv() {
                match r {
                    Ok(d) => {
                        self.disks = d;
                        self.disks_error = None;
                    }
                    Err(e) => self.disks_error = Some(e.to_string()),
                }
                self.disks_rx = None;
                if let Some(id) = &self.chosen {
                    if !self.disks.iter().any(|d| &d.id == id) {
                        self.chosen = None;
                    }
                }
                // A stick taken out and put back is looked at afresh.
                let disks = &self.disks;
                self.not_mpfree
                    .retain(|id| disks.iter().any(|d| &d.id == id));
            }
        }
        if self.disks_rx.is_none()
            && self.job.is_none()
            && self.disks_at.elapsed() > Duration::from_secs(3)
        {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(disks::list());
                ctx.request_repaint();
            });
            self.disks_rx = Some(rx);
            self.disks_at = Instant::now();
        }
    }

    fn start(&mut self, kind: JobKind, mut args: Vec<String>) {
        self.jobs_started += 1;
        let status = std::env::temp_dir().join(format!(
            "mpfree-creator-{}-{}.status",
            std::process::id(),
            self.jobs_started
        ));
        if let Err(e) = std::fs::write(&status, b"") {
            self.outcome = Some((kind, Err(format!("{}: {e}", status.display()))));
            return;
        }
        let mut full = vec!["--status".to_string(), status.display().to_string()];
        full.append(&mut args);
        match run_privileged(&full) {
            Ok(mut child) => {
                let printed = collect_output(&mut child);
                self.outcome = None;
                self.job = Some(Job {
                    kind,
                    child,
                    status,
                    read: 0,
                    progress: 0.0,
                    line: "Waiting for permission to use the stick".into(),
                    log: Vec::new(),
                    printed,
                });
            }
            Err(e) => self.outcome = Some((kind, Err(e.to_string()))),
        }
    }

    fn make(&mut self) {
        let (Some(u), Some(id)) = (&self.update, &self.chosen) else {
            return;
        };
        let mut args = vec![
            "write".to_string(),
            u.path.display().to_string(),
            "--device".into(),
            id.clone(),
            "--yes-erase".into(),
            id.clone(),
        ];
        if let Some(p) = &self.programs {
            args.extend(["--programs".into(), p.display().to_string()]);
        }
        if self.prefs.ssh {
            args.extend(["--ssh-key".into(), self.prefs.ssh_key.clone()]);
        }
        if self.prefs.any_update {
            args.push("--any-update".into());
        }
        args.extend(self.prefs.route.flags().iter().map(|f| f.to_string()));
        if self.prefs.route == Route::Chain {
            args.extend(["--live-dtb".into(), self.prefs.live_dtb.trim().to_string()]);
        }
        if self.prefs.fresh_data {
            args.push("--fresh-data".into());
        } else if self.chosen_disk().is_some_and(|d| self.is_mpfree(d)) {
            // "Keep my backup, settings and files": stop rather than erase a
            // partition 4 this version can't keep, or a stick that isn't MPFree's.
            args.push("--keep-data".into());
            if self.prefs.new_backup {
                args.push("--new-backup".into());
            }
            if self.prefs.akai_again {
                args.push("--akai-kits".into());
            }
        }
        if self.new_data() {
            if self.prefs.no_backup {
                args.push("--no-backup".into());
            }
            if self.prefs.no_akai_kits {
                args.push("--no-akai-kits".into());
            }
        }
        self.start(JobKind::Make, args);
    }

    /// Whether the stick gets a new partition 4, so a first start that asks
    /// what to bring in: a new stick, or one erased and started over.
    fn new_data(&self) -> bool {
        self.prefs.fresh_data || !self.chosen_disk().is_some_and(|d| self.is_mpfree(d))
    }

    /// The first start's two boxes, ticked unless the musician leaves one out.
    fn first_start_boxes(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(RichText::new("When the MPC first starts MPFree:").bold());
        let mut backup = !self.prefs.no_backup;
        if ui
            .checkbox(&mut backup, "Back up my MPC (10 to 20 minutes)")
            .on_hover_text("A full copy of your MPC as it is now, about 8 GB on the stick, so you can always go back. You can make one later in MPFree's Prefs.")
            .changed()
        {
            self.prefs.no_backup = !backup;
        }
        let mut akai = !self.prefs.no_akai_kits;
        if ui
            .checkbox(&mut akai, "Copy in Akai's drum kits and samples (about 10 minutes)")
            .on_hover_text("The sounds that came with your MPC, ready in MPFree. You can copy them in later in MPFree's Prefs.")
            .changed()
        {
            self.prefs.no_akai_kits = !akai;
        }
        ui.label(
            RichText::new("Both are recommended. You can do either later.")
                .small()
                .color(look::DIM),
        );
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        if self.icon.is_none() {
            if let Ok(i) = eframe::icon_data::from_png_bytes(ICON) {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [i.width as usize, i.height as usize],
                    &i.rgba,
                );
                self.icon = Some(ui.ctx().load_texture(
                    "icon",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if let Some(icon) = &self.icon {
                ui.add(egui::Image::new((icon.id(), egui::vec2(44.0, 44.0))).corner_radius(10));
                ui.add_space(4.0);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(RichText::new("MP").size(24.0).bold().color(look::TEXT));
                    ui.label(RichText::new("Free").size(24.0).bold().color(look::ACCENT));
                    ui.label(RichText::new(" Installer").size(24.0).color(look::TEXT));
                });
                ui.label(
                    RichText::new("Makes an MPFree USB stick for the original MPC One.")
                        .color(look::DIM),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.hyperlink_to("Help", MANUAL);
                // No check of its own: the installer makes no network
                // connection. The link opens the newest release in the browser.
                ui.hyperlink_to("Newer version?", RELEASES)
                    .on_hover_text(format!(
                        "You have {CREATOR}. The newest is on MPFree's releases page."
                    ));
            });
        });
        ui.add_space(16.0);
        let idle = self.job.is_none();
        // The pages, as one segmented control.
        egui::Frame::new()
            .fill(look::FIELD)
            .stroke(egui::Stroke::new(1.0, look::OUTLINE))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let make = matches!(self.page, Page::Make | Page::Done);
                    if tab(ui, idle, make, "Make a stick") {
                        self.page = Page::Make;
                    }
                    if tab(ui, idle, self.page == Page::Backup, "Copy the backup") {
                        self.page = Page::Backup;
                        self.outcome = None;
                    }
                    if tab(
                        ui,
                        idle,
                        self.page == Page::Remove,
                        "Take MPFree off my MPC",
                    ) {
                        self.page = Page::Remove;
                        self.outcome = None;
                    }
                });
            });
        ui.add_space(16.0);
    }

    fn disk_picker(&mut self, ui: &mut egui::Ui) {
        if let Some(e) = &self.disks_error {
            status(ui, Tone::Bad, &format!("Couldn't look for USB sticks: {e}"));
        }
        // A card reader with no card, or a keyboard's built-in drive, shows
        // up as a USB disk with nothing in it: leave it out.
        let disks: Vec<DiskInfo> = self.disks.iter().filter(|d| d.bytes > 0).cloned().collect();
        if disks.is_empty() {
            ui.label(RichText::new("Plug in a USB stick. It shows up here.").color(look::DIM));
        }
        for d in disks {
            let small = d.bytes < MIN_STICK;
            let picked = self.chosen.as_ref() == Some(&d.id);
            let mut details = stick_details(&d);
            if small {
                details = format!("Too small: MPFree needs 16 GB or more. {details}");
            }
            if stick_tile(ui, picked, !small, &stick_name(&d), &details).clicked() {
                self.chosen = Some(d.id.clone());
            }
        }
    }

    fn progress(&mut self, ui: &mut egui::Ui) {
        if let Some(job) = &self.job {
            ui.add_space(10.0);
            egui::Frame::new()
                .fill(look::RAISED)
                .corner_radius(10)
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&job.line).bold());
                    ui.add_space(4.0);
                    ui.add(
                        egui::ProgressBar::new(job.progress)
                            .show_percentage()
                            .fill(look::ACCENT)
                            .animate(true),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Keep the stick in until this is done.").color(look::DIM),
                    );
                    egui::CollapsingHeader::new(RichText::new("Details").color(look::DIM)).show(
                        ui,
                        |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(160.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    for l in &job.log {
                                        ui.monospace(l);
                                    }
                                });
                        },
                    );
                });
        }
    }

    fn outcome_line(&self, ui: &mut egui::Ui, kind: JobKind) {
        if let Some((k, r)) = &self.outcome {
            if *k == kind {
                ui.add_space(8.0);
                match r {
                    Ok(t) => {
                        let said = match kind {
                            JobKind::RemoveMode => "Done: this is now a removal stick. Go on with step 2.".to_string(),
                            JobKind::InstallMode => "Done: this stick starts MPFree again, with your settings and files.".to_string(),
                            _ => format!("Done: {t}."),
                        };
                        status(ui, Tone::Good, &said)
                    }
                    Err(e) => status(ui, Tone::Bad, &format!("That didn't work: {e}")),
                }
            }
        }
    }

    fn make_page(&mut self, ui: &mut egui::Ui) {
        if self.programs.is_none() {
            banner(
                ui,
                Tone::Bad,
                "This copy of the installer is incomplete. Download it again.",
            );
            ui.add_space(10.0);
        }
        self.backup_reminder(ui);
        let mut update_ok = false;
        card(ui, |ui| {
            let found = self.update_good();
            step_head(ui, 1, "Get Akai's update file", found);
            match &self.update {
                Some(u) if u.problem.is_none() && u.supported.is_some() => {
                    status(ui, Tone::Good, "Found Akai's 3.10.1 update.");
                    let file = u.path.file_name().map_or_else(
                        || u.path.display().to_string(),
                        |f| f.to_string_lossy().into_owned(),
                    );
                    ui.label(RichText::new(file).small().color(look::DIM))
                        .on_hover_text(format!("{}\nAkai build {}", u.path.display(), u.build));
                    update_ok = true;
                }
                Some(u) if u.problem.is_none() && self.prefs.any_update => {
                    status(
                        ui,
                        Tone::Warn,
                        &format!(
                            "Akai build {}: not supported. Used anyway (Advanced).",
                            u.build
                        ),
                    );
                    update_ok = true;
                }
                Some(u) if u.problem.is_none() => {
                    status(
                        ui,
                        Tone::Bad,
                        "This is the wrong version. MPFree needs Akai's 3.10.1 update.",
                    );
                    ui.label(
                        RichText::new(u.path.display().to_string())
                            .small()
                            .color(look::DIM),
                    );
                }
                Some(u) => {
                    status(ui, Tone::Bad, u.problem.as_deref().unwrap_or_default());
                    ui.label(
                        RichText::new(u.path.display().to_string())
                            .small()
                            .color(look::DIM),
                    );
                }
                None => {
                    ui.label("Download the MPC One's 3.10.1 USB update from Akai. It shows up here when it's done.");
                }
            }
            if !found {
                ui.add_space(4.0);
                if ui.button("Get it from Akai").clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(AKAI));
                }
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new("Your MPC needs to be on 3.10.1 too.")
                    .small()
                    .color(look::DIM),
            );
            // Where the file is, typed or picked from the ones found: closed
            // while a good file is found, so most people never see it.
            egui::CollapsingHeader::new(RichText::new("Use a different file").color(look::DIM))
                .id_salt("other-file")
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Drop the file on this window, or type where it is.")
                            .small()
                            .color(look::DIM),
                    );
                    ui.horizontal(|ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut self.update_text)
                                .hint_text("The update file, or its folder")
                                .desired_width(ui.available_width() - 110.0),
                        );
                        self.typing = r.has_focus();
                        if r.lost_focus() && !self.update_text.trim().is_empty() {
                            let p = PathBuf::from(self.update_text.trim());
                            self.set_update(p);
                        }
                        if ui.button("Look again").clicked() {
                            self.others = find_updates();
                            if let Some(u) = best_update(&self.others) {
                                self.update_text = u.path.display().to_string();
                                self.update = Some(u);
                            }
                        }
                    });
                    for p in self.others.clone() {
                        let picked = self.update.as_ref().is_some_and(|u| u.path == p);
                        if ui
                            .selectable_label(picked, p.display().to_string())
                            .clicked()
                        {
                            self.set_update(p);
                        }
                    }
                });
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            step_head(ui, 2, "Pick your USB stick", self.chosen.is_some());
            ui.label("16 GB or bigger. 32 GB is best.");
            ui.add_space(6.0);
            self.disk_picker(ui);
        });
        ui.add_space(12.0);
        let has_mpfree = self.chosen_disk().is_some_and(|d| self.is_mpfree(d));
        card(ui, |ui| {
            if has_mpfree {
                step_head(ui, 3, "Update MPFree", false);
                ui.label("This stick already has MPFree.");
                ui.add_space(6.0);
                ui.radio_value(
                    &mut self.prefs.fresh_data,
                    false,
                    RichText::new("Update and keep my stuff").bold(),
                );
                ui.indent("keep", |ui| {
                    ui.label(RichText::new("Your projects, settings and backup stay on the stick.").color(look::DIM));
                    if !self.prefs.fresh_data {
                        ui.checkbox(&mut self.prefs.new_backup, "Also make a new backup of my MPC")
                            .on_hover_text("At the next start: 10 to 20 minutes, about 8 GB. The old backup stays.");
                        ui.checkbox(&mut self.prefs.akai_again, "Also copy in Akai's kits")
                            .on_hover_text("Only if they were left out before: about 10 minutes at the next start.");
                    }
                });
                ui.add_space(4.0);
                ui.radio_value(
                    &mut self.prefs.fresh_data,
                    true,
                    RichText::new("Erase it and start fresh").bold(),
                );
                ui.indent("fresh", |ui| {
                    ui.label(
                        RichText::new("Everything on the stick is deleted, its backup too.")
                            .color(look::DIM),
                    );
                });
                if self.prefs.fresh_data {
                    self.first_start_boxes(ui);
                }
            } else {
                step_head(ui, 3, "Make the stick", false);
                ui.label("This erases the stick. It takes about 5 minutes and asks for your computer's password.");
                self.first_start_boxes(ui);
            }
            for line in self.advanced_in_use() {
                ui.label(RichText::new(line).color(look::WARN));
            }
            ui.add_space(8.0);
            let ready = update_ok
                && self.chosen.is_some()
                && self.job.is_none()
                && self.programs.is_some()
                && (!self.prefs.ssh || !self.prefs.ssh_key.is_empty())
                && (self.prefs.route != Route::Chain
                    || check_live_dtb(&self.prefs.live_dtb).is_ok());
            let go = if has_mpfree && !self.prefs.fresh_data {
                "Update MPFree"
            } else {
                "Make the stick"
            };
            // Why the button can't be pressed yet, beside it.
            let wait = if !update_ok {
                Some("Get Akai's update file first.")
            } else if self.chosen.is_none() {
                Some("Pick a stick first.")
            } else {
                None
            };
            ui.horizontal(|ui| {
                if primary(ui, ready, go).clicked() {
                    self.confirm = true;
                    self.understood = false;
                }
                if let Some(w) = wait {
                    ui.label(RichText::new(w).color(look::DIM));
                }
            });
            self.progress(ui);
            self.outcome_line(ui, JobKind::Make);
        });
        ui.add_space(12.0);
        self.advanced(ui);
    }

    /// One warning line for each Advanced setting changed from its default,
    /// shown above the button that makes the stick.
    fn advanced_in_use(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.prefs.route != Route::SoftReboot {
            let name = Route::ALL
                .iter()
                .find(|r| r.0 == self.prefs.route)
                .map_or("", |r| r.1);
            lines.push(format!(
                "Advanced: the MPC starts it with {name} (untested)."
            ));
        }
        if self.prefs.ssh {
            lines.push("Advanced: developer SSH is on.".into());
        }
        if self.prefs.any_update {
            lines.push("Advanced: any Akai update is taken (unsupported).".into());
        }
        lines
    }

    /// Settings for MPFree's developers, closed by default under Advanced,
    /// with a warning: how the MPC starts the stick (the boot routes other
    /// than the soft-reboot are untested), developer SSH, any Akai update,
    /// and erasing the data of a stick the window doesn't recognise.
    fn advanced(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(RichText::new("Advanced").color(look::DIM))
            .id_salt("advanced")
            .default_open(self.advanced_open)
            .show(ui, |ui| {
                card(ui, |ui| {
                    banner(
                        ui,
                        Tone::Warn,
                        "Dangerous and untested. These are for MPFree's developers: a wrong setting can stop the stick from starting. Leave them as they are.",
                    );
                    ui.add_space(10.0);
                    ui.label(RichText::new("How the MPC starts the stick").bold());
                    for (route, name, what) in Route::ALL {
                        ui.radio_value(&mut self.prefs.route, route, name);
                        ui.indent(name, |ui| {
                            ui.label(RichText::new(what).small().color(look::DIM));
                        });
                    }
                    if self.prefs.route == Route::Chain {
                        ui.indent("live-dtb", |ui| {
                            ui.horizontal(|ui| {
                                ui.label("The MPC's running tree:");
                                ui.text_edit_singleline(&mut self.prefs.live_dtb);
                            });
                            match check_live_dtb(&self.prefs.live_dtb) {
                                Ok(t) => status(ui, Tone::Good, &t),
                                Err(e) => status(ui, Tone::Bad, &e),
                            }
                            ui.label(RichText::new("live.dtb from collect-over-ssh.sh --kexec-preflight, read on the MPC's installed system.").small().color(look::DIM));
                        });
                    }
                    ui.add_space(10.0);
                    option(ui, &mut self.prefs.ssh, "Developer SSH", "Root login over Ethernet on port 2222, with your SSH key only.");
                    if self.prefs.ssh {
                        ui.indent("ssh-key", |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Your public key file:");
                                ui.text_edit_singleline(&mut self.prefs.ssh_key);
                            });
                            let check = std::fs::read_to_string(self.prefs.ssh_key.trim())
                                .map_err(|e| e.to_string())
                                .and_then(|t| ssh::check_public_keys(&t).map_err(|e| e.to_string()));
                            match check {
                                Ok(_) => status(ui, Tone::Good, "A public key"),
                                Err(e) => status(ui, Tone::Bad, &e),
                            }
                            if ui.button("Make a key for me").clicked() {
                                self.key_note = Some(match ssh::make_user_key(&home().join(".ssh"), "mpfree_ed25519") {
                                    Ok((k, p)) => {
                                        self.prefs.ssh_key = p.display().to_string();
                                        format!("Made {} (keep it private) and {}.", k.display(), p.display())
                                    }
                                    Err(e) => e.to_string(),
                                });
                            }
                            if let Some(n) = &self.key_note {
                                ui.label(n);
                            }
                        });
                    }
                    ui.add_space(6.0);
                    option(ui, &mut self.prefs.any_update, "Take any Akai update (unsupported)", "For trying a new Akai version. The stick may not start.");
                    ui.add_space(6.0);
                    option(ui, &mut self.prefs.fresh_data, "Erase MPFree's data on the stick too", "For a stick the installer doesn't recognise as MPFree's. Step 3 asks this itself when it does.");
                });
            });
    }

    fn done_page(&mut self, ui: &mut egui::Ui) {
        // A remake that kept partition 4 says so in its log: the MPC already
        // has the start-up helper and the backup, so the steps are shorter.
        let kept = self
            .last_log
            .iter()
            .any(|l| l.contains(mpfree_stick::stick::KEPT_NOTE));
        let new_stick_steps = |ui: &mut egui::Ui| {
            for (n, step) in NEW_STICK_STEPS.iter().enumerate() {
                numbered(ui, n + 1, step);
            }
        };
        card(ui, |ui| {
            ui.horizontal(|ui| {
                sign(ui, Tone::Good, 26.0);
                ui.label(
                    RichText::new(if kept {
                        "MPFree is updated"
                    } else {
                        "The stick is ready"
                    })
                    .size(22.0)
                    .bold()
                    .color(look::GOOD),
                );
            });
            ui.add_space(4.0);
            if kept {
                ui.label("Eject the stick, put it in the MPC and turn the MPC on. MPFree starts with your projects and settings.");
                ui.add_space(6.0);
                egui::CollapsingHeader::new(
                    RichText::new("Akai's software started instead?").color(look::DIM),
                )
                .id_salt("new-stick-steps")
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "An Akai update can remove MPFree's start-up helper. Add it again:",
                        )
                        .color(look::DIM),
                    );
                    new_stick_steps(ui);
                });
            } else {
                ui.label("Now, on your MPC (once):");
                ui.add_space(6.0);
                new_stick_steps(ui);
            }
        });
        if !kept {
            ui.add_space(12.0);
            card(ui, |ui| {
                ui.label(RichText::new("The first start").size(17.0).bold());
                ui.add_space(4.0);
                ui.label(first_start_text(
                    self.prefs.no_backup,
                    self.prefs.no_akai_kits,
                ));
                if !(self.prefs.no_backup && self.prefs.no_akai_kits) {
                    ui.label(
                        "Keep the stick in and the MPC on. The screen shows how long is left.",
                    );
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "After that: stick in, MPFree starts. Stick out, Akai's software starts.",
                    )
                    .color(look::DIM),
                );
            });
        }
        if let Some(l) = self
            .last_log
            .iter()
            .find(|l| l.contains("developer SSH on"))
        {
            ui.add_space(12.0);
            card(ui, |ui| {
                ui.label(
                    RichText::new(l.trim_start_matches("note "))
                        .bold()
                        .color(look::WARN),
                );
                ui.label("Connect with: ssh -i (your key) -p 2222 root@(the MPC's address), and check the host key matches.");
            });
        }
        ui.add_space(12.0);
        ui.label(if kept {
            "Tip: keep a copy of your MPC's backup on this computer too (Copy the backup, above)."
        } else {
            "Afterwards, copy your MPC's backup to this computer to keep it safe (Copy the backup, above)."
        });
        ui.hyperlink_to("Every step in detail: the user manual", MANUAL);
        ui.add_space(10.0);
        if ui.button("Make another stick").clicked() {
            self.page = Page::Make;
            self.outcome = None;
        }
    }

    fn backup_page(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(
                RichText::new("Copy your MPC's backup to this computer")
                    .size(19.0)
                    .bold(),
            );
            ui.add_space(4.0);
            ui.label("MPFree backs up your MPC onto the stick at its first start. Keep a copy here too, in case anything goes wrong.");
            ui.label(RichText::new("Nothing on the stick changes.").color(look::DIM));
            ui.add_space(10.0);
            ui.label(RichText::new("The stick").bold());
            self.disk_picker(ui);
            ui.add_space(8.0);
            ui.label(RichText::new("Copy it into").bold());
            ui.add(
                egui::TextEdit::singleline(&mut self.backup_to).desired_width(ui.available_width()),
            );
            ui.add_space(10.0);
            let ready =
                self.chosen.is_some() && self.job.is_none() && !self.backup_to.trim().is_empty();
            if primary(ui, ready, "Copy the backup").clicked() {
                self.copy_backup();
            }
            self.progress(ui);
            self.outcome_line(ui, JobKind::Backup);
        });
    }

    /// Copies the newest backup off the chosen stick into the backup folder.
    fn copy_backup(&mut self) {
        let to = self.backup_to.trim().to_string();
        let _ = std::fs::create_dir_all(&to);
        let id = self.chosen.clone().unwrap_or_default();
        self.start(
            JobKind::Backup,
            vec![
                "copy-backup".into(),
                "--device".into(),
                id,
                "--to".into(),
                to,
            ],
        );
    }

    /// When an MPFree stick is in and this computer has no copy of a backup
    /// yet, a card on the first page offers to copy it, so the musician
    /// doesn't have to remember the Copy the backup tab. Whether the stick
    /// holds a backup can only be read with administrator rights, so the
    /// card says "if"; the copy itself says when there is none yet.
    fn backup_reminder(&mut self, ui: &mut egui::Ui) {
        if self.job.is_some() || local_backups(Path::new(self.backup_to.trim())) > 0 {
            return;
        }
        let Some(stick) = self
            .chosen_disk()
            .filter(|d| self.is_mpfree(d))
            .or_else(|| self.disks.iter().find(|d| self.is_mpfree(d)))
            .map(|d| d.id.clone())
        else {
            return;
        };
        let mut copy = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                sign(ui, Tone::Warn, 18.0);
                ui.label(
                    RichText::new("Copy your MPC's backup to this computer?")
                        .size(17.0)
                        .bold(),
                );
            });
            ui.add_space(4.0);
            ui.label("If this stick has started MPFree, it holds a backup of your MPC. Keep a second copy here, just in case.");
            ui.add_space(8.0);
            copy = primary(ui, true, "Copy it now").clicked();
        });
        ui.add_space(12.0);
        if copy {
            self.chosen = Some(stick);
            self.page = Page::Backup;
            self.outcome = None;
            self.copy_backup();
        }
    }

    fn remove_page(&mut self, ui: &mut egui::Ui) {
        let ready = self.chosen.is_some() && self.job.is_none();
        card(ui, |ui| {
            ui.label(RichText::new("Take MPFree off your MPC").size(19.0).bold());
            ui.add_space(4.0);
            ui.label("MPFree adds one small start-up helper to your MPC. This takes it off again, with the same stick.");
            ui.add_space(10.0);
            step_head(ui, 1, "Make this stick a removal stick", false);
            ui.label("Your projects, settings and backup on it are kept.");
            ui.add_space(6.0);
            self.disk_picker(ui);
            ui.add_space(8.0);
            if primary(ui, ready, "Make it a removal stick").clicked() {
                let id = self.chosen.clone().unwrap_or_default();
                self.start(
                    JobKind::RemoveMode,
                    vec!["setup-mode".into(), "--device".into(), id, "remove".into()],
                );
            }
            if self
                .job
                .as_ref()
                .is_some_and(|j| j.kind == JobKind::RemoveMode)
            {
                self.progress(ui);
            }
            self.outcome_line(ui, JobKind::RemoveMode);
            ui.add_space(14.0);
            step_head(ui, 2, "Put it in the MPC and turn it on", false);
            ui.label("Akai's software starts.");
            ui.add_space(14.0);
            step_head(ui, 3, "Turn on developer mode and tap Yes", false);
            ui.label("Hold SHIFT, press MENU, choose Developer and switch it on. When the MPC asks to run autorun.sh, tap Yes.");
            ui.add_space(8.0);
            status(
                ui,
                Tone::Good,
                "The MPC restarts into Akai's software, back as Akai made it.",
            );
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(RichText::new("Changed your mind?").size(17.0).bold());
            ui.add_space(4.0);
            ui.label("Make it an MPFree stick again, with your projects and settings. If you already took the helper off, add it again as you did the first time.");
            ui.add_space(8.0);
            if ui
                .add_enabled(ready, egui::Button::new("Make it an MPFree stick again"))
                .clicked()
            {
                let id = self.chosen.clone().unwrap_or_default();
                self.start(
                    JobKind::InstallMode,
                    vec!["setup-mode".into(), "--device".into(), id, "install".into()],
                );
            }
            if self
                .job
                .as_ref()
                .is_some_and(|j| j.kind == JobKind::InstallMode)
            {
                self.progress(ui);
            }
            self.outcome_line(ui, JobKind::InstallMode);
            if self.chosen.is_none() {
                ui.label(RichText::new("Pick the stick in step 1 first.").color(look::DIM));
            }
        });
    }

    fn confirm_window(&mut self, ctx: &egui::Context) {
        if !self.confirm {
            return;
        }
        let disk = self.chosen_disk();
        let name = disk.map(|d| d.describe()).unwrap_or_default();
        let details = disk.map(|d| d.details()).unwrap_or_default();
        let has_mpfree = disk.is_some_and(|d| self.is_mpfree(d));
        let keep = has_mpfree && !self.prefs.fresh_data;
        let mut go = false;
        let r = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_max_width(440.0);
            let title = if keep {
                "Update MPFree on this stick?"
            } else {
                "Erase this stick?"
            };
            ui.label(RichText::new(title).size(20.0).bold());
            ui.add_space(6.0);
            ui.label(RichText::new(&name).bold().color(look::ACCENT));
            for line in &details {
                ui.label(RichText::new(line).color(look::DIM));
            }
            ui.add_space(6.0);
            if keep {
                ui.label("Your projects, settings and backup stay.");
                if self.prefs.new_backup {
                    ui.label(RichText::new("The next start makes a new backup of your MPC.").color(look::DIM));
                }
                if self.prefs.akai_again {
                    ui.label(RichText::new("The next start copies in Akai's kits, if they were left out.").color(look::DIM));
                }
            } else {
                ui.label(if has_mpfree {
                    "Everything on it is deleted, the backup of your MPC too."
                } else {
                    "Everything on it is deleted."
                });
                if !has_mpfree && !self.prefs.fresh_data {
                    ui.label(RichText::new("(If it turns out to be an MPFree stick, your MPFree projects and backup on it are kept.)").color(look::DIM));
                }
                ui.label(RichText::new("Not sure it's the right stick? Unplug the others.").color(look::DIM));
            }
            if self.prefs.route != Route::SoftReboot {
                ui.label(RichText::new(format!("Advanced: the MPC starts it with {} (untested).", self.prefs.route.flags().join(" "))).color(look::WARN));
            }
            ui.add_space(8.0);
            if !keep {
                ui.checkbox(&mut self.understood, "Yes, erase this stick");
                ui.add_space(8.0);
            }
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    self.confirm = false;
                }
                let (ok, label) = if keep {
                    (true, "Update MPFree")
                } else {
                    (self.understood, "Erase and make the stick")
                };
                if primary(ui, ok, label).clicked() {
                    go = true;
                }
            });
        });
        if r.should_close() {
            self.confirm = false;
        }
        if go {
            self.confirm = false;
            self.make();
        }
    }
}

/// MPFree's own colours (the pad player's default theme, mpfree-ui's `Theme::dark`).
mod look {
    use eframe::egui::Color32;
    pub const BG: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x12);
    pub const SURFACE: Color32 = Color32::from_rgb(0x15, 0x19, 0x22);
    pub const RAISED: Color32 = Color32::from_rgb(0x22, 0x28, 0x38);
    pub const HOVER: Color32 = Color32::from_rgb(0x2C, 0x34, 0x48);
    pub const PRESSED: Color32 = Color32::from_rgb(0x36, 0x40, 0x58);
    pub const OUTLINE: Color32 = Color32::from_rgb(0x2B, 0x32, 0x45);
    pub const FIELD: Color32 = Color32::from_rgb(0x0F, 0x12, 0x19);
    pub const TEXT: Color32 = Color32::from_rgb(0xE9, 0xEC, 0xF2);
    pub const DIM: Color32 = Color32::from_rgb(0x98, 0xA1, 0xB3);
    pub const FAINT: Color32 = Color32::from_rgb(0x5F, 0x68, 0x7B);
    pub const ACCENT: Color32 = Color32::from_rgb(0x6E, 0xA8, 0xFE);
    pub const GOOD: Color32 = Color32::from_rgb(0x3D, 0xDC, 0x97);
    pub const WARN: Color32 = Color32::from_rgb(0xFF, 0xC1, 0x45);
    pub const BAD: Color32 = Color32::from_rgb(0xFF, 0x5C, 0x5C);
}

/// The window's look: MPFree's colours, larger type, more room between things.
fn style(ctx: &egui::Context) {
    use egui::{FontFamily, FontId, Stroke, TextStyle};
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert("inter".into(), Arc::new(egui::FontData::from_static(INTER)));
    fonts.font_data.insert(
        "inter-semibold".into(),
        Arc::new(egui::FontData::from_static(INTER_SEMIBOLD)),
    );
    // egui's own fonts stay behind Inter, for any sign Inter lacks.
    let mut normal = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut bold = normal.clone();
    normal.insert(0, "inter".into());
    bold.insert(0, "inter-semibold".into());
    fonts.families.insert(FontFamily::Proportional, normal);
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(24.0, FontFamily::Name("bold".into())),
            ),
            (TextStyle::Body, FontId::proportional(14.5)),
            (
                TextStyle::Button,
                FontId::new(14.5, FontFamily::Name("bold".into())),
            ),
            (TextStyle::Small, FontId::proportional(12.5)),
            (TextStyle::Monospace, FontId::monospace(12.5)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(10.0, 7.0);
        s.spacing.button_padding = egui::vec2(14.0, 6.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.indent = 26.0;
        s.spacing.icon_width = 18.0;
        s.spacing.icon_width_inner = 10.0;
        let v = &mut s.visuals;
        v.dark_mode = true;
        v.indent_has_left_vline = false;
        v.panel_fill = look::BG;
        v.window_fill = look::SURFACE;
        v.window_stroke = Stroke::new(1.0, look::OUTLINE);
        v.window_corner_radius = 12.into();
        v.extreme_bg_color = look::FIELD;
        v.faint_bg_color = look::SURFACE;
        v.hyperlink_color = look::ACCENT;
        v.warn_fg_color = look::WARN;
        v.error_fg_color = look::BAD;
        v.selection.bg_fill = look::ACCENT.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, look::ACCENT);
        let w = &mut v.widgets;
        w.noninteractive.fg_stroke = Stroke::new(1.0, look::TEXT);
        w.noninteractive.bg_stroke = Stroke::new(1.0, look::OUTLINE);
        for (wv, fill) in [
            (&mut w.inactive, look::RAISED),
            (&mut w.hovered, look::HOVER),
            (&mut w.active, look::PRESSED),
            (&mut w.open, look::HOVER),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.corner_radius = 8.into();
            wv.fg_stroke = Stroke::new(1.0, look::TEXT);
        }
        w.hovered.bg_stroke = Stroke::new(1.0, look::ACCENT.gamma_multiply(0.6));
    });
}

#[derive(Clone, Copy)]
enum Tone {
    Good,
    Warn,
    Bad,
}

/// A panel holding one thing to do.
fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(look::SURFACE)
        .stroke(egui::Stroke::new(1.0, look::OUTLINE))
        .corner_radius(14)
        .inner_margin(egui::Margin::same(20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A tick, a cross or an exclamation mark in a circle of `size` points, drawn
/// (the window's fonts have no such signs).
fn sign(ui: &mut egui::Ui, tone: Tone, size: f32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let (c, k) = (r.center(), size / 16.0);
    let colour = match tone {
        Tone::Good => look::GOOD,
        Tone::Warn => look::WARN,
        Tone::Bad => look::BAD,
    };
    let p = ui.painter();
    p.circle_filled(c, size / 2.0, colour);
    let ink = egui::Stroke::new(1.8 * k, look::BG);
    let at = |x: f32, y: f32| c + egui::vec2(x * k, y * k);
    match tone {
        Tone::Good => {
            p.line_segment([at(-4.0, 0.0), at(-1.2, 3.0)], ink);
            p.line_segment([at(-1.2, 3.0), at(4.2, -3.2)], ink);
        }
        Tone::Bad => {
            p.line_segment([at(-3.2, -3.2), at(3.2, 3.2)], ink);
            p.line_segment([at(-3.2, 3.2), at(3.2, -3.2)], ink);
        }
        Tone::Warn => {
            p.line_segment([at(0.0, -4.0), at(0.0, 1.2)], ink);
            p.circle_filled(at(0.0, 4.0), 1.1 * k, look::BG);
        }
    }
}

/// A step's number in a circle (a tick once it is done) and its title.
fn step_head(ui: &mut egui::Ui, n: usize, title: &str, done: bool) {
    ui.horizontal(|ui| {
        if done {
            sign(ui, Tone::Good, 28.0);
        } else {
            badge(ui, n, 28.0, look::ACCENT, look::BG);
        }
        ui.label(RichText::new(title).size(18.0).bold());
    });
    ui.add_space(2.0);
}

/// A number in a circle of `size` points, in `fill`.
fn badge(ui: &mut egui::Ui, n: usize, size: f32, fill: egui::Color32, ink: egui::Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), size / 2.0, fill);
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        n.to_string(),
        egui::FontId::new(
            (size * 0.55).max(13.0),
            egui::FontFamily::Name("bold".into()),
        ),
        ink,
    );
}

/// A numbered line in a list of steps.
fn numbered(ui: &mut egui::Ui, n: usize, text: &str) {
    ui.horizontal_top(|ui| {
        badge(ui, n, 24.0, look::RAISED, look::ACCENT);
        ui.add_space(2.0);
        ui.add(egui::Label::new(text).wrap());
    });
    ui.add_space(6.0);
}

/// A stick in the list: a panel to click, outlined while it is the one picked.
fn stick_tile(
    ui: &mut egui::Ui,
    picked: bool,
    enabled: bool,
    name: &str,
    details: &str,
) -> egui::Response {
    let (fill, edge) = if picked {
        (look::ACCENT.gamma_multiply(0.12), look::ACCENT)
    } else {
        (look::FIELD, look::OUTLINE)
    };
    let inner = egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(if picked { 1.5 } else { 1.0 }, edge))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // The radio's ring, drawn: filled while picked.
                let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                let ring = if enabled { look::DIM } else { look::FAINT };
                ui.painter().circle_stroke(
                    r.center(),
                    8.0,
                    egui::Stroke::new(1.5, if picked { look::ACCENT } else { ring }),
                );
                if picked {
                    ui.painter().circle_filled(r.center(), 4.5, look::ACCENT);
                }
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let ink = if enabled { look::TEXT } else { look::FAINT };
                    ui.label(RichText::new(name).bold().color(ink));
                    ui.label(RichText::new(details).small().color(if enabled {
                        look::DIM
                    } else {
                        look::FAINT
                    }));
                });
            });
        });
    let r = inner.response.interact(if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    });
    if enabled && r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r
}

/// A message in a tinted panel of its tone, for what must not be missed.
fn banner(ui: &mut egui::Ui, tone: Tone, text: &str) {
    let colour = match tone {
        Tone::Good => look::GOOD,
        Tone::Warn => look::WARN,
        Tone::Bad => look::BAD,
    };
    egui::Frame::new()
        .fill(colour.gamma_multiply(0.10))
        .stroke(egui::Stroke::new(1.0, colour.gamma_multiply(0.55)))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            status(ui, tone, text);
        });
}

/// A result or a problem, in its colour, with its sign in front.
fn status(ui: &mut egui::Ui, tone: Tone, text: &str) {
    let colour = match tone {
        Tone::Good => look::GOOD,
        Tone::Warn => look::WARN,
        Tone::Bad => look::BAD,
    };
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.add_space(1.0);
            sign(ui, tone, 17.0);
        });
        ui.add(egui::Label::new(RichText::new(text).color(colour)).wrap());
    });
}

/// The one main button of a page.
fn primary(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let (fill, ink) = if enabled {
        (look::ACCENT, look::BG)
    } else {
        (look::RAISED, look::FAINT)
    };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).bold().size(16.0).color(ink))
            .fill(fill)
            .min_size(egui::vec2(210.0, 42.0)),
    )
}

/// A tab along the top: the page it opens, lit when it is the one showing.
fn tab(ui: &mut egui::Ui, enabled: bool, selected: bool, text: &str) -> bool {
    let (fill, ink) = if selected {
        (look::RAISED, look::TEXT)
    } else {
        (egui::Color32::TRANSPARENT, look::DIM)
    };
    let b = egui::Button::new(RichText::new(text).color(ink).bold())
        .fill(fill)
        .stroke(egui::Stroke::new(
            1.0,
            if selected {
                look::OUTLINE
            } else {
                egui::Color32::TRANSPARENT
            },
        ))
        .min_size(egui::vec2(0.0, 32.0));
    ui.add_enabled(enabled, b).clicked()
}

/// A checkbox with a line under it saying what it does.
fn option(ui: &mut egui::Ui, on: &mut bool, name: &str, what: &str) {
    ui.checkbox(on, RichText::new(name).bold());
    ui.indent(name, |ui| {
        ui.label(RichText::new(what).color(look::DIM));
    });
}

impl eframe::App for Creator {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.refresh_disks(&ctx);
        self.refresh_updates(&ctx);
        if let Some(job) = &mut self.job {
            if let Some(result) = job.poll() {
                let kind = job.kind;
                if kind == JobKind::Make && result.is_ok() {
                    self.page = Page::Done;
                }
                // An update refused because the stick isn't MPFree's: step 3
                // now offers to erase it, with the tick.
                if kind == JobKind::Make
                    && result
                        .as_ref()
                        .is_err_and(|e| e.contains(mpfree_stick::stick::NOT_AN_MPFREE_STICK))
                {
                    if let Some(id) = self.chosen.clone() {
                        self.not_mpfree.push(id);
                    }
                }
                self.outcome = Some((kind, result));
                self.last_log = std::mem::take(&mut job.log);
                self.job = None;
                self.disks_at = Instant::now() - Duration::from_secs(60);
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if let Some(p) = dropped.into_iter().next() {
            if self.job.is_none() {
                self.page = Page::Make;
                self.set_update(p);
            }
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(look::BG)
                    .inner_margin(egui::Margin::symmetric(0, 16)),
            )
            .show(ui, |ui| {
                // Fills the window, so the scroll bar sits at its right edge.
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        // One column, at most 600 points wide, in the middle of the window
                        // (clear of the scroll bar).
                        let w = (ui.available_width() - 64.0).clamp(300.0, 600.0);
                        let side = ((ui.available_width() - w) / 2.0).max(0.0);
                        ui.horizontal_top(|ui| {
                            ui.add_space(side);
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                self.header(ui);
                                match self.page {
                                    Page::Make => self.make_page(ui),
                                    Page::Done => self.done_page(ui),
                                    Page::Backup => self.backup_page(ui),
                                    Page::Remove => self.remove_page(ui),
                                }
                                ui.add_space(16.0);
                                ui.label(RichText::new(CREATOR).small().color(look::FAINT));
                            });
                        });
                    });
            });
        self.confirm_window(&ctx);
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::{local_backups, why_it_ended};

    #[test]
    fn counts_finished_backups_only() {
        let dir =
            std::env::temp_dir().join(format!("mpfree-creator-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(local_backups(&dir), 0);
        std::fs::create_dir_all(dir.join("mpc-one-emmc-20261116T014409Z.part")).unwrap();
        std::fs::create_dir_all(dir.join("something else")).unwrap();
        std::fs::write(dir.join("mpc-one-emmc-notes.txt"), b"").unwrap();
        assert_eq!(local_backups(&dir), 0);
        std::fs::create_dir_all(dir.join("mpc-one-emmc-20261116T014409Z")).unwrap();
        assert_eq!(local_backups(&dir), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn says_why_a_step_ended_without_a_result() {
        let printed = vec![
            "note writing".to_string(),
            "error the status file /tmp/x.status: Permission denied (os error 13)".to_string(),
        ];
        assert_eq!(
            why_it_ended(Some(1), &printed),
            "the status file /tmp/x.status: Permission denied (os error 13)"
        );
        assert!(
            why_it_ended(Some(126), &[]).starts_with("The administrator password was not accepted")
        );
        assert!(why_it_ended(Some(127), &[]).contains("pkexec refused"));
        assert_eq!(
            why_it_ended(Some(3), &["Segmentation fault".to_string()]),
            "It stopped without saying why (exit code 3): Segmentation fault."
        );
        assert_eq!(
            why_it_ended(None, &[]),
            "It stopped without saying why (exit code none)."
        );
    }
}
