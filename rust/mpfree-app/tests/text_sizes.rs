//! Text size on every sample screen, measured against the touch design's
//! floor (layout spec 1a): nothing anyone needs to read under
//! `mpfree_ui::sizes::SIZE_FLOOR` (14 px).
//!
//! `mpfree --text-sizes DIR` writes each sample page's lines of text: the
//! face, the size, where the line was drawn and the source line that drew
//! it. This test counts each page's lines under the floor.
//!
//! - Play, the Sequencer, the Looper, Arrange (its Clips, List and Song
//!   views) and the mixer are done: none of their pages may have a line
//!   under the floor.
//! - Every other page may have no more small lines than golden/text-small.txt
//!   lists for it (a page not listed: none). A page may get better; blessing
//!   writes today's counts, and a line goes when its page has none:
//!
//!     MPFREE_TEXT_BLESS=1 cargo test -p mpfree-app --test text_sizes
//!
//! Blessing never passes a done page with small text. On the others, raise
//! the text rather than bless a higher count; a count that goes up shows in
//! the list's diff, so say why in the pull request (a new page on a screen
//! not yet redone).

use mpfree_ui::sizes::SIZE_FLOOR;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The pages that are done: a page named one of these, or starting with
/// one and a dash, has no text under the floor.
const DONE: &[&str] = &["play", "sequencer", "looper", "arrange", "clips", "mixer"];

fn baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("golden/text-small.txt")
}

fn done(page: &str) -> bool {
    DONE.iter().any(|d| {
        page == *d
            || page
                .strip_prefix(d)
                .is_some_and(|rest| rest.starts_with('-'))
    })
}

/// A line of text drawn under the floor: its size, the source line that
/// drew it and its words.
#[derive(Clone, Debug, PartialEq)]
struct Small {
    px: f32,
    at: String,
    text: String,
}

/// One page's lines under the floor, from a NAME.text.tsv file.
fn read_page(text: &str) -> Vec<Small> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') || line.starts_with("face\t") || line.is_empty() {
            continue;
        }
        let c: Vec<&str> = line.splitn(8, '\t').collect();
        assert!(c.len() == 8, "short line in a text file: {line:?}");
        let px: f32 = c[1].parse().unwrap();
        if px < SIZE_FLOOR {
            out.push(Small {
                px,
                at: c[6].to_string(),
                text: c[7].to_string(),
            });
        }
    }
    out
}

/// Every page's lines under the floor, by page name.
fn measure(dir: &Path) -> BTreeMap<String, Vec<Small>> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".text.tsv"))
        else {
            continue;
        };
        let text = std::fs::read_to_string(&path).unwrap();
        out.insert(name.to_string(), read_page(&text));
    }
    out
}

/// The list: each page allowed small text, and how many lines.
fn read_list(text: &str) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let mut w = line.split_whitespace();
        let (Some(page), Some(n), None) = (w.next(), w.next(), w.next()) else {
            panic!("a line of golden/text-small.txt is not PAGE COUNT: {line:?}");
        };
        out.insert(page.to_string(), n.parse().unwrap());
    }
    out
}

fn write_list(list: &BTreeMap<String, usize>) {
    let mut text = String::from(
        "# The sample pages that still draw text under the 14 px floor (layout spec\n\
         # 1a), with how many lines; a page not listed has none:\n\
         #     PAGE LINES\n\
         # Checked by tests/text_sizes.rs: a count should only go down, and Play,\n\
         # the Sequencer, the Looper, Arrange and the mixer may have none. Write it\n\
         # with\n\
         #     MPFREE_TEXT_BLESS=1 cargo test -p mpfree-app --test text_sizes\n",
    );
    for (page, n) in list {
        text.push_str(&format!("{page} {n}\n"));
    }
    std::fs::write(baseline_path(), text).unwrap();
}

/// A page's small lines, a few of them, for a failure message.
fn show(small: &[Small]) -> String {
    let mut s: Vec<String> = small
        .iter()
        .take(8)
        .map(|l| format!("    {} px at {}: {:?}", l.px, l.at, l.text))
        .collect();
    if small.len() > 8 {
        s.push(format!("    and {} more", small.len() - 8));
    }
    s.join("\n")
}

#[test]
fn no_sample_screen_gains_text_under_the_floor() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mpfree-text-sizes");
    let _ = std::fs::remove_dir_all(&dir);
    let out = Command::new(env!("CARGO_BIN_EXE_mpfree"))
        .args(["--text-sizes", dir.to_str().unwrap()])
        .output()
        .expect("run mpfree");
    assert!(
        out.status.success(),
        "mpfree --text-sizes failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let got = measure(&dir);
    assert!(
        got.len() > 100,
        "only {} pages in {}",
        got.len(),
        dir.display()
    );
    let old = std::fs::read_to_string(baseline_path())
        .map(|t| read_list(&t))
        .unwrap_or_default();
    let bless = std::env::var_os("MPFREE_TEXT_BLESS").is_some();
    let mut problems = Vec::new();
    for (page, small) in &got {
        if small.is_empty() {
            continue;
        }
        let allowed = if done(page) {
            0
        } else if bless {
            usize::MAX
        } else {
            old.get(page).copied().unwrap_or(0)
        };
        if small.len() > allowed {
            problems.push(format!(
                "{page}: {} lines under {SIZE_FLOOR} px, {}\n{}",
                small.len(),
                if done(page) {
                    "none allowed (its screen is done)".to_string()
                } else {
                    format!("{allowed} listed")
                },
                show(small)
            ));
        }
    }
    if bless && problems.is_empty() {
        let list: BTreeMap<String, usize> = got
            .iter()
            .filter(|(_, s)| !s.is_empty())
            .map(|(p, s)| (p.clone(), s.len()))
            .collect();
        write_list(&list);
        eprintln!(
            "wrote {} pages to {}",
            list.len(),
            baseline_path().display()
        );
        return;
    }
    let better = old
        .iter()
        .filter(|(p, n)| got.get(*p).map_or(0, |s| s.len()) < **n)
        .count();
    if better > 0 {
        eprintln!(
            "text sizes: {better} pages of golden/text-small.txt have less small text; \
             bless to write it (MPFREE_TEXT_BLESS=1)"
        );
    }
    assert!(
        problems.is_empty(),
        "{} pages draw more text under the {SIZE_FLOOR} px floor than golden/text-small.txt \
         allows (text files in {}):\n{}\n\
         Draw it at mpfree_ui::sizes::SIZE_FLOOR or bigger (layout spec 1a), and fit the \
         layout to it. A done page (Play, the Sequencer, the Looper, Arrange, the mixer) \
         takes no small text; another page's count can be blessed, with a reason in the \
         pull request:\n\
         MPFREE_TEXT_BLESS=1 cargo test -p mpfree-app --test text_sizes",
        problems.len(),
        dir.display(),
        problems.join("\n")
    );
}

#[test]
fn the_done_pages_are_named_by_their_screen() {
    assert!(done("play"));
    assert!(done("play-loops"));
    assert!(done("clips-scene-card"));
    assert!(done("mixer-perform"));
    assert!(!done("playlist"));
    assert!(!done("sample-chop"));
    assert!(!done("synth"));
}

#[test]
fn a_page_file_reads_back_its_small_lines() {
    let text = "# page play 1280 800\n\
                face\tpx\tx\ty\tw\th\tat\ttext\n\
                Sans\t14\t0\t0\t40\t10\tmpfree-app/src/a.rs:1\tbig enough\n\
                Bold\t12.5\t0\t20\t40\t9\tmpfree-app/src/a.rs:2\ttoo\tsmall\n";
    assert_eq!(
        read_page(text),
        vec![Small {
            px: 12.5,
            at: "mpfree-app/src/a.rs:2".into(),
            text: "too\tsmall".into(),
        }]
    );
    let list = read_list("# comment\n\nsample-chop 12\nsynth 3 # why\n");
    assert_eq!(list["sample-chop"], 12);
    assert_eq!(list["synth"], 3);
}
