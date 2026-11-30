//! A whole stick written onto a disk image that the system has attached as
//! a disk, through the system's own disk code: the list, unmounting or
//! locking, the raw write and the read-back that a USB stick gets. CI's
//! installer-disks workflow attaches the image (a loop device on Linux,
//! `hdiutil attach -nomount` on macOS, a VHD through diskpart on Windows)
//! and runs this with the system's rights to write disks.
//!
//! Only in a build with the `disk-image-tests` feature, given the attached
//! disk in `MPFREE_STICK_TEST_DISK` and `MPFREE_STICK_TEST_DISK_IMAGES=1`;
//! without them it says so and does nothing. It writes only a disk the list
//! names "Disk image", never a USB stick.
#![cfg(feature = "disk-image-tests")]

mod common;
use common::*;
use mpfree_diskimage::{gpt, ReadAt, WriteAt};
use mpfree_stick::{disks, stick};
use std::process::{Command, Output};

fn stick_cli(args: &[&str]) -> Output {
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

/// What the test leaves in partition 4, past where the first start's mark
/// goes, to see that an update keeps it.
const KEPT: &[u8] = b"MPFree's saved data, kept by an update";

#[test]
fn writes_a_whole_stick_onto_an_attached_disk_image() {
    let Ok(dev) = std::env::var("MPFREE_STICK_TEST_DISK") else {
        eprintln!("MPFREE_STICK_TEST_DISK is not set: no disk image to write (CI's installer-disks workflow sets it)");
        return;
    };
    assert!(
        disks::test_images(),
        "MPFREE_STICK_TEST_DISK_IMAGES=1 is needed to list disk images"
    );
    // The list has it, as a disk image the system attached, big enough.
    let listed = disks::list().unwrap();
    for d in &listed {
        eprintln!("listed: {} / {}", d.describe(), d.details().join(" / "));
    }
    let d = listed
        .iter()
        .find(|d| d.id == dev)
        .unwrap_or_else(|| panic!("{dev} is not in the list of disks"));
    assert_eq!(d.name, "Disk image", "only a disk image is written here");
    assert_eq!(d.sector, 512);
    assert!(d.bytes >= stick::MIN_STICK, "{} bytes", d.bytes);

    let t = tmp("disk-image");
    let upd = update_file(&t.0).display().to_string();
    let work = t.0.display().to_string();
    let progs = t.0.join("programs");
    std::fs::create_dir_all(&progs).unwrap();
    let p = programs();
    std::fs::write(progs.join("mpfree"), p.pad_player).unwrap();
    std::fs::write(progs.join("mpfree-screen-log"), p.screen_log).unwrap();
    std::fs::write(progs.join("mpfree-startup"), p.startup).unwrap();
    let progs = progs.display().to_string();
    let write = |extra: &[&str]| {
        let mut args = vec![
            "write",
            &upd,
            "--device",
            &dev,
            "--yes-erase",
            &dev,
            "--programs",
            &progs,
            "--any-update",
            "--work",
            &work,
        ];
        args.extend_from_slice(extra);
        let o = stick_cli(&args);
        eprintln!("{}", text(&o));
        o
    };

    // 1. From a blank disk (its partition tables and where MPFree puts
    // partition 4 cleared, so a run again starts over): not MPFree's, so an
    // update of it writes nothing.
    {
        let disk = disks::open_write(&dev).unwrap();
        let zeros = vec![0u8; 2 << 20];
        for at in [0, 1 << 30, d.bytes - (2 << 20)] {
            disk.write_at(&zeros, at).unwrap();
        }
        disk.finish().unwrap();
    }
    let o = write(&["--keep-data"]);
    assert!(!o.status.success());
    assert!(text(&o).contains(stick::NOT_AN_MPFREE_STICK));

    // 2. The whole stick, as the window makes a new one, read back as written.
    let o = write(&[]);
    assert!(o.status.success(), "the first write failed");
    assert!(text(&o).contains("partition 4: new and empty"));
    let o = stick_cli(&["inspect", "--device", &dev]);
    eprintln!("{}", text(&o));
    assert!(o.status.success(), "inspect failed");
    assert!(text(&o).contains("made: MPFree stick, made by MPFree Installer"));

    // 3. Partition 4 as the stick's first start leaves it (an ext4 named
    // MPFREE-DATA), with something in it, written through the system's disk
    // code too (unmounting what the system mounted from the new stick).
    let p4 = {
        let disk = disks::open_write(&dev).unwrap();
        let table = gpt::read(&disk).unwrap();
        let p4 = table.part(4).unwrap().start_bytes();
        let mut sb = [0u8; 1024];
        sb[56..58].copy_from_slice(&0xEF53u16.to_le_bytes());
        sb[120..120 + stick::DATA_LABEL.len()].copy_from_slice(stick::DATA_LABEL.as_bytes());
        disk.write_at(&sb, p4 + 1024).unwrap();
        disk.write_at(KEPT, p4 + (4 << 20) + 100).unwrap();
        disk.finish().unwrap();
        p4
    };

    // 4. An update keeps it.
    let o = write(&["--keep-data"]);
    assert!(o.status.success(), "the update failed");
    assert!(text(&o).contains(stick::KEPT_NOTE));
    let disk = disks::open_read(&dev).unwrap();
    assert!(stick::existing_data(&disk).is_some());
    let mut got = vec![0u8; KEPT.len()];
    disk.read_at(&mut got, p4 + (4 << 20) + 100).unwrap();
    assert_eq!(got, KEPT, "partition 4 kept");
    drop(disk);
    let o = stick_cli(&["inspect", "--device", &dev]);
    assert!(o.status.success(), "inspect after the update failed");
}
