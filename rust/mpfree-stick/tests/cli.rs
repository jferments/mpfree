//! The `mpfree-stick` program, as the creator's window runs it: each
//! command, its progress lines and status file, and its refusals.

mod common;
use common::*;
use std::path::Path;
use std::process::{Command, Output};

fn stick(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mpfree-stick"))
        .args(args)
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn programs_dir(dir: &Path) -> String {
    let d = dir.join("programs");
    std::fs::create_dir_all(&d).unwrap();
    let p = programs();
    std::fs::write(d.join("mpfree"), p.pad_player).unwrap();
    std::fs::write(d.join("mpfree-screen-log"), p.screen_log).unwrap();
    std::fs::write(d.join("mpfree-startup"), p.startup).unwrap();
    d.display().to_string()
}

/// Puts a log on the stick's log partition, as the MPC's systems would.
fn write_log(disk: &Path) {
    use mpfree_diskimage::ext2w::{self, Body, Data, Meta, Options, Size, Tree};
    use mpfree_diskimage::{gpt, Offset};
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(disk)
        .unwrap();
    let table = gpt::read(&f).unwrap();
    let (_, p) = table.by_name(mpfree_stick::stick::LOG_NAME).unwrap();
    let mut tree = Tree::new(Meta::new(0o755, 0, 0, 0));
    tree.mkdir_all("/boot", Meta::new(0o755, 0, 0, 0)).unwrap();
    tree.put(
        "/boot/hook.log",
        Body::File(Data::Bytes(
            b"eth0 address 0a:1b:2c:3d:4e:5f up\nusb 1-1: SerialNumber: AA0011\n".to_vec(),
        )),
        Meta::new(0o644, 0, 0, 0),
    )
    .unwrap();
    let opts = Options {
        label: "MPFREE-LOG".into(),
        uuid: [7; 16],
        time: 0,
        size: Size::Bytes(p.len_bytes()),
    };
    let w = Offset {
        inner: &f,
        start: p.start_bytes(),
        len: p.len_bytes(),
    };
    ext2w::write(&tree, &opts, &w).unwrap();
}

#[test]
fn makes_and_looks_after_a_stick() {
    let t = tmp("cli");
    let upd = update_file(&t.0).display().to_string();
    let work = t.0.display().to_string();
    let progs = programs_dir(&t.0);
    // check: refused without --any-update, since the test update is not 3.10.1.
    let o = stick(&["check", &upd, "--work", &work]);
    assert!(!o.status.success());
    assert!(
        text(&o)
            .contains("error this update (Akai build TEST-BUILD) is not one MPFree supports yet"),
        "{}",
        text(&o)
    );
    let o = stick(&["check", &upd, "--any-update", "--work", &work]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains(&format!("done the update is good: Akai build TEST-BUILD, kernel {RELEASE}, panel turned 270 degrees")));
    assert!(text(&o).contains("update file SHA-256: "), "{}", text(&o));
    // A folder: the MPC One update in it is found.
    let o = stick(&["check", &work, "--any-update", "--work", &work]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("akai-update.img"), "{}", text(&o));
    let o = stick(&["check", &work, "--work", &work]);
    assert!(!o.status.success(), "{}", text(&o));
    // write: the disk must be named twice.
    let disk = t.0.join("stick.img");
    std::fs::File::create(&disk)
        .unwrap()
        .set_len(16_000_000_000)
        .unwrap();
    let d = disk.display().to_string();
    let o = stick(&[
        "write",
        &upd,
        "--device",
        &d,
        "--yes-erase",
        "/dev/sdz",
        "--programs",
        &progs,
        "--any-update",
    ]);
    assert!(!o.status.success());
    assert!(text(&o).contains("--yes-erase must name the same disk as --device"));
    // write to "mpfree": the one USB disk holding an MPFree stick, found before anything is
    // unpacked (none here).
    let o = stick(&[
        "write",
        &upd,
        "--device",
        "mpfree",
        "--yes-erase",
        "mpfree",
        "--programs",
        &progs,
        "--any-update",
    ]);
    assert!(!o.status.success());
    assert!(
        text(&o).contains("error no MPFree stick found among the USB disks"),
        "{}",
        text(&o)
    );
    assert!(!text(&o).contains("programs for the MPC"), "{}", text(&o));
    // A disk that is neither a file nor a USB disk is never opened.
    let o = stick(&[
        "write",
        &upd,
        "--device",
        "/dev/null-disk",
        "--yes-erase",
        "/dev/null-disk",
        "--programs",
        &progs,
        "--any-update",
        "--work",
        &work,
    ]);
    assert!(!o.status.success());
    assert!(
        text(&o).contains("is not a USB disk this computer has now"),
        "{}",
        text(&o)
    );
    let status = t.0.join("status.txt");
    let s = status.display().to_string();
    let o = stick(&[
        "--status",
        &s,
        "write",
        &upd,
        "--device",
        &d,
        "--yes-erase",
        &d,
        "--programs",
        &progs,
        "--any-update",
        "--work",
        &work,
    ]);
    assert!(o.status.success(), "{}", text(&o));
    let lines = std::fs::read_to_string(&status).unwrap();
    assert!(lines.contains("progress 1.0000 Done\n"));
    assert!(lines
        .lines()
        .last()
        .unwrap()
        .starts_with("done the stick is ready"));
    assert!(lines.contains("note partition 4: mpfree-test-data at 1024 MiB"));
    for l in lines.lines() {
        assert!(
            mpfree_stick::Msg::parse(l).is_some(),
            "the window reads every line: {l}"
        );
    }
    // inspect, setup-mode, setup-log, copy-backup.
    let o = stick(&["inspect", "--device", &d]);
    let out = text(&o);
    assert!(
        out.contains("made: MPFree stick, made by MPFree Installer"),
        "{out}"
    );
    assert!(out.contains("setup mode: install"));
    assert!(
        out.contains("partition 4: new; MPFree makes its filesystem at the first start on the MPC")
    );
    let o = stick(&["setup-mode", "--device", &d, "remove"]);
    assert!(o.status.success(), "{}", text(&o));
    let out = text(&stick(&["inspect", "--device", &d]));
    assert!(out.contains("setup mode: remove"), "{out}");
    assert!(out.contains("partition 1: mpfree-test-root-off"), "{out}");
    assert!(out.contains("made: MPFree stick"), "{out}");
    assert!(text(&stick(&["setup-log", "--device", &d])).contains("no setup log yet"));
    let o = stick(&["setup-mode", "--device", &d, "install"]);
    assert!(o.status.success(), "{}", text(&o));
    let out = text(&stick(&["inspect", "--device", &d]));
    assert!(
        out.contains("setup mode: install") && out.contains("partition 1: mpfree-test-root "),
        "{out}"
    );
    let o = stick(&["copy-backup", "--device", &d, "--to", &work]);
    assert!(!o.status.success());
    // logs: an empty log partition, then one with a log the MPC wrote.
    let o = stick(&["logs", "--device", &d]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains("====="), "{}", text(&o));
    write_log(&disk);
    let o = stick(&["logs", "--device", &d]);
    let out = text(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("===== /boot/hook.log ("), "{out}");
    assert!(out.contains("eth0 address <MAC> up"), "{out}");
    assert!(out.contains("SerialNumber: <SERIAL>"), "{out}");
    assert!(
        !out.contains("0a:1b:2c:3d:4e:5f") && !out.contains("AA0011"),
        "{out}"
    );
    // build: an image file.
    let img = t.0.join("small.img").display().to_string();
    let o = stick(&[
        "build",
        &upd,
        "--out",
        &img,
        "--programs",
        &progs,
        "--any-update",
        "--work",
        &work,
    ]);
    assert!(o.status.success(), "{}", text(&o));
    // make-ssh-key, then a stick with developer SSH, developer tools and a record.
    let keys = t.0.join("keys").display().to_string();
    let tools_dir = t.0.join("dev-tools");
    std::fs::create_dir_all(tools_dir.join("fxprobe")).unwrap();
    std::fs::write(tools_dir.join("fxprobe/fxprobe.sh"), b"#!/bin/sh\n").unwrap();
    let tools = tools_dir.display().to_string();
    let rounds = t.0.join("mpfree-work").display().to_string();
    assert!(stick(&["make-ssh-key", &keys]).status.success());
    let o = stick(&[
        "write",
        &upd,
        "--device",
        &d,
        "--yes-erase",
        &d,
        "--programs",
        &progs,
        "--any-update",
        "--work",
        &work,
        "--ssh-key",
        &format!("{keys}/mpfree_ed25519.pub"),
        "--dev-tools",
        &tools,
        "--record",
        &rounds,
    ]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o)
        .contains("developer SSH on: root, key only, port 2222; the stick's host key is SHA256:"));
    let out = text(&stick(&["inspect", "--device", &d]));
    assert!(out.contains("developer SSH: on"), "{out}");
    assert!(
        out.contains("developer tools: 1 files under /mpfree-dev"),
        "{out}"
    );
    assert!(
        text(&o).contains("note   dev tool /mpfree-dev/fxprobe/fxprobe.sh  sha256 "),
        "{}",
        text(&o)
    );
    // The record, for the device round's tools.
    let rec: Vec<_> = std::fs::read_dir(&rounds)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(rec.len(), 1);
    let name = rec[0].file_name().unwrap().to_str().unwrap().to_string();
    assert!(
        name.starts_with("creator-stick-20") && name.ends_with('Z') && name.len() == 30,
        "{name}"
    );
    let report = std::fs::read_to_string(rec[0].join("report.txt")).unwrap();
    assert!(
        report.contains(&format!("\nits kernel release: {RELEASE}\n")),
        "{report}"
    );
    assert!(report.contains("\npartition 2 logs PARTUUID "), "{report}");
    assert!(report.contains("developer SSH: on (root, key only, port 2222); host key SHA256:"));
    assert!(report.contains("done the stick is ready"), "{report}");
    assert!(
        report.contains("dev tool /mpfree-dev/fxprobe/fxprobe.sh"),
        "{report}"
    );
    let known = std::fs::read_to_string(rec[0].join("known_hosts")).unwrap();
    assert!(
        known.starts_with("mpfree-kexec-test ssh-ed25519 AAAA"),
        "{known}"
    );
    assert_eq!(known.split_whitespace().count(), 3, "{known}");
    assert!(known.ends_with('\n'));
    // A private key given by mistake is refused before anything is written.
    let o = stick(&[
        "write",
        &upd,
        "--device",
        &d,
        "--yes-erase",
        &d,
        "--programs",
        &progs,
        "--any-update",
        "--work",
        &work,
        "--ssh-key",
        &format!("{keys}/mpfree_ed25519"),
    ]);
    assert!(text(&o).contains("that is a private key"), "{}", text(&o));
    // Programs that are not for the MPC are refused.
    std::fs::write(Path::new(&progs).join("mpfree"), b"#!/bin/sh\n").unwrap();
    let o = stick(&[
        "build",
        &upd,
        "--out",
        &format!("{img}2"),
        "--programs",
        &progs,
        "--any-update",
        "--work",
        &work,
    ]);
    assert!(
        text(&o).contains("is not a program for the MPC (32-bit ARM)"),
        "{}",
        text(&o)
    );
    // --keep-data (the window's "Keep my backup, settings and files"): a stick
    // whose partition 4 never started holds nothing, so it is written. (The
    // MPC's programs again first: the last check spoilt them.)
    programs_dir(&t.0);
    let keep_write = |extra: &[&str]| {
        let mut args = vec![
            "write",
            &upd,
            "--device",
            &d,
            "--yes-erase",
            &d,
            "--programs",
            &progs,
            "--any-update",
            "--work",
            &work,
        ];
        args.extend_from_slice(extra);
        stick(&args)
    };
    let o = keep_write(&["--keep-data", "--fresh-data"]);
    assert!(text(&o).contains("choose one"), "{}", text(&o));
    let o = keep_write(&["--keep-data"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("partition 4: new and empty"),
        "{}",
        text(&o)
    );
    // A filesystem there that this version can't keep (another label): nothing
    // is written, not even the partition table.
    let p4 = 1024u64 << 20;
    let plant = |label: &[u8]| {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = std::fs::OpenOptions::new().write(true).open(&disk).unwrap();
        let mut sb = [0u8; 1024];
        sb[56..58].copy_from_slice(&0xEF53u16.to_le_bytes());
        sb[120..120 + label.len()].copy_from_slice(label);
        f.seek(SeekFrom::Start(p4 + 1024)).unwrap();
        f.write_all(&sb).unwrap();
    };
    plant(b"SOMETHING-ELSE");
    let head = |len: usize| {
        use std::io::Read;
        let mut b = vec![0u8; len];
        std::fs::File::open(&disk)
            .unwrap()
            .read_exact(&mut b)
            .unwrap();
        b
    };
    let before = head(4 << 20);
    let o = keep_write(&["--keep-data"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("so nothing was written"), "{}", text(&o));
    assert_eq!(head(4 << 20), before);
    // MPFree's own data partition is kept.
    plant(b"MPFREE-DATA\0\0\0");
    let o = keep_write(&["--keep-data"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains(mpfree_stick::stick::KEPT_NOTE),
        "{}",
        text(&o)
    );
    // --keep-data on a stick that isn't MPFree's (the window guesses by a drive
    // named MPFREE on macOS and Windows): nothing is written, and the window
    // asks for the erase tick instead.
    let other = t.0.join("other.img");
    std::fs::File::create(&other)
        .unwrap()
        .set_len(16_000_000_000)
        .unwrap();
    let o_dev = other.display().to_string();
    let other_write = |extra: &[&str]| {
        let mut args = vec![
            "write",
            &upd,
            "--device",
            &o_dev,
            "--yes-erase",
            &o_dev,
            "--programs",
            &progs,
            "--any-update",
            "--work",
            &work,
        ];
        args.extend_from_slice(extra);
        stick(&args)
    };
    let o = other_write(&["--keep-data"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains(mpfree_stick::stick::NOT_AN_MPFREE_STICK),
        "{}",
        text(&o)
    );
    let mut first = vec![0u8; 4 << 20];
    std::io::Read::read_exact(&mut std::fs::File::open(&other).unwrap(), &mut first).unwrap();
    assert!(first.iter().all(|&b| b == 0), "nothing written");
    // The same stick with the erase tick (no --keep-data) is written.
    let o = other_write(&[]);
    assert!(o.status.success(), "{}", text(&o));
    // Now an MPFree stick never started: an update keeps it.
    let o = other_write(&["--keep-data"]);
    assert!(o.status.success(), "{}", text(&o));
    let _ = std::fs::remove_file(&other);
    assert!(text(&stick(&["help"])).contains("only been tested on the MPC One (Gen 1)"));
    assert!(!stick(&["frobnicate"]).status.success());
}

/// The window makes the status file, as the person using the computer, in
/// the temporary folder, and runs this as root (pkexec). Where
/// fs.protected_regular is on (Fedora's default), root may not open someone
/// else's file there with O_CREAT. Needs root and protected_regular on to
/// try; skipped otherwise.
#[cfg(unix)]
#[test]
fn writes_a_status_file_the_window_made_in_the_temporary_folder() {
    use std::os::unix::fs::PermissionsExt;
    let on = std::fs::read_to_string("/proc/sys/fs/protected_regular")
        .map(|v| v.trim() != "0")
        .unwrap_or(false);
    let t = tmp("status-owner");
    // A folder like /tmp: world-writable and sticky, owned by root.
    let shared = t.0.join("shared-tmp");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o1777)).unwrap();
    let status = shared.join("mpfree-creator-1-1.status");
    std::fs::write(&status, b"").unwrap();
    if !on || std::os::unix::fs::chown(&status, Some(4321), Some(4321)).is_err() {
        eprintln!("skipped: needs root and fs.protected_regular on");
        return;
    }
    let s = status.display().to_string();
    let o = stick(&[
        "--status",
        &s,
        "make-ssh-key",
        &t.0.join("keys").display().to_string(),
    ]);
    assert!(o.status.success(), "{}", text(&o));
    let lines = std::fs::read_to_string(&status).unwrap();
    assert!(lines.starts_with("done made "), "{lines}");
}

#[test]
fn the_developer_routes_from_the_command_line() {
    let t = tmp("cli-routes");
    let upd = update_file(&t.0).display().to_string();
    let work = t.0.display().to_string();
    let progs = programs_dir(&t.0);
    let pre = t.0.join("kexec-preflight-20261116T000000Z");
    std::fs::create_dir_all(&pre).unwrap();
    std::fs::write(pre.join("live.dtb"), example("live")).unwrap();
    let live = pre.join("live.dtb").display().to_string();
    let out = t.0.join("stick.img");
    let o_ = out.display().to_string();
    let build = |extra: &[&str]| {
        let _ = std::fs::remove_file(&out);
        let mut args = vec![
            "build",
            &upd,
            "--out",
            &o_,
            "--programs",
            &progs,
            "--any-update",
            "--work",
            &work,
        ];
        args.extend_from_slice(extra);
        stick(&args)
    };
    for (extra, why) in [
        (
            vec!["--loadpin-off"],
            "--loadpin-off goes with --kexec-file",
        ),
        (
            vec!["--kexec-file", "--chain", "--live-dtb", &live],
            "--chain goes with --kexec-file and --loadpin-off",
        ),
        (
            vec!["--kexec-file", "--loadpin-off", "--chain"],
            "--chain needs --live-dtb FILE",
        ),
        (
            vec!["--kexec-file", "--live-dtb", &live],
            "--live-dtb goes only with --chain",
        ),
    ] {
        let o = build(&extra);
        assert!(!o.status.success(), "{extra:?}");
        assert!(text(&o).contains(why), "{}", text(&o));
        assert!(!out.exists());
    }
    let chain = [
        "--kexec-file",
        "--loadpin-off",
        "--chain",
        "--live-dtb",
        &live,
    ];
    // A tree read on an MPC running another release is refused.
    std::fs::write(pre.join("release.txt"), "6.1.0-other\n").unwrap();
    let o = build(&chain);
    assert!(!o.status.success());
    assert!(
        text(&o).contains(&format!(
            "says the MPC ran 6.1.0-other, not the update's {RELEASE}"
        )),
        "{}",
        text(&o)
    );
    assert!(!out.exists());
    std::fs::write(pre.join("release.txt"), format!("{RELEASE}\n")).unwrap();
    let o = build(&chain);
    assert!(o.status.success(), "{}", text(&o));
    let said = text(&o);
    assert!(said.contains("was read on the MPC running"), "{said}");
    assert!(
        said.contains("route: --kexec-file --loadpin-off --chain (developer option)"),
        "{said}"
    );
    assert!(
        said.contains("Ethernet") || said.contains("ethernet-phy@1"),
        "{said}"
    );
    assert!(!said.contains("EXAMPLE-SERIAL"), "no values: {said}");
    let o = build(&["--kexec-file"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("route: --kexec-file (developer option)"));
    let o = build(&[]);
    assert!(text(&o).contains("route: soft-reboot"), "{}", text(&o));
}
