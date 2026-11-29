//! The sampler's part of a saved project, as text: each kit's pads (their
//! layers, regions, loops, fades, warps, grains, envelopes, filter,
//! pressure and keys), its chop sets, the chops kept for its sounds (the
//! Chop tab's slices as last left, `kept.0.source`, `.mode`, `.markers`),
//! its master effect and what its pads play, with each sound named by the
//! file it is kept in.
//!
//! ```text
//! mpfree-sampler 1
//! kits = 1
//! kit = 0
//! kit.0.name = Boom bap
//! kit.0.sources = 1
//! kit.0.source.0.file = 1f0c2d3e4a5b6c7d.wav
//! kit.0.source.0.name = Break 92
//! kit.0.pad.0.name = Kick
//! kit.0.pad.0.layers = 1
//! kit.0.pad.0.layer.0.source = 0
//! kit.0.pad.0.layer.0.region.start = 0
//! ...
//! ```
//!
//! - One `key = value` a line, every setting spelled out. A key this build
//!   doesn't know is skipped and a key that's missing keeps its default,
//!   so an older or newer build's text still opens.
//! - Numbers are written so they read back to the same bits: a saved kit
//!   plays the same when it's opened.
//! - What can't be used (a sound whose file is missing or broken, a pad
//!   the model refuses) is left out with a note saying why; the rest of
//!   the kit, and every other kit, opens.
//! - The files themselves are the caller's ([`crate::wav`] writes and
//!   reads them; the library keeps them in the project's `samples/`).

use std::collections::HashMap;
use std::fmt::Display;
use std::str::FromStr;

use crate::dsp::{Ahdsr, Filter, FilterKind};
use crate::model::*;

/// The first line.
pub const FORMAT: &str = "mpfree-sampler 1";

/// The pad filters' version, written as `filters` (the filter gap plan's
/// F2 and F4; design: `docs/dev/design/fx-filter.md`). 1, or no line:
/// saved before 23 Nov 2026, when a Cutoff was not the -3 dB point (a
/// 4-pole low-pass at 1 kHz was 3 dB down at 435 Hz), Resonance ran
/// linearly to Q 20 with nothing holding a loud sound back, and the filter
/// came after the amp envelope. 2: a 4-pole band-pass was two resonant
/// stages, so its centre rang up twice the 2-pole's in dB (64 dB at full
/// Resonance). 3: a band-pass's centre the 2-pole's at every slope, and
/// the Ladder bending only at its loop's input. 4 (F6, 24 Nov 2026): the
/// filters as they are now, the Ladder bending in every stage as the
/// circuit does. An older kit opens with its settings as they were (the
/// knobs mean what they say now), and a note says which of its filtered
/// pads may sound different.
pub const FILTERS_VERSION: u32 = 4;

/// Whether the sampler's part `text` has a layer with grain routes (step
/// 17c): what the app's `grain-routes` need is written for, since an
/// older build would play the layer without them and drop them at its
/// next save.
pub fn has_grain_routes(text: &str) -> bool {
    text.lines().any(|l| {
        l.split_once('=')
            .is_some_and(|(k, _)| k.contains(".grain_route.") && k.trim_end().ends_with(".from"))
    })
}

/// What [`from_text`] gives back.
#[derive(Debug, Default)]
pub struct Opened {
    /// Each kit's name and project, in order. Their undo history is empty.
    pub kits: Vec<(String, Project)>,
    /// The kit the pads were playing.
    pub kit: usize,
    /// What was left out or changed on the way in, and why, one line each.
    pub notes: Vec<String>,
}

/// The kits as text (their sounds named by `file_of`), with `kit` the one
/// the pads play.
pub fn to_text(
    kits: &[(&str, &Project)],
    kit: usize,
    file_of: &dyn Fn(&Source) -> String,
) -> String {
    let mut w = Writer {
        out: format!("{FORMAT}\n"),
        at: String::new(),
        ids: HashMap::new(),
    };
    w.line("kits", kits.len());
    w.line("kit", kit);
    w.line("filters", FILTERS_VERSION);
    for (k, (name, p)) in kits.iter().enumerate() {
        w.at = format!("kit.{k}.");
        w.line("name", one_line(name));
        w.ids.clear();
        w.line("sources", p.sources().len());
        for (i, s) in p.sources().iter().enumerate() {
            w.ids.insert(s.id(), i);
            w.line(&format!("source.{i}.file"), one_line(&file_of(s)));
            w.line(&format!("source.{i}.name"), one_line(&s.name));
            // Automatic, the default, isn't written: a kit saved before
            // step 22 opens as it was.
            if s.memory != MemoryRule::Automatic {
                w.line(
                    &format!("source.{i}.memory"),
                    word_of(s.memory, MEMORY_RULES),
                );
            }
        }
        w.line("chops", p.chop_sets.len());
        for (i, c) in p.chop_sets.iter().enumerate() {
            let at = format!("chop.{i}.");
            w.line(&format!("{at}name"), one_line(&c.name));
            w.line(
                &format!("{at}source"),
                w.ids.get(&c.source).copied().unwrap_or(usize::MAX),
            );
            w.line(&format!("{at}mode"), word_of(c.mode, CHOP_MODES));
            let marks: Vec<String> = c.markers().iter().map(u64::to_string).collect();
            w.line(&format!("{at}markers"), marks.join(" "));
        }
        // Only the chops whose sound is saved: a sound the kit no longer
        // has takes its chop with it.
        let kept: Vec<(usize, &ChopSet)> = p
            .kept_chops()
            .iter()
            .filter_map(|c| Some((*w.ids.get(&c.source)?, c)))
            .collect();
        w.line("kept", kept.len());
        for (i, (source, c)) in kept.into_iter().enumerate() {
            let at = format!("kept.{i}.");
            w.line(&format!("{at}source"), source);
            w.line(&format!("{at}mode"), word_of(c.mode, CHOP_MODES));
            let marks: Vec<String> = c.markers().iter().map(u64::to_string).collect();
            w.line(&format!("{at}markers"), marks.join(" "));
        }
        let mut m = *p.master();
        w.scope("master", |w| visit_master(w, &mut m));
        w.line("pads_play", pads_play_text(p.pads_play()));
        // Only once picked: until then it goes by what the kit holds, as a
        // kit saved before it had the setting does.
        if let Some(k) = p.keys_play_picked() {
            w.line("keys_play", k.word());
        }
        for i in 0..PADS {
            let Some(pad) = p.pad(i) else { continue };
            write_pad(&mut w, &format!("pad.{i}"), pad);
        }
        // The takes kept on the Sample page, not on a pad yet.
        w.line("takes", p.takes().len());
        for (i, t) in p.takes().iter().enumerate() {
            write_pad(&mut w, &format!("take.{i}"), t);
        }
        // Scenes A and B: their pads as the kit's are written.
        for (k, scene) in p.scenes.iter().enumerate() {
            let Some(scene) = scene else { continue };
            w.line(&format!("scene.{k}"), "stored");
            for i in 0..PADS {
                let Some(pad) = scene.pad(i) else { continue };
                write_pad(&mut w, &format!("scene.{k}.pad.{i}"), pad);
            }
        }
    }
    w.out
}

fn write_pad(w: &mut Writer, at: &str, pad: &Pad) {
    let mut pad = pad.clone();
    w.scope(at, |w| {
        w.line("layers", pad.layers.len());
        for (j, l) in pad.layers.iter_mut().enumerate() {
            w.scope(&format!("layer.{j}"), |w| {
                let src = w.ids.get(&l.region.source).copied().unwrap_or(usize::MAX);
                w.line("source", src);
                visit_layer(w, l);
            });
        }
        visit_pad(w, &mut pad);
    });
}

/// The kits from text [`to_text`] wrote (or an older or newer build).
/// `read` gives a sound from its file name; each file is read once, however
/// many kits use it. Fails only when the text isn't a sampler part at all.
pub fn from_text(
    text: &str,
    read: &mut dyn FnMut(&str) -> Result<Source, String>,
) -> Result<Opened, String> {
    from_text_with(text, &mut |f, _| read(f))
}

/// [`from_text`], with `read` told each sound's rule for memory as the
/// first kit naming its file saved it (sampler plan step 22c), so it can
/// leave a sound on the stick ([`Source::not_loaded`]) instead of reading
/// it. Each source keeps its own kit's rule whatever `read` was told.
pub fn from_text_with(
    text: &str,
    read: &mut dyn FnMut(&str, MemoryRule) -> Result<Source, String>,
) -> Result<Opened, String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some(FORMAT) {
        return Err(format!("not an {FORMAT} part"));
    }
    let mut map = HashMap::new();
    for l in lines {
        if l.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let mut r = Reader {
        map: &map,
        at: String::new(),
        notes: Vec::new(),
    };
    let mut files: HashMap<String, Result<Source, String>> = HashMap::new();
    let mut out = Opened::default();
    let count: usize = r.get("kits").unwrap_or(0);
    out.kit = r.get("kit").unwrap_or(0);
    let filters: u32 = r.get("filters").unwrap_or(1);
    // Kits come from a part of at most a few MiB: a count past what the
    // text could hold is a broken file, not a reason to loop.
    for k in 0..count.min(map.len()) {
        r.at = format!("kit.{k}.");
        let name = r.text("name").unwrap_or_default();
        let p = read_kit(&mut r, &name, &mut files, read);
        if filters < 2 && has_changed_filter(&p) {
            r.notes.push(format!(
                "{name}: saved before the pad filters were reworked, so its filtered \
                 pads may sound brighter (a Cutoff is now where the sound is 3 dB down) \
                 and more resonant, with a loud sound's ring held back; check them by ear"
            ));
        } else {
            if filters < 3 && has_steep_band_pass(&p) {
                r.notes.push(format!(
                    "{name}: saved before the band-pass slopes were reworked, so its 4-pole \
                     band-pass pads ring less at high Resonance (their centre now peaks as \
                     the 2-pole's does); check them by ear"
                ));
            }
            if filters < 4 && has_kind(&p, FilterKind::Ladder) {
                r.notes.push(format!(
                    "{name}: saved before the Ladder was rebuilt, so its Ladder pads may \
                     sound brighter, with a loud sound's resonant peaks a little softer; \
                     check them by ear"
                ));
            }
        }
        out.kits.push((name, p));
    }
    out.notes = r.notes;
    Ok(out)
}

/// Whether a pad of `p` has a filter type F2 changed: the low-pass,
/// high-pass, band-pass and notch (now the Filter effect's multimode
/// filter), and the Ladder (now before the amp envelope, and with Drive
/// inside its twice-the-rate path). The Vowel and the Comb play as before.
fn has_changed_filter(p: &Project) -> bool {
    (0..PADS).filter_map(|i| p.pad(i)).any(|pad| {
        matches!(
            pad.filter.kind,
            FilterKind::LowPass
                | FilterKind::HighPass
                | FilterKind::BandPass
                | FilterKind::Notch
                | FilterKind::Ladder
        )
    })
}

/// Whether a pad of `p` has a filter of `kind` (F6 rebuilt the Ladder).
fn has_kind(p: &Project, kind: FilterKind) -> bool {
    (0..PADS)
        .filter_map(|i| p.pad(i))
        .any(|pad| pad.filter.kind == kind)
}

/// Whether a pad of `p` has a 4-pole band-pass, which F4 changed: its
/// first stage is now a broad one, so its centre is the 2-pole's.
fn has_steep_band_pass(p: &Project) -> bool {
    (0..PADS)
        .filter_map(|i| p.pad(i))
        .any(|pad| pad.filter.kind == FilterKind::BandPass && pad.filter.poles >= 4)
}

fn read_kit(
    r: &mut Reader,
    kit: &str,
    files: &mut HashMap<String, Result<Source, String>>,
    read: &mut dyn FnMut(&str, MemoryRule) -> Result<Source, String>,
) -> Project {
    let mut p = Project::new();
    let mut ids: Vec<Option<SourceId>> = Vec::new();
    let sources: usize = r.get("sources").unwrap_or(0);
    for i in 0..sources.min(r.map.len()) {
        let Some(file) = r.text(&format!("source.{i}.file")) else {
            ids.push(None);
            continue;
        };
        let memory = r
            .text(&format!("source.{i}.memory"))
            .and_then(|m| from_word(&m, MEMORY_RULES))
            .unwrap_or_default();
        let got = files
            .entry(file.clone())
            .or_insert_with(|| read(&file, memory))
            .clone();
        match got {
            Ok(mut s) => {
                if let Some(n) = r.text(&format!("source.{i}.name")) {
                    s.name = n;
                }
                s.memory = memory;
                ids.push(Some(p.add_source(s)));
            }
            Err(e) => {
                r.notes.push(format!("{kit}: sound {file} left out ({e})"));
                ids.push(None);
            }
        }
    }
    let source = |p: &Project, i: Option<usize>| -> Option<Source> {
        let id = (*ids.get(i?)?)?;
        p.source(id).cloned()
    };
    let chops: usize = r.get("chops").unwrap_or(0);
    for i in 0..chops.min(r.map.len()) {
        let at = format!("chop.{i}.");
        let name = r.text(&format!("{at}name")).unwrap_or_default();
        let Some(s) = source(&p, r.get(&format!("{at}source"))) else {
            r.notes.push(format!(
                "{kit}: chop {name:?} left out (its sound is missing)"
            ));
            continue;
        };
        let mode = r
            .text(&format!("{at}mode"))
            .and_then(|m| from_word(&m, CHOP_MODES))
            .unwrap_or(ChopMode::Manual);
        let marks: Vec<u64> = r
            .text(&format!("{at}markers"))
            .map(|m| {
                m.split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        match ChopSet::from_markers(&name, &s, mode, marks).and_then(|c| p.add_chop_set(c)) {
            Ok(_) => {}
            Err(e) => r.notes.push(format!("{kit}: chop {name:?} left out ({e})")),
        }
    }
    let kept: usize = r.get("kept").unwrap_or(0);
    for i in 0..kept.min(r.map.len()) {
        let at = format!("kept.{i}.");
        // A kept chop whose sound is missing goes quietly: the sound's own
        // note says it is missing.
        let Some(s) = source(&p, r.get(&format!("{at}source"))) else {
            continue;
        };
        let mode = r
            .text(&format!("{at}mode"))
            .and_then(|m| from_word(&m, CHOP_MODES))
            .unwrap_or(ChopMode::Manual);
        let marks: Vec<u64> = r
            .text(&format!("{at}markers"))
            .map(|m| {
                m.split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        match ChopSet::from_markers(KEPT_CHOP, &s, mode, marks).and_then(|c| p.keep_chop(c)) {
            Ok(()) => {}
            Err(e) => r.notes.push(format!(
                "{kit}: the chop kept for {:?} left out ({e})",
                s.name
            )),
        }
    }
    let mut m = *p.master();
    r.scope("master", |r| visit_master(r, &mut m));
    if let Err(e) = p.set_master(m, None) {
        r.notes
            .push(format!("{kit}: master effect left as it was ({e})"));
    }
    if let Some(t) = r.text("pads_play") {
        match pads_play_from(&t) {
            Some(pp) => {
                if let Err(e) = p.set_pads_play(pp) {
                    r.notes
                        .push(format!("{kit}: pads play their own sounds ({e})"));
                }
            }
            None => r
                .notes
                .push(format!("{kit}: pads play their own sounds ({t:?} unknown)")),
        }
    }
    if let Some(t) = r.text("keys_play") {
        match KeysPlay::from_word(t.trim()) {
            Some(k) => p.set_keys_play(Some(k)),
            None => r.notes.push(format!(
                "{kit}: keys play by what the kit holds ({t:?} unknown)"
            )),
        }
    }
    for i in 0..PADS {
        let Some((pad, missing)) = read_pad(r, &format!("pad.{i}"), &|n| source(&p, n)) else {
            continue;
        };
        let Some(pad) = pad else {
            if missing > 0 {
                r.notes.push(format!(
                    "{kit}: pad {} left out (its sounds are missing)",
                    i + 1
                ));
            }
            continue;
        };
        let name = pad.name.clone();
        match p.set_pad(i, Some(pad), None) {
            Ok(()) if missing > 0 => r.notes.push(format!(
                "{kit}: pad {} ({name}) lost {missing} layer(s) (their sounds are missing)",
                i + 1
            )),
            Ok(()) => {}
            Err(e) => r
                .notes
                .push(format!("{kit}: pad {} ({name}) left out ({e})", i + 1)),
        }
    }
    // The takes kept on the Sample page (a kit saved before them has
    // none).
    let takes = r
        .get::<usize>("takes")
        .unwrap_or(0)
        .min(crate::model::MAX_TAKES);
    for i in 0..takes {
        match read_pad(r, &format!("take.{i}"), &|n| source(&p, n)) {
            Some((Some(t), _)) => {
                let name = t.name.clone();
                if let Err(e) = p.add_take(t) {
                    r.notes
                        .push(format!("{kit}: take {} ({name}) left out ({e})", i + 1));
                }
            }
            Some((None, _)) => r.notes.push(format!(
                "{kit}: take {} left out (its sound is missing)",
                i + 1
            )),
            None => {}
        }
    }
    // Scenes A and B, after the pads (whose sounds they share).
    for k in 0..p.scenes.len() {
        if r.text(&format!("scene.{k}")).is_none() {
            continue;
        }
        let mut pads = vec![None; PADS];
        let mut lost = 0;
        for (i, slot) in pads.iter_mut().enumerate() {
            match read_pad(r, &format!("scene.{k}.pad.{i}"), &|n| source(&p, n)) {
                Some((Some(pad), _)) if p.check_pad(&pad).is_ok() => *slot = Some(pad),
                Some(_) => lost += 1,
                None => {}
            }
        }
        if lost > 0 {
            r.notes.push(format!(
                "{kit}: scene {} lost {lost} pad(s) (their sounds are missing)",
                ["A", "B"][k]
            ));
        }
        p.scenes[k] = Some(crate::scene::Scene::from_pads(pads));
    }
    p.clear_history();
    p
}

/// The pad written at `at`, if there is one there: with the layers whose
/// sounds `source` has (None if it has none of them), and how many it
/// had to leave out.
fn read_pad(
    r: &mut Reader,
    at: &str,
    source: &dyn Fn(Option<usize>) -> Option<Source>,
) -> Option<(Option<Pad>, usize)> {
    let n = r.get::<usize>(&format!("{at}.layers"))?;
    let mut layers = Vec::new();
    let mut missing = 0;
    for j in 0..n.min(MAX_LAYERS) {
        let la = format!("{at}.layer.{j}");
        let Some(s) = source(r.get(&format!("{la}.source"))) else {
            missing += 1;
            continue;
        };
        let mut l = Layer::new(Region::whole(&s));
        r.scope(&la, |r| visit_layer(r, &mut l));
        layers.push(l);
    }
    let Some(first) = layers.first().cloned() else {
        return Some((None, missing));
    };
    let mut pad = Pad::new("", first);
    pad.layers = layers;
    r.scope(at, |r| visit_pad(r, &mut pad));
    Some((Some(pad), missing))
}

fn one_line(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

// ------------------------------------------------------------ the fields

/// A value that goes in a line as it reads back.
trait Value: Copy + Display + FromStr {
    fn ok(&self) -> bool {
        true
    }
}
impl Value for u8 {}
impl Value for u16 {}
impl Value for u32 {}
impl Value for u64 {}
impl Value for i32 {}
impl Value for usize {}
impl Value for f32 {
    fn ok(&self) -> bool {
        self.is_finite()
    }
}
impl Value for f64 {
    fn ok(&self) -> bool {
        self.is_finite()
    }
}

/// Writing and reading walk the same fields ([`visit_pad`] and the rest),
/// so the two can't drift apart.
trait Fields {
    fn num<T: Value>(&mut self, k: &str, v: &mut T);
    fn flag(&mut self, k: &str, v: &mut bool);
    fn text_field(&mut self, k: &str, v: &mut String);
    fn word<T: Copy + PartialEq>(&mut self, k: &str, v: &mut T, words: &[(&'static str, T)]);
    fn list<T: Value>(&mut self, k: &str, v: &mut Vec<T>);
    /// An optional number: `-` when there is none.
    fn opt_num<T: Value>(&mut self, k: &str, v: &mut Option<T>);
    /// An optional group: `k = yes` and its fields under `k.`, or `k = no`.
    fn opt<T: Clone>(
        &mut self,
        k: &str,
        v: &mut Option<T>,
        default: T,
        inner: impl FnOnce(&mut Self, &mut T),
    );
    fn scope(&mut self, k: &str, inner: impl FnOnce(&mut Self));
    /// Reading a text (else writing one).
    fn reading(&self) -> bool;
}

struct Writer {
    out: String,
    at: String,
    ids: HashMap<SourceId, usize>,
}

impl Writer {
    fn line(&mut self, k: &str, v: impl Display) {
        self.out.push_str(&format!("{}{k} = {v}\n", self.at));
    }
}

impl Fields for Writer {
    fn reading(&self) -> bool {
        false
    }
    fn num<T: Value>(&mut self, k: &str, v: &mut T) {
        self.line(k, *v);
    }
    fn flag(&mut self, k: &str, v: &mut bool) {
        self.line(k, if *v { "yes" } else { "no" });
    }
    fn text_field(&mut self, k: &str, v: &mut String) {
        self.line(k, one_line(v));
    }
    fn word<T: Copy + PartialEq>(&mut self, k: &str, v: &mut T, words: &[(&'static str, T)]) {
        self.line(k, word_of(*v, words));
    }
    fn list<T: Value>(&mut self, k: &str, v: &mut Vec<T>) {
        let s: Vec<String> = v.iter().map(T::to_string).collect();
        self.line(k, s.join(" "));
    }
    fn opt_num<T: Value>(&mut self, k: &str, v: &mut Option<T>) {
        match v {
            Some(x) => self.line(k, *x),
            None => self.line(k, "-"),
        }
    }
    fn opt<T: Clone>(
        &mut self,
        k: &str,
        v: &mut Option<T>,
        _: T,
        inner: impl FnOnce(&mut Self, &mut T),
    ) {
        match v {
            Some(x) => {
                self.line(k, "yes");
                self.scope(k, |w| inner(w, x));
            }
            None => self.line(k, "no"),
        }
    }
    fn scope(&mut self, k: &str, inner: impl FnOnce(&mut Self)) {
        let len = self.at.len();
        self.at.push_str(k);
        self.at.push('.');
        inner(self);
        self.at.truncate(len);
    }
}

struct Reader<'a> {
    map: &'a HashMap<String, String>,
    at: String,
    notes: Vec<String>,
}

impl Reader<'_> {
    fn text(&self, k: &str) -> Option<String> {
        self.map.get(&format!("{}{k}", self.at)).cloned()
    }
    fn get<T: Value>(&self, k: &str) -> Option<T> {
        self.text(k)?.parse::<T>().ok().filter(T::ok)
    }
}

impl Fields for Reader<'_> {
    fn reading(&self) -> bool {
        true
    }
    fn num<T: Value>(&mut self, k: &str, v: &mut T) {
        if let Some(x) = self.get(k) {
            *v = x;
        }
    }
    fn flag(&mut self, k: &str, v: &mut bool) {
        match self.text(k).as_deref() {
            Some("yes") => *v = true,
            Some("no") => *v = false,
            _ => {}
        }
    }
    fn text_field(&mut self, k: &str, v: &mut String) {
        if let Some(t) = self.text(k) {
            *v = t;
        }
    }
    fn word<T: Copy + PartialEq>(&mut self, k: &str, v: &mut T, words: &[(&'static str, T)]) {
        if let Some(x) = self.text(k).and_then(|t| from_word(&t, words)) {
            *v = x;
        }
    }
    fn list<T: Value>(&mut self, k: &str, v: &mut Vec<T>) {
        if let Some(t) = self.text(k) {
            *v = t
                .split_whitespace()
                .filter_map(|x| x.parse::<T>().ok().filter(T::ok))
                .collect();
        }
    }
    fn opt_num<T: Value>(&mut self, k: &str, v: &mut Option<T>) {
        match self.text(k).as_deref() {
            Some("-") => *v = None,
            Some(t) => {
                if let Some(x) = t.parse::<T>().ok().filter(T::ok) {
                    *v = Some(x);
                }
            }
            None => {}
        }
    }
    fn opt<T: Clone>(
        &mut self,
        k: &str,
        v: &mut Option<T>,
        default: T,
        inner: impl FnOnce(&mut Self, &mut T),
    ) {
        match self.text(k).as_deref() {
            Some("yes") => {
                let mut x = v.clone().unwrap_or(default);
                self.scope(k, |r| inner(r, &mut x));
                *v = Some(x);
            }
            Some("no") => *v = None,
            _ => {}
        }
    }
    fn scope(&mut self, k: &str, inner: impl FnOnce(&mut Self)) {
        let len = self.at.len();
        self.at.push_str(k);
        self.at.push('.');
        inner(self);
        self.at.truncate(len);
    }
}

// ------------------------------------------------------------ the words

fn word_of<T: Copy + PartialEq>(v: T, words: &[(&'static str, T)]) -> &'static str {
    words.iter().find(|(_, w)| *w == v).map_or("?", |(s, _)| s)
}

fn from_word<T: Copy>(s: &str, words: &[(&str, T)]) -> Option<T> {
    words.iter().find(|(w, _)| *w == s).map(|(_, v)| *v)
}

const MEMORY_RULES: &[(&str, MemoryRule)] = &[
    ("automatic", MemoryRule::Automatic),
    ("keep", MemoryRule::Keep),
    ("stream", MemoryRule::Stream),
];
const GRAIN_MODES: &[(&str, GrainMode)] = &[
    ("cloud", GrainMode::Cloud),
    ("stretch", GrainMode::Stretch),
    ("repeat", GrainMode::Repeat),
    ("tone", GrainMode::Tone),
];
const ROUTE_FROMS: &[(&str, RouteFrom)] = &[
    ("off", RouteFrom::Off),
    ("velocity", RouteFrom::Velocity),
    ("pressure", RouteFrom::Pressure),
    ("key", RouteFrom::Key),
];
const PLAY_MODES: &[(&str, PlayMode)] = &[
    ("one-shot", PlayMode::OneShot),
    ("gate", PlayMode::Gate),
    ("toggle", PlayMode::Toggle),
    ("loop", PlayMode::Loop),
    ("granular", PlayMode::Granular),
];
const LOOP_MODES: &[(&str, LoopMode)] = &[
    ("forward", LoopMode::Forward),
    ("ping-pong", LoopMode::PingPong),
];
const CURVES: &[(&str, FadeCurve)] = &[
    ("linear", FadeCurve::Linear),
    ("log", FadeCurve::Log),
    ("exp", FadeCurve::Exp),
];
const PICKS: &[(&str, ChannelPick)] = &[
    ("stereo", ChannelPick::Stereo),
    ("mono", ChannelPick::MonoSum),
    ("left", ChannelPick::Left),
    ("right", ChannelPick::Right),
];
const WARP_METHODS: &[(&str, WarpMethod)] = &[
    ("stretch", WarpMethod::Stretch),
    ("repitch", WarpMethod::Repitch),
];
const CHOP_MODES: &[(&str, ChopMode)] = &[
    ("transient", ChopMode::Transient),
    ("grid", ChopMode::Grid),
    ("beat", ChopMode::Beat),
    ("manual", ChopMode::Manual),
    ("silence", ChopMode::Silence),
    ("pitch", ChopMode::Pitch),
];
const SELECTS: &[(&str, LayerSelect)] = &[
    ("all", LayerSelect::All),
    ("cycle", LayerSelect::Cycle),
    ("random", LayerSelect::Random),
];
const FILTERS: &[(&str, FilterKind)] = &[
    ("off", FilterKind::Off),
    ("low-pass", FilterKind::LowPass),
    ("high-pass", FilterKind::HighPass),
    ("band-pass", FilterKind::BandPass),
    ("notch", FilterKind::Notch),
    ("ladder", FilterKind::Ladder),
    ("vowel", FilterKind::Vowel),
    ("comb", FilterKind::Comb),
    ("peak", FilterKind::Peak),
];
const PRESSURE: &[(&str, PressureTarget)] = &[
    ("off", PressureTarget::Off),
    ("level", PressureTarget::Level),
    ("pitch", PressureTarget::Pitch),
    ("filter", PressureTarget::Filter),
    ("grain-density", PressureTarget::GrainDensity),
    ("grain-size", PressureTarget::GrainSize),
    ("grain-position", PressureTarget::GrainPosition),
    ("grain-spray", PressureTarget::GrainSpray),
];
const LEVELS: &[(&str, Levels)] = &[
    ("velocity", Levels::Velocity),
    ("tune", Levels::Tune),
    ("cutoff", Levels::Cutoff),
    ("decay", Levels::Decay),
    ("start", Levels::Start),
];
/// The grain window's shape, its number kept beside it.
#[derive(Clone, Copy, PartialEq)]
enum WindowKind {
    Hann,
    Tukey,
    Trapezoid,
    Exponential,
    Shape,
}
const WINDOWS: &[(&str, WindowKind)] = &[
    ("hann", WindowKind::Hann),
    ("tukey", WindowKind::Tukey),
    ("trapezoid", WindowKind::Trapezoid),
    ("exponential", WindowKind::Exponential),
    ("shape", WindowKind::Shape),
];
const SPRAY_SHAPES: &[(&str, GrainSprayShape)] = &[
    ("even", GrainSprayShape::Even),
    ("peaked", GrainSprayShape::Peaked),
];
const MOTION_TARGETS: &[(&str, MotionTarget)] = &[
    ("off", MotionTarget::Off),
    ("position", MotionTarget::Position),
    ("size", MotionTarget::Size),
    ("density", MotionTarget::Density),
    ("pitch", MotionTarget::Pitch),
    ("spray", MotionTarget::Spray),
    ("cutoff", MotionTarget::Cutoff),
];
const GRAIN_FILTERS: &[(&str, GrainFilterKind)] = &[
    ("off", GrainFilterKind::Off),
    ("low", GrainFilterKind::Low),
    ("band", GrainFilterKind::Band),
    ("high", GrainFilterKind::High),
];
const GRAIN_QUALITIES: &[(&str, GrainQuality)] = &[
    ("clean", GrainQuality::Clean),
    ("tape", GrainQuality::Tape),
    ("lofi", GrainQuality::LoFi),
];
const PAD_LFO_TARGETS: &[(&str, LfoTarget)] = &[
    ("off", LfoTarget::Off),
    ("pitch", LfoTarget::Pitch),
    ("cutoff", LfoTarget::Cutoff),
    ("level", LfoTarget::Level),
    ("pan", LfoTarget::Pan),
];
const LFO_SHAPES: &[(&str, LfoShape)] = &[
    ("sine", LfoShape::Sine),
    ("triangle", LfoShape::Triangle),
    ("saw_up", LfoShape::SawUp),
    ("saw_down", LfoShape::SawDown),
    ("square", LfoShape::Square),
    ("hold", LfoShape::Hold),
    ("drift", LfoShape::Drift),
];

fn pads_play_text(p: PadsPlay) -> String {
    match p {
        PadsPlay::Pads => "pads".into(),
        PadsPlay::Keys { from } => format!("keys {from}"),
        PadsPlay::Levels { pad, by } => format!("levels {pad} {}", word_of(by, LEVELS)),
    }
}

fn pads_play_from(t: &str) -> Option<PadsPlay> {
    let w: Vec<&str> = t.split_whitespace().collect();
    match w.as_slice() {
        ["pads"] => Some(PadsPlay::Pads),
        ["keys", from] => Some(PadsPlay::Keys {
            from: from.parse().ok()?,
        }),
        ["levels", pad, by] => Some(PadsPlay::Levels {
            pad: pad.parse().ok()?,
            by: from_word(by, LEVELS)?,
        }),
        _ => None,
    }
}

// ------------------------------------------------------------ the walks
//
// Each takes its struct apart field by field, so a field added to the
// model doesn't build until it is saved here too.

fn visit_envelope<F: Fields>(f: &mut F, a: &mut Ahdsr) {
    let Ahdsr {
        attack_ms,
        hold_ms,
        decay_ms,
        sustain,
        release_ms,
    } = a;
    f.num("attack_ms", attack_ms);
    f.num("hold_ms", hold_ms);
    f.num("decay_ms", decay_ms);
    f.num("sustain", sustain);
    f.num("release_ms", release_ms);
}

fn visit_grain<F: Fields>(f: &mut F, g: &mut GrainParams) {
    let GrainParams {
        position,
        spray,
        size_ms,
        density,
        pitch,
        pitch_spray,
        scale,
        scan,
        window,
        reverse,
        spread,
        width,
        gain,
        // A Stretch region's comes from its warp tempo as it plays.
        scan_tempo: _,
        sync,
        timing,
        size_spray,
        level_spray,
        spray_shape,
        lfo,
        env,
        filter,
        quality,
        align,
    } = g;
    f.num("position", position);
    f.num("spray", spray);
    f.num("size_ms", size_ms);
    f.num("density", density);
    f.num("pitch", pitch);
    f.num("pitch_spray", pitch_spray);
    f.num("scale", scale);
    f.num("scan", scan);
    let (mut kind, mut shape) = match *window {
        GrainWindow::Hann => (WindowKind::Hann, 0.0),
        GrainWindow::Tukey { taper } => (WindowKind::Tukey, taper),
        GrainWindow::Trapezoid { ramp } => (WindowKind::Trapezoid, ramp),
        GrainWindow::Exponential { decay } => (WindowKind::Exponential, decay),
        GrainWindow::Shape { shape } => (WindowKind::Shape, shape),
    };
    f.word("window", &mut kind, WINDOWS);
    f.num("window_shape", &mut shape);
    *window = match kind {
        WindowKind::Hann => GrainWindow::Hann,
        WindowKind::Tukey => GrainWindow::Tukey { taper: shape },
        WindowKind::Trapezoid => GrainWindow::Trapezoid { ramp: shape },
        WindowKind::Exponential => GrainWindow::Exponential { decay: shape },
        WindowKind::Shape => GrainWindow::Shape { shape },
    };
    f.num("reverse", reverse);
    f.num("spread", spread);
    // Saves before Width (step 21) open with it at 1, as recorded.
    f.num("width", width);
    f.num("gain", gain);
    // Saves before random timing open at the default (a little random).
    f.num("timing", timing);
    // Saves before variation open with none (as they played).
    f.num("size_spray", size_spray);
    f.num("level_spray", level_spray);
    f.word("spray_shape", spray_shape, SPRAY_SHAPES);
    // Saves before movement open with it off.
    f.scope("lfo", |f| {
        let GrainLfo {
            shape,
            rate_hz,
            beats,
            target,
            depth,
        } = lfo;
        f.word("shape", shape, LFO_SHAPES);
        f.num("rate_hz", rate_hz);
        f.opt_num("beats", beats);
        f.word("target", target, MOTION_TARGETS);
        f.num("depth", depth);
    });
    f.scope("env", |f| {
        let GrainEnv {
            attack_ms,
            decay_ms,
            sustain,
            target,
            depth,
        } = env;
        f.num("attack_ms", attack_ms);
        f.num("decay_ms", decay_ms);
        f.num("sustain", sustain);
        f.word("target", target, MOTION_TARGETS);
        f.num("depth", depth);
    });
    // Saves before the grain filter open with it off.
    f.scope("filter", |f| {
        let GrainFilter {
            kind,
            cutoff_hz,
            resonance,
            spray,
        } = filter;
        f.word("kind", kind, GRAIN_FILTERS);
        f.num("cutoff_hz", cutoff_hz);
        f.num("resonance", resonance);
        f.num("spray", spray);
    });
    // Saves before quality modes open Clean.
    f.word("quality", quality, GRAIN_QUALITIES);
    // Steady stretch (step 19), written only when on, so a kit without it
    // saves as before; saves before it open with it off, and an older
    // build plays the layer without it.
    if f.reading() || *align {
        f.flag("align", align);
    }
    let none = TempoSync {
        frames_per_beat: 22_050.0,
        grains_per_beat: None,
        size_beats: None,
    };
    f.opt("sync", sync, none, |f, t| {
        let TempoSync {
            frames_per_beat,
            grains_per_beat,
            size_beats,
        } = t;
        f.num("frames_per_beat", frames_per_beat);
        f.opt_num("grains_per_beat", grains_per_beat);
        f.opt_num("size_beats", size_beats);
    });
}

fn visit_master<F: Fields>(f: &mut F, m: &mut MasterFx) {
    let MasterFx { mix, grain } = m;
    f.num("mix", mix);
    f.scope("grain", |f| visit_grain(f, grain));
}

/// A region, but for its source (the layer's `source` line).
fn visit_region<F: Fields>(f: &mut F, r: &mut Region) {
    let Region {
        source: _,
        start,
        end,
        sustain_loop,
        fade_in,
        fade_out,
        gain_db,
        reverse,
        channels,
        tune_cents,
        mode,
        grain,
        grain_mode,
        grain_keys,
        grain_glide_ms,
        grain_routes,
        warp,
        slices,
        slice_sets,
    } = r;
    f.num("start", start);
    f.num("end", end);
    let open = Loop {
        start: *start,
        end: *end,
        crossfade: 0,
        mode: LoopMode::Forward,
    };
    f.opt("loop", sustain_loop, open, |f, l| {
        let Loop {
            start,
            end,
            crossfade,
            mode,
        } = l;
        f.num("start", start);
        f.num("end", end);
        f.num("crossfade", crossfade);
        f.word("mode", mode, LOOP_MODES);
    });
    for (k, fade) in [("fade_in", fade_in), ("fade_out", fade_out)] {
        f.scope(k, |f| {
            let Fade { frames, curve } = fade;
            f.num("frames", frames);
            f.word("curve", curve, CURVES);
        });
    }
    f.num("gain_db", gain_db);
    f.flag("reverse", reverse);
    f.word("channels", channels, PICKS);
    f.num("tune_cents", tune_cents);
    f.word("mode", mode, PLAY_MODES);
    // Saves before grain modes open as clouds.
    f.word("grain_mode", grain_mode, GRAIN_MODES);
    f.scope("grain", |f| visit_grain(f, grain));
    // Saves before key tracking open with the keys moving the pitch alone.
    f.scope("grain_keys", |f| {
        let GrainKeys { size, scan } = grain_keys;
        f.flag("size", size);
        f.flag("scan", scan);
    });
    f.num("grain_glide_ms", grain_glide_ms);
    // Step 17c: the grain routes, written only when one is set (so a kit
    // without them saves as before); a project with them needs
    // `grain-routes` ([`has_grain_routes`]), so an older build refuses it.
    if f.reading() || !grain_routes.is_off() {
        for (i, route) in grain_routes.0.iter_mut().enumerate() {
            f.scope(&format!("grain_route.{i}"), |f| {
                let GrainRoute { from, to, depth } = route;
                f.word("from", from, ROUTE_FROMS);
                let mut n = *to as u8;
                f.num("to", &mut n);
                *to = GrainField::of(n).unwrap_or(*to);
                f.num("depth", depth);
                *depth = depth.clamp(*ROUTE_DEPTH.start(), *ROUTE_DEPTH.end());
            });
        }
    }
    f.opt("warp", warp, Warp::new(120.0), |f, w| {
        let Warp { bpm, method, pins } = w;
        f.num("bpm", bpm);
        f.word("method", method, WARP_METHODS);
        let mut frames: Vec<u64> = pins.iter().map(|p| p.frame).collect();
        let mut beats: Vec<f64> = pins.iter().map(|p| p.beat).collect();
        f.list("pin_frames", &mut frames);
        f.list("pin_beats", &mut beats);
        *pins = frames
            .into_iter()
            .zip(beats)
            .map(|(frame, beat)| Pin { frame, beat })
            .collect();
    });
    // R4: a sliced region's boundaries (an older build plays it whole).
    f.list("slices", slices);
    // R4 part 5: its slices' own settings, a list each, by slice number
    // (`slice_sets = no` when none has any; an older build skips them).
    let mut lists = (!slice_sets.is_empty()).then(|| SliceLists::of(slice_sets));
    f.opt("slice_sets", &mut lists, SliceLists::default(), |f, l| {
        f.list("tune_st", &mut l.tune_st);
        f.list("level_db", &mut l.level_db);
        f.list("reverse", &mut l.reverse);
        f.list("cutoff_hz", &mut l.cutoff_hz);
        f.list("fade_out_ms", &mut l.fade_out_ms);
        f.list("to_end", &mut l.to_end);
    });
    *slice_sets = lists.map(|l| l.sets()).unwrap_or_default();
}

/// A region's [`SliceSet`]s as one list a setting, for the text: a flag
/// is 0 or 1, and a cutoff or fade the region's own is 0 or -1.
#[derive(Clone, Debug, Default)]
struct SliceLists {
    tune_st: Vec<i32>,
    level_db: Vec<f32>,
    reverse: Vec<u8>,
    cutoff_hz: Vec<f32>,
    fade_out_ms: Vec<f32>,
    to_end: Vec<u8>,
}

impl SliceLists {
    fn of(sets: &[SliceSet]) -> SliceLists {
        SliceLists {
            tune_st: sets.iter().map(|s| i32::from(s.tune_st)).collect(),
            level_db: sets.iter().map(|s| s.level_db).collect(),
            reverse: sets.iter().map(|s| u8::from(s.reverse)).collect(),
            cutoff_hz: sets.iter().map(|s| s.cutoff_hz.unwrap_or(0.0)).collect(),
            fade_out_ms: sets.iter().map(|s| s.fade_out_ms.unwrap_or(-1.0)).collect(),
            to_end: sets.iter().map(|s| u8::from(s.to_end)).collect(),
        }
    }

    /// The settings back: as many as the longest list, a missing or
    /// unusable number at its default (the region's check refuses the
    /// rest).
    fn sets(&self) -> Vec<SliceSet> {
        let n = [
            self.tune_st.len(),
            self.level_db.len(),
            self.reverse.len(),
            self.cutoff_hz.len(),
            self.fade_out_ms.len(),
            self.to_end.len(),
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
        .min(MAX_SLICES);
        let d = SliceSet::DEFAULT;
        (0..n)
            .map(|i| SliceSet {
                tune_st: self
                    .tune_st
                    .get(i)
                    .map_or(d.tune_st, |&t| t.clamp(-128, 127) as i8),
                level_db: self.level_db.get(i).copied().unwrap_or(d.level_db),
                reverse: self.reverse.get(i).is_some_and(|&x| x != 0),
                cutoff_hz: self.cutoff_hz.get(i).copied().filter(|&hz| hz > 0.0),
                fade_out_ms: self.fade_out_ms.get(i).copied().filter(|&ms| ms >= 0.0),
                to_end: self.to_end.get(i).is_some_and(|&x| x != 0),
            })
            .collect()
    }
}

/// A layer, but for its region's source.
fn visit_layer<F: Fields>(f: &mut F, l: &mut Layer) {
    let Layer {
        region,
        vel_lo,
        vel_hi,
        level_db,
        pan,
        tune_cents,
    } = l;
    f.scope("region", |f| visit_region(f, region));
    f.num("vel_lo", vel_lo);
    f.num("vel_hi", vel_hi);
    f.num("level_db", level_db);
    f.num("pan", pan);
    f.num("tune_cents", tune_cents);
}

/// A pad, but for its layers.
fn visit_pad<F: Fields>(f: &mut F, p: &mut Pad) {
    let Pad {
        name,
        layers: _,
        select,
        polyphony,
        mute_group,
        chokes,
        links,
        latch,
        amp,
        filter,
        filter_bypass,
        filter_env,
        vel_to_level,
        vel_to_start,
        level_db,
        pan,
        tune_cents,
        pressure,
        keys,
        wow,
        key_fade,
        vel_fade,
        vintage,
        slice,
        lfo,
        pitch_env,
        vel_to_cutoff,
        key_track,
        vel_to_env,
        vel_to_attack,
        cutoff_random,
        res_random,
        vel_to_pitch,
        mono,
        kind,
        on_launch,
    } = p;
    f.text_field("name", name);
    f.word("select", select, SELECTS);
    f.num("polyphony", polyphony);
    f.opt_num("mute_group", mute_group);
    f.list("chokes", chokes);
    f.list("links", links);
    f.flag("latch", latch);
    f.scope("amp", |f| visit_envelope(f, amp));
    f.scope("filter", |f| {
        let Filter {
            kind,
            poles,
            cutoff_hz,
            resonance,
            env_octaves,
            drive_db,
        } = filter;
        f.word("kind", kind, FILTERS);
        f.num("poles", poles);
        f.num("cutoff_hz", cutoff_hz);
        f.num("resonance", resonance);
        f.num("env_octaves", env_octaves);
        f.num("drive_db", drive_db);
    });
    f.scope("filter_env", |f| visit_envelope(f, filter_env));
    // Saves before the filter gap plan's F5 open with the filter on.
    f.flag("filter_bypass", filter_bypass);
    f.num("vel_to_level", vel_to_level);
    f.num("vel_to_start", vel_to_start);
    f.num("level_db", level_db);
    f.num("pan", pan);
    f.num("tune_cents", tune_cents);
    f.scope("pressure", |f| {
        let PressureRoute { target, depth } = pressure;
        f.word("target", target, PRESSURE);
        f.num("depth", depth);
    });
    let full = Keys {
        lo: 0,
        hi: 127,
        root: 60,
    };
    f.opt("keys", keys, full, |f, k| {
        let Keys { lo, hi, root } = k;
        f.num("lo", lo);
        f.num("hi", hi);
        f.num("root", root);
    });
    f.num("wow", wow);
    f.num("key_fade", key_fade);
    f.num("vel_fade", vel_fade);
    f.flag("vintage", vintage);
    f.num("slice", slice);
    // Saves before sampler R5 part 4 open with no LFO, no pitch envelope
    // and velocity on neither.
    f.scope("lfo", |f| {
        let PadLfo {
            shape,
            rate_hz,
            beats,
            target,
            depth,
            retrig,
        } = lfo;
        f.word("shape", shape, LFO_SHAPES);
        f.num("rate_hz", rate_hz);
        f.opt_num("beats", beats);
        f.word("target", target, PAD_LFO_TARGETS);
        f.num("depth", depth);
        f.flag("retrig", retrig);
    });
    f.scope("pitch_env", |f| {
        let PitchEnv {
            semitones,
            decay_ms,
        } = pitch_env;
        f.num("semitones", semitones);
        f.num("decay_ms", decay_ms);
    });
    f.num("vel_to_cutoff", vel_to_cutoff);
    // Saves before the filter gap plan's F3 open with none of these.
    f.num("key_track", key_track);
    f.num("vel_to_env", vel_to_env);
    f.num("vel_to_attack", vel_to_attack);
    f.num("cutoff_random", cutoff_random);
    f.num("res_random", res_random);
    f.num("vel_to_pitch", vel_to_pitch);
    f.scope("mono", |f| {
        let Mono {
            on,
            legato,
            glide_ms,
            glide_held,
            env_continue,
        } = mono;
        f.flag("on", on);
        f.flag("legato", legato);
        f.num("glide_ms", glide_ms);
        f.flag("glide_held", glide_held);
        f.flag("env_continue", env_continue);
    });
    visit_kind(f, kind);
    f.flag("on_launch", on_launch);
}

/// What a pad's kind is called in the text, as a word.
#[derive(Clone, Copy, PartialEq)]
enum KindWord {
    Sample,
    Instrument,
    MidiOut,
}

const KINDS: &[(&str, KindWord)] = &[
    ("sample", KindWord::Sample),
    ("instrument", KindWord::Instrument),
    ("midi_out", KindWord::MidiOut),
];

/// A pad's kind: `kind = sample`, or `kind = instrument` with `kind.engine`
/// and `kind.note`, or `kind = midi_out` with `kind.port`, `kind.channel`
/// and `kind.note`. A pad saved before kinds is a Sample pad. A note past
/// 127 or a channel outside 1 to 16 reads as the nearest that is.
fn visit_kind<F: Fields>(f: &mut F, kind: &mut PadKind) {
    let (mut word, mut engine, mut port, mut channel, mut note) = match kind {
        PadKind::Sample => (KindWord::Sample, String::new(), String::new(), 1u8, 60u8),
        PadKind::Instrument { engine, note } => (
            KindWord::Instrument,
            engine.clone(),
            String::new(),
            1,
            *note,
        ),
        PadKind::MidiOut {
            port,
            channel,
            note,
        } => (
            KindWord::MidiOut,
            String::new(),
            port.clone(),
            *channel,
            *note,
        ),
    };
    f.word("kind", &mut word, KINDS);
    match word {
        KindWord::Sample => {}
        KindWord::Instrument => f.scope("kind", |f| {
            f.text_field("engine", &mut engine);
            f.num("note", &mut note);
        }),
        KindWord::MidiOut => f.scope("kind", |f| {
            f.text_field("port", &mut port);
            f.num("channel", &mut channel);
            f.num("note", &mut note);
        }),
    }
    let note = note.min(127);
    *kind = match word {
        KindWord::Sample => PadKind::Sample,
        KindWord::Instrument => PadKind::Instrument { engine, note },
        KindWord::MidiOut => PadKind::MidiOut {
            port,
            channel: channel.clamp(1, 16),
            note,
        },
    };
}
