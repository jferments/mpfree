//! Every sample screen in every built-in theme, checked for unreadable text.
//!
//! `mpfree --display-lists DIR --theme all` draws each sample page in each
//! built-in theme; `mpfree_ui::lint::text_runs` measures every run of text
//! against what it was drawn on, by its faintest part. A run under 3:1 is
//! unreadable. On the performance pages, redone for touch (Play, the
//! Sequencer, the Looper, Arrange and the mixer: `common::DONE`), the floor
//! is the touch design's (layout spec 1a, touch A9): 4.5:1 for every word,
//! and 3:1 for a control's words drawn faded while it does nothing as set
//! and for marks (rings, dots and symbols that aren't words). What is a
//! word comes from `mpfree --text-sizes`: a run inside a line of text it
//! logged.
//!
//! Some screens have such runs today: golden/theme-contrast.txt lists how
//! many each theme's page may have, each line with its reason. A page with
//! more fails, showing its runs; a page with fewer passes, and the theme
//! work lowers the list as it goes, so it only ever shrinks. Write the
//! counts with
//!
//!     MPFREE_LINT_BLESS=1 cargo test -p mpfree-app --test theme_contrast
//!
//! and give any line you add a reason (docs/dev/design/ui-themes.md).
//!
//! The same pages hold their controls to an edge (touch A9, control
//! edges): on the performance pages each control in `mpfree
//! --touch-targets`'s list must stand out 3:1 from what is round it
//! somewhere (`mpfree_ui::lint::stands_out`: an outline, a label, a symbol
//! or a bright fill), so an empty step or an empty clip slot doesn't fade
//! under stage light. golden/control-edges.txt lists today's exceptions in
//! the same way, written by the same bless.

mod common;

use common::done;
use mpfree_ui::lint::{frame_pixels, stands_out, text_runs, Run, EDGE, FLOOR};
use mpfree_ui::record::Frame;
use mpfree_ui::Rect;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// What a line of the list says when it was written by blessing.
const NEW_REASON: &str = "before the theme refactor (phase 0 baseline)";

/// What a line of the edge list says when it was written by blessing.
const NEW_EDGE_REASON: &str = "before control edges (touch A9 baseline, 29 Nov 2026)";

fn baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("golden/theme-contrast.txt")
}

fn edges_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("golden/control-edges.txt")
}

/// Where the sample screens were drawn, once for every test here: their
/// display lists in every built-in theme, their lines of text and their
/// controls.
struct Drawn {
    lists: PathBuf,
    text: PathBuf,
    touch: PathBuf,
}

fn mpfree(args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_mpfree"))
        .args(args)
        .output()
        .expect("run mpfree");
    assert!(
        out.status.success(),
        "mpfree {} failed:\n{}{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn drawn() -> &'static Drawn {
    static DRAWN: OnceLock<Drawn> = OnceLock::new();
    DRAWN.get_or_init(|| {
        let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let d = Drawn {
            lists: tmp.join("mpfree-theme-contrast"),
            text: tmp.join("mpfree-theme-contrast-text"),
            touch: tmp.join("mpfree-theme-contrast-touch"),
        };
        for p in [&d.lists, &d.text, &d.touch] {
            let _ = std::fs::remove_dir_all(p);
        }
        mpfree(&[
            "--display-lists",
            d.lists.to_str().unwrap(),
            "--theme",
            "all",
        ]);
        mpfree(&["--text-sizes", d.text.to_str().unwrap()]);
        mpfree(&["--touch-targets", d.touch.to_str().unwrap()]);
        d
    })
}

/// (theme, page) to (count, reason).
type List = BTreeMap<(String, String), (usize, String)>;

fn read_list(text: &str) -> List {
    let mut list = List::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (fields, reason) = line.split_once('#').unwrap_or((line, ""));
        let f: Vec<&str> = fields.split_whitespace().collect();
        let [theme, page, count] = f[..] else {
            panic!(
                "a golden list's line {}: expected THEME PAGE COUNT # REASON",
                n + 1
            );
        };
        let count = count
            .parse()
            .unwrap_or_else(|_| panic!("a golden list's line {}: {count:?} is not a count", n + 1));
        list.insert(
            (theme.to_string(), page.to_string()),
            (count, reason.trim().to_string()),
        );
    }
    list
}

fn write_list(list: &List) {
    write_list_to(&baseline_path(), list, LIST_HEAD);
}

fn write_list_to(path: &Path, list: &List, head: &str) {
    let mut text = String::from(head);
    for ((theme, page), (count, reason)) in list {
        text.push_str(&format!("{theme} {page} {count} # {reason}\n"));
    }
    std::fs::write(path, text).unwrap();
}

const LIST_HEAD: &str =
    "# Runs of text under 3:1 contrast that a sample screen may have, per built-in\n\
         # theme: THEME PAGE COUNT # REASON. On the performance pages (Play, the\n\
         # Sequencer, the Looper, Arrange, the mixer) words count under 4.5:1, and a\n\
         # faded control's words and marks under 3:1 (touch A9). Checked by\n\
         # tests/theme_contrast.rs; the counts may only go down. Write them with\n\
         #     MPFREE_LINT_BLESS=1 cargo test -p mpfree-app --test theme_contrast\n";

const EDGES_HEAD: &str =
    "# Controls on the performance pages (Play, the Sequencer, the Looper, Arrange,\n\
         # the mixer) with no words or symbol in them that don't stand out 3:1 from\n\
         # what is round them anywhere (no edge or bright fill: touch A9, control\n\
         # edges), per built-in theme: THEME PAGE COUNT # REASON. Checked by\n\
         # tests/theme_contrast.rs; the counts may only go down. Write them with\n\
         #     MPFREE_LINT_BLESS=1 cargo test -p mpfree-app --test theme_contrast\n";

/// Where each page's lines of text landed (x, y, w, h), from the
/// NAME.text.tsv files `mpfree --text-sizes` wrote in `dir`.
type Lines = BTreeMap<String, Vec<[i32; 4]>>;

fn read_lines(dir: &Path) -> Lines {
    let mut out = Lines::new();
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
        let boxes = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with("face\t"))
            .filter_map(|l| {
                let c: Vec<&str> = l.splitn(8, '\t').collect();
                let n = |i: usize| c.get(i)?.parse::<f32>().ok().map(|v| v as i32);
                // A line with nothing in it draws nothing.
                c.get(7).filter(|w| !w.trim().is_empty())?;
                Some([n(2)?, n(3)?, n(4)?, n(5)?])
            })
            .collect();
        out.insert(name.to_string(), boxes);
    }
    out
}

/// Whether a run is part of a line of text (its first glyph inside one,
/// give or take an accent or a descender) rather than a mark.
fn is_words(r: &Run, lines: &[[i32; 4]]) -> bool {
    lines
        .iter()
        .any(|&[x, y, w, h]| r.x >= x - 3 && r.x <= x + w && r.y >= y - 6 && r.y <= y + h + 2)
}

/// The floor a run on `page` is held to: on a performance page 4.5:1 for
/// words, 3:1 for faded words and marks; elsewhere 3:1.
fn floor(page: &str, r: &Run, lines: &[[i32; 4]]) -> f32 {
    if done(page) && is_words(r, lines) {
        r.floor()
    } else {
        FLOOR
    }
}

/// Each theme's pages' unreadable runs, from the display lists in `dir`.
fn measure(dir: &Path, lines: &Lines) -> BTreeMap<(String, String), Vec<Run>> {
    let mut out = BTreeMap::new();
    for theme in mpfree_ui::theme::BUILTIN {
        let mut names: Vec<String> = std::fs::read_dir(dir.join(theme))
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".mpdl"))
            .collect();
        names.sort();
        assert!(
            names.len() > 100,
            "{theme}: only {} pages drawn",
            names.len()
        );
        for n in names {
            let bytes = std::fs::read(dir.join(theme).join(&n)).unwrap();
            let frames = Frame::decode_all(&bytes).unwrap();
            let page = n.trim_end_matches(".mpdl").to_string();
            let on_page = lines.get(&page).map_or(&[][..], |l| &l[..]);
            let bad: Vec<Run> = text_runs(&frames[0])
                .into_iter()
                .filter(|r| r.ratio < floor(&page, r, on_page))
                .collect();
            out.insert((theme.to_string(), page), bad);
        }
    }
    out
}

fn describe(r: &Run) -> String {
    format!(
        "#{:06X}{} on #{:06X} at {},{} ({} glyphs, {:.2}:1)",
        r.ink.xrgb(),
        if r.faded() { " faded" } else { "" },
        r.under.xrgb(),
        r.x,
        r.y,
        r.glyphs,
        r.ratio
    )
}

#[test]
fn no_screen_in_any_built_in_theme_gets_harder_to_read() {
    let d = drawn();
    let dir = &d.lists;
    let got = measure(dir, &read_lines(&d.text));
    let old = std::fs::read_to_string(baseline_path())
        .map(|t| read_list(&t))
        .unwrap_or_default();
    if std::env::var_os("MPFREE_LINT_BLESS").is_some() {
        let mut list = List::new();
        for (k, runs) in &got {
            if !runs.is_empty() {
                let reason = old
                    .get(k)
                    .map(|(_, r)| r.clone())
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| NEW_REASON.to_string());
                list.insert(k.clone(), (runs.len(), reason));
            }
        }
        write_list(&list);
        eprintln!(
            "wrote {} lines to {}",
            list.len(),
            baseline_path().display()
        );
        return;
    }
    let mut problems = Vec::new();
    for ((theme, page), runs) in &got {
        let allowed = old
            .get(&(theme.clone(), page.clone()))
            .map_or(0, |(n, _)| *n);
        if runs.len() > allowed {
            let mut s = format!(
                "{theme} {page}: {} runs of text under {}:1, {allowed} allowed:",
                runs.len(),
                if done(page) { "4.5 (words) or 3" } else { "3" }
            );
            for r in runs.iter().take(8) {
                s.push_str(&format!("\n    {}", describe(r)));
            }
            problems.push(s);
        }
    }
    assert!(
        problems.is_empty(),
        "{} pages have text that got harder to read than golden/theme-contrast.txt allows \
         (display lists in {}):\n{}\n\
         Draw the text in a theme colour that reads on its fill (theme.ink_on(fill), or \
         theme.swatch(colour).text for text in a content colour; a control's words while it \
         does nothing as set through theme.faded). If the run is meant, write the list and \
         give its line a reason:\n\
         MPFREE_LINT_BLESS=1 cargo test -p mpfree-app --test theme_contrast",
        problems.len(),
        dir.display(),
        problems.join("\n")
    );
}

/// One control as `mpfree --touch-targets` listed it: its widget and id,
/// its label and where it is drawn (its hit area when it doesn't say).
#[derive(Clone, Debug)]
struct Control {
    name: String,
    label: String,
    at: Rect,
}

/// Each page's controls, from the NAME.touch.tsv files in `dir`.
fn read_controls(dir: &Path) -> BTreeMap<String, Vec<Control>> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".touch.tsv"))
        else {
            continue;
        };
        let text = std::fs::read_to_string(&path).unwrap();
        let controls = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with("widget\t"))
            .filter_map(|l| {
                let c: Vec<&str> = l.split('\t').collect();
                let n = |v: &str| v.parse::<i32>().ok();
                let hit = Rect::new(
                    n(c.get(13)?)?,
                    n(c.get(14)?)?,
                    n(c.get(15)?)?,
                    n(c.get(16)?)?,
                );
                let at = match c.get(17)?.split(',').collect::<Vec<_>>()[..] {
                    [x, y, w, h] => Rect::new(n(x)?, n(y)?, n(w)?, n(h)?),
                    _ => hit,
                };
                Some(Control {
                    name: format!("{}/{}", c[0], c[1]),
                    label: c.get(18).copied().unwrap_or("").to_string(),
                    at,
                })
            })
            .collect();
        out.insert(name.to_string(), controls);
    }
    out
}

/// Whether a control has words or a symbol in it (a logged line whose box
/// is centred inside it): those say what it is, so its edge needn't.
fn says(c: &Control, lines: &[[i32; 4]]) -> bool {
    lines.iter().any(|&[x, y, w, h]| {
        let (cx, cy) = (x + w / 2, y + h / 2);
        cx >= c.at.x && cx < c.at.right() && cy >= c.at.y && cy < c.at.bottom()
    })
}

/// Each theme's performance pages' controls with no words or symbol in
/// them that don't stand out, with how much they do.
fn measure_edges(d: &Drawn) -> BTreeMap<(String, String), Vec<(Control, f32)>> {
    let controls = read_controls(&d.touch);
    let lines = read_lines(&d.text);
    let mut out = BTreeMap::new();
    for theme in mpfree_ui::theme::BUILTIN {
        for (page, cs) in &controls {
            if !done(page) {
                continue;
            }
            let words = lines.get(page).map(Vec::as_slice).unwrap_or_default();
            let bytes = std::fs::read(d.lists.join(theme).join(format!("{page}.mpdl"))).unwrap();
            let frames = Frame::decode_all(&bytes).unwrap();
            let px = frame_pixels(&frames[0]);
            let faint: Vec<(Control, f32)> = cs
                .iter()
                .filter(|c| !says(c, words))
                .filter_map(|c| Some((c.clone(), stands_out(&px, c.at)?)))
                .filter(|(_, r)| *r < EDGE)
                .collect();
            out.insert((theme.to_string(), page.clone()), faint);
        }
    }
    out
}

#[test]
fn every_control_on_a_performance_page_stands_out() {
    let got = measure_edges(drawn());
    let old = std::fs::read_to_string(edges_path())
        .map(|t| read_list(&t))
        .unwrap_or_default();
    if std::env::var_os("MPFREE_LINT_BLESS").is_some() {
        let mut list = List::new();
        for (k, faint) in &got {
            if !faint.is_empty() {
                let reason = old
                    .get(k)
                    .map(|(_, r)| r.clone())
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| NEW_EDGE_REASON.to_string());
                list.insert(k.clone(), (faint.len(), reason));
            }
        }
        write_list_to(&edges_path(), &list, EDGES_HEAD);
        eprintln!("wrote {} lines to {}", list.len(), edges_path().display());
        return;
    }
    let mut problems = Vec::new();
    for ((theme, page), faint) in &got {
        let allowed = old
            .get(&(theme.clone(), page.clone()))
            .map_or(0, |(n, _)| *n);
        if faint.len() > allowed {
            let mut s = format!(
                "{theme} {page}: {} controls under {EDGE}:1 against what is round them, {allowed} allowed:",
                faint.len()
            );
            for (c, r) in faint.iter().take(8) {
                s.push_str(&format!(
                    "\n    {} {:?} at {},{} {}x{} ({r:.2}:1)",
                    c.name, c.label, c.at.x, c.at.y, c.at.w, c.at.h
                ));
            }
            problems.push(s);
        }
    }
    assert!(
        problems.is_empty(),
        "{} pages have controls that stand out less than golden/control-edges.txt allows \
         (display lists in {}):\n{}\n\
         Give a control with no words or symbol on it an edge: its outline in \
         theme.role(Role::ControlEdge) (layout spec 1a). If the control is meant, write the \
         list and give its line a reason:\n\
         MPFREE_LINT_BLESS=1 cargo test -p mpfree-app --test theme_contrast",
        problems.len(),
        drawn().lists.display(),
        problems.join("\n")
    );
}

#[test]
fn the_list_reads_back_what_it_wrote() {
    let text = "# comment\n\nconsole looper-tab 3 # a reason, with words\ndefault x 1 #\n";
    let list = read_list(text);
    assert_eq!(
        list.get(&("console".into(), "looper-tab".into())),
        Some(&(3, "a reason, with words".into()))
    );
    assert_eq!(
        list.get(&("default".into(), "x".into())),
        Some(&(1, String::new()))
    );
}

#[test]
fn a_run_in_a_logged_line_is_words_and_one_elsewhere_a_mark() {
    let lines = [[100, 50, 80, 11]];
    let run = |x, y, a| Run {
        x,
        y,
        h: 11,
        glyphs: 3,
        ink: mpfree_ui::Color::rgb(0xFFFFFF).with_alpha(a),
        under: mpfree_ui::Color::rgb(0x000000),
        ratio: 4.0,
    };
    assert!(is_words(&run(100, 50, 255), &lines));
    assert!(is_words(&run(130, 46, 255), &lines));
    assert!(!is_words(&run(300, 50, 255), &lines));
    // On a performance page a word is held to 4.5:1, a faded word and a
    // mark to 3:1; elsewhere everything to 3:1.
    assert_eq!(floor("play", &run(100, 50, 255), &lines), 4.5);
    assert_eq!(floor("play", &run(100, 50, 128), &lines), FLOOR);
    assert_eq!(floor("play", &run(300, 50, 255), &lines), FLOOR);
    assert_eq!(floor("synth", &run(100, 50, 255), &lines), FLOOR);
}
