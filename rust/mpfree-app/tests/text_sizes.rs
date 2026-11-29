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
//!
//! Prefs › Touch and text's **Standard** Text size (touch A10) has its own
//! checks on the samples drawn at it: Play (`play-standard`,
//! `play-loop-standard`) with names and labels at 20 px, what is happening
//! at 28, the position and tempo at 36, and nothing under 16 but the marks
//! a fixed space holds; the Perform mixer (`mixer-perform-standard`) with
//! its names, levels and buttons at 20 and nothing under 16 but the
//! master's safety title; the Perform clip grid (`clips-perform-standard`,
//! and `clips-perform-large` at Large controls: six tracks a page) with
//! its names at 20, a clip's lines at 16 and the position at 28.

mod common;

use common::done;
use mpfree_ui::sizes::SIZE_FLOOR;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

fn baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("golden/text-small.txt")
}

/// A line of text: its size, the source line that drew it and its words.
#[derive(Clone, Debug, PartialEq)]
struct Small {
    px: f32,
    at: String,
    text: String,
}

/// Every line of one page, from a NAME.text.tsv file.
fn read_lines(text: &str) -> Vec<Small> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') || line.starts_with("face\t") || line.is_empty() {
            continue;
        }
        let c: Vec<&str> = line.splitn(8, '\t').collect();
        assert!(c.len() == 8, "short line in a text file: {line:?}");
        out.push(Small {
            px: c[1].parse().unwrap(),
            at: c[6].to_string(),
            text: c[7].to_string(),
        });
    }
    out
}

/// One page's lines under the floor.
fn read_page(text: &str) -> Vec<Small> {
    read_lines(text)
        .into_iter()
        .filter(|l| l.px < SIZE_FLOOR)
        .collect()
}

/// The sample pages' text files, written once for this file's tests.
fn dump() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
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
        dir
    })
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
    let dir = dump();
    let got = measure(dir);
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

/// A word Standard may draw under its 16 px: the marks a fixed space holds
/// (a loop ring's middle, a step's 1:2 or PRE badge or its "off", the
/// master bar's name and its limiter, fitted to the bar). Each is still at
/// the 14 px floor.
fn held_small_at_standard(l: &Small) -> bool {
    l.at.starts_with("mpfree-app/src/looper_deck.rs")
        || ["Master", "1:2", "PRE", "off"].contains(&l.text.as_str())
        || l.text.starts_with("LIM ")
}

#[test]
fn play_at_standard_draws_names_at_twenty_and_the_tempo_at_thirty_six() {
    let dir = dump();
    for (page, tempo, position, state) in [
        ("play-standard", "120.0", "1.1.01", "STOPPED"),
        ("play-loop-standard", "92.0", "9.1.02", "PLAYING"),
    ] {
        let text = std::fs::read_to_string(dir.join(format!("{page}.text.tsv")))
            .unwrap_or_else(|e| panic!("{page}: {e}"));
        let lines = read_lines(&text);
        let at = |words: &str| -> Vec<f32> {
            lines
                .iter()
                .filter(|l| l.text == words)
                .map(|l| l.px)
                .collect()
        };
        // The tempo and position, what is happening, and a tab.
        assert_eq!(at(tempo), [36.0], "{page}: the tempo");
        assert_eq!(at(position), [36.0], "{page}: the position");
        assert_eq!(at(state), [28.0], "{page}: the transport's state");
        assert_eq!(at("Play"), [20.0], "{page}: the Play tab");
        assert_eq!(at("Track 1"), [20.0], "{page}: the track's name");
        assert_eq!(at("Kick"), [20.0], "{page}: a pad row's name");
        let small: Vec<Small> = lines
            .iter()
            .filter(|l| l.px < 16.0 && !held_small_at_standard(l))
            .cloned()
            .collect();
        assert!(
            small.is_empty(),
            "{page}: {} lines under 16 px at Standard:\n{}",
            small.len(),
            show(&small)
        );
    }
}

#[test]
fn the_perform_mixer_at_standard_draws_names_levels_and_buttons_at_twenty() {
    // At Standard controls, eight strips a page; at Large (touch A10,
    // step 7), six, the words the same.
    for (page, strips) in [("mixer-perform-standard", 8), ("mixer-perform-large", 6)] {
        perform_mixer_at_standard(page, strips);
    }
}

fn perform_mixer_at_standard(page: &str, strips: usize) {
    let text = std::fs::read_to_string(dump().join(format!("{page}.text.tsv")))
        .unwrap_or_else(|e| panic!("{page}: {e}"));
    let lines = read_lines(&text);
    let at = |words: &str| -> Vec<f32> {
        lines
            .iter()
            .filter(|l| l.text == words)
            .map(|l| l.px)
            .collect()
    };
    assert_eq!(at("Kick"), [20.0], "a strip's name");
    assert_eq!(at("-2.0 dB"), [20.0], "a strip's level");
    for button in ["MUTE", "SOLO"] {
        let sizes = at(button);
        assert!(
            sizes.len() >= strips && sizes.iter().all(|&p| p == 20.0),
            "{page} {button}: {sizes:?}"
        );
    }
    assert_eq!(at("SOLO").len(), strips, "{page}: one SOLO a strip");
    // The master's safety title is as big as fits across its strip.
    let small: Vec<Small> = lines
        .iter()
        .filter(|l| l.px < 16.0 && l.text != "MASTER SAFETY")
        .cloned()
        .collect();
    assert!(
        small.is_empty(),
        "{page}: {} lines under 16 px at Standard:\n{}",
        small.len(),
        show(&small)
    );
}

#[test]
fn the_perform_clip_grid_at_standard_draws_its_names_at_twenty() {
    // At Standard controls, eight tracks across and five rows; at Large
    // (touch A10, step 8), six tracks a page and three rows, the words
    // the same.
    for (page, tracks, bars) in [
        ("clips-perform-standard", 8, 5),
        ("clips-perform-large", 6, 3),
    ] {
        perform_clip_grid_at_standard(page, tracks, bars);
    }
}

/// `page`'s clip grid at Standard text: `tracks` tracks across, and at
/// least `bars` clips that say "2 bars".
fn perform_clip_grid_at_standard(page: &str, tracks: usize, bars: usize) {
    let text = std::fs::read_to_string(dump().join(format!("{page}.text.tsv")))
        .unwrap_or_else(|e| panic!("{page}: {e}"));
    let lines = read_lines(&text);
    let at = |words: &str| -> Vec<f32> {
        lines
            .iter()
            .filter(|l| l.text == words)
            .map(|l| l.px)
            .collect()
    };
    assert_eq!(at("Drums"), [20.0], "a track's name");
    assert_eq!(at("Intro"), [20.0], "a scene's name");
    assert_eq!(at("Hats 16"), [20.0], "a clip's name");
    assert_eq!(at("5.3.242"), [28.0], "the position");
    let two = at("2 bars");
    assert!(
        two.len() >= bars && two.iter().all(|&p| p == 16.0),
        "{page}: a clip's line: {two:?}"
    );
    // The seventh and eighth tracks (Dust, FX) are the next page's at
    // Large: the pager says which show.
    assert_eq!(at("FX"), [20.0; 1][..usize::from(tracks > 6)], "{page}");
    if tracks < 8 {
        assert_eq!(at("1–6 of 8").len(), 1, "{page}: the pager");
    }
    // A clip's name too wide for its cell at 16 px keeps Compact's 15
    // ("Arp chords", queued, beside its marks).
    let small: Vec<Small> = lines
        .iter()
        .filter(|l| l.px < 16.0 && !(l.text == "Arp chords" && l.px >= 15.0))
        .cloned()
        .collect();
    assert!(
        small.is_empty(),
        "{page}: {} lines under 16 px at Standard:\n{}",
        small.len(),
        show(&small)
    );
}

/// A page's lines at Standard: the sizes each of `words` is drawn at, and
/// that nothing is under 16 px.
fn standard_page(page: &str) -> Vec<Small> {
    let text = std::fs::read_to_string(dump().join(format!("{page}.text.tsv")))
        .unwrap_or_else(|e| panic!("{page}: {e}"));
    let lines = read_lines(&text);
    let small: Vec<Small> = lines.iter().filter(|l| l.px < 16.0).cloned().collect();
    assert!(
        small.is_empty(),
        "{page}: {} lines under 16 px at Standard:\n{}",
        small.len(),
        show(&small)
    );
    lines
}

fn sizes_of(lines: &[Small], words: &str) -> Vec<f32> {
    lines
        .iter()
        .filter(|l| l.text == words)
        .map(|l| l.px)
        .collect()
}

#[test]
fn the_number_pad_at_standard_draws_its_title_at_twenty_four() {
    let lines = standard_page("numpad-tempo-standard");
    let at = |w: &str| sizes_of(&lines, w);
    assert_eq!(at("Type the tempo"), [24.0], "the title");
    assert_eq!(at("20 to 400 BPM"), [20.0], "the range");
    assert_eq!(at("now 120 BPM"), [20.0], "what it is now");
    assert_eq!(at("98.5 BPM"), [44.0], "the number typed, as at Compact");
    assert_eq!(at("7"), [32.0], "a digit, as at Compact");
    assert_eq!(at("Enter"), [20.0], "a key's word");
}

#[test]
fn the_browser_at_standard_draws_names_at_twenty_and_titles_at_twenty_four() {
    let lines = standard_page("browser-standard");
    let at = |w: &str| sizes_of(&lines, w);
    assert_eq!(at("Live set"), [20.0], "a row's name");
    // Picked: its row, then the Selected card's title.
    assert_eq!(at("Night drive"), [20.0, 24.0]);
    assert_eq!(at("Instruments"), [20.0], "a place");
    assert_eq!(at("SELECTED"), [16.0], "a card's heading");
    assert_eq!(at("92 BPM"), [20.0], "a fact");
    assert_eq!(at("Earlier saves"), [20.0], "a button");
    assert_eq!(at("A to Z"), [20.0], "a chip");
    let lines = standard_page("browser-samples-standard");
    let at = |w: &str| sizes_of(&lines, w);
    assert_eq!(at("Samples / Drums"), [24.0], "where it is");
    assert_eq!(at("Kick 01.wav"), [20.0, 24.0]);
    assert_eq!(at("36 KB"), [16.0], "a row's size");
    assert_eq!(at("Break 92"), [16.0], "a pad on the map");
    assert_eq!(at("Next pad hit"), [20.0], "a button");
    // The SD card's places: Projects' line at the list's foot and the
    // card's mark, and why Check card helps.
    let lines = standard_page("browser-projects-card-standard");
    let at = |w: &str| sizes_of(&lines, w);
    assert_eq!(at("Tape loops"), [20.0, 24.0]);
    assert_eq!(at("Copy to the stick"), [20.0], "a button");
    let lines = standard_page("browser-sd-card-check-standard");
    let at = |w: &str| sizes_of(&lines, w);
    assert_eq!(at("Last checked"), [16.0], "a fact's name");
    assert_eq!(at("not since MPFree started"), [20.0], "a fact");
    // While saving, a status line too long for 16 px steps down to
    // Compact's 14 rather than be cut short.
    let text = std::fs::read_to_string(dump().join("browser-sd-card-saving-standard.text.tsv"))
        .expect("browser-sd-card-saving-standard");
    let small: Vec<Small> = read_lines(&text)
        .into_iter()
        .filter(|l| l.px < 16.0 && !(l.text.starts_with("Pasted") && l.px >= 14.0))
        .collect();
    assert!(small.is_empty(), "under 16 px:\n{}", show(&small));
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
