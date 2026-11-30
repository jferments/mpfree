//! What the pad player keeps between starts (docs/dev/design/storage-spec.md):
//! the Prefs rows that are settings, the metronome and the Looper's input
//! and level, as the store's "app" settings, and every control found with
//! Map controls or the button guide, as its "map" settings. These are the
//! system's settings, the same whichever project is open. The Synth tab's
//! options and the arp are the song's: they go in the project
//! (project.rs). Line input is never kept: it is off at every start.
//!
//! [`App::restore`] runs once at start, before the sound starts (the audio
//! buffer is one of the settings). After that, Prefs and the mapper mark the
//! state changed, and the audio loop asks [`App::take_saves`] a few times a
//! second; it hands the store only what changed, and the store's own thread
//! writes it.

use super::mapper::{Code, Job, Mark, CONTROLS};
use super::{App, Curve};
use mpfree_arp::LatchMode;
use mpfree_store::Settings;

pub const APP: &str = "app";
pub const MAP: &str = "map";
/// The arp's owner name in the store, and its pattern library file there
/// (the patterns Save keeps and the owner's own scales).
pub const ARP: &str = "arp";
pub const ARP_PATTERNS: &str = "patterns.txt";
/// The owner's own phrases, a library file beside the patterns. A file of
/// its own, so a start of an older MPFree, which reads a phrase line as a
/// bad pattern and then leaves the whole file unused, still has the
/// patterns, and its Save never writes over the phrases.
pub const ARP_PHRASES: &str = "phrases.txt";
/// The Dev tab's Touch page keeps its tuning as these settings
/// (`mpfree_touch::tuning::Tuning::to_pairs`).
pub const TOUCH: &str = "touch";
/// The browser's owner name in the store, and its Recent and Favourites
/// there (docs/dev/design/browser.md).
pub const BROWSER: &str = "browser";
pub const BROWSER_LISTS: &str = "lists.txt";
/// The SD card's owner name in the store, and each card's last Test SD
/// card results there (the SD card plan's B4c, `card_test::Kept`).
pub const SD_CARD: &str = "sd-card";
pub const SD_CARD_TESTS: &str = "tests.txt";

/// A control's key in the "map" settings: its name in lower case, words
/// joined by "-" ("PAD BANK A/E" is pad-bank-a-e).
pub fn control_key(name: &str) -> String {
    match name {
        "-" => "minus".to_string(),
        "+" => "plus".to_string(),
        _ => name
            .to_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join("-"),
    }
}

fn curve_key(c: Curve) -> &'static str {
    match c {
        Curve::Soft => "soft",
        Curve::Linear => "linear",
        Curve::Hard => "hard",
        Curve::Custom(_) => "custom",
    }
}

fn code_text(c: Code) -> String {
    match c {
        Code::Button(n) => format!("button {n}"),
        Code::Cc(n) => format!("cc {n}"),
    }
}

fn parse_code(v: &str) -> Option<Code> {
    let (kind, n) = v.split_once(' ')?;
    let n = n.trim().parse::<u8>().ok().filter(|&n| n < 128)?;
    match kind {
        "button" => Some(Code::Button(n)),
        "cc" => Some(Code::Cc(n)),
        _ => None,
    }
}

impl App {
    /// The "app" settings: the Prefs rows that are kept.
    pub fn app_settings(&self) -> Settings {
        let s = &self.settings;
        let mut out = Settings::default();
        out.set_str("pad-curve", curve_key(s.curve));
        out.set_i64("screen-velocity", s.screen_velocity as i64);
        out.set_str(
            "latch-keeps-pads",
            match s.latch_mode {
                LatchMode::Toggle => "toggle",
                LatchMode::Add => "add",
                _ => "replace",
            },
        );
        out.set_bool("sustain-pedal-latches", s.pedal_latches);
        out.set_bool("quick-advance", s.quick_advance);
        out.set_i64("audio-buffer", s.periods as i64);
        out.set_bool("developer-tools", s.debug_mode);
        out.set_bool("midi-cv-out", s.sends_midi);
        out.set_str("sound-cores", s.sound_cores.name());
        out.set_i64("loop-memory", i64::from(s.loop_memory.minutes()));
        out.set_bool("metronome", s.metronome);
        out.set_str(
            "tempo-follows",
            if s.tempo_follows_free {
                "free loops"
            } else {
                "song"
            },
        );
        out.set_i64("metronome-level", i64::from(s.metronome_db));
        out.set_i64("half-level", i64::from(s.half_level));
        out.set_bool("timing-strip", s.timing_strip);
        out.set_str(
            "xy-pad",
            crate::play_page::XY_CHOICES[s.xy_effect.map_or(0, |k| k + 1)],
        );
        out.set_i64("audio-memory", i64::from(s.audio_memory.seconds()));
        out.set_bool("stream-audio", s.stream_audio);
        out.set_bool("stream-pads", s.stream_pads);
        out.set_str("start-with", if s.open_last { "last" } else { "new" });
        out.set_str("export", s.export_mode.key());
        out.set_str(
            "export-file",
            match s.export_bits {
                mpfree_fx::Bits::I24 => "24",
                mpfree_fx::Bits::I16 => "16",
                mpfree_fx::Bits::F32 => "float",
            },
        );
        out.set_i64("export-rate", i64::from(s.export_rate));
        out.set_i64("pad-brightness", i64::from(s.pad_brightness));
        out.set_str("held-pad", s.held_pad.key());
        out.set_str("pads-show", s.pads_show.key());
        out.set_str("empty-pads", s.empty_pads.key());
        out.set_str("hints", s.hints.key());
        out.set_str("text-size", crate::access::size_key(s.text_size));
        out.set_str("control-size", crate::access::controls_key(s.control_size));
        out.set_str("contrast", s.contrast.key());
        out.set_str("drag-after", &s.drag_after.key());
        out.set_str("holds", s.holds.key());
        if s.hints_seen != crate::hints::Seen::default() {
            out.set_str("hints-seen", &s.hints_seen.text());
        }
        out.set_i64("curve-shape", i64::from(s.curve_bend.shape));
        out.set_i64("curve-softest", i64::from(s.curve_bend.softest));
        out.set_i64("curve-loudest", i64::from(s.curve_bend.loudest));
        out.set_i64("pad-threshold", i64::from(s.pad_threshold));
        out.set_str("qlink-speed", s.qlink_speed.key());
        out.set_str("wheel-speed", s.wheel_speed.key());
        out.set_str("wheel-speeds-up", s.wheel_speed_up.key());
        out.set_bool("fine-with-shift", s.fine_shift);
        out.set_i64("audition-level", i64::from(s.audition_db));
        out.set_str("metronome-sound", s.metronome_sound.key());
        out.set_str(
            "stems-by",
            match s.stems_by {
                mpfree_browser_ui::StemsBy::Track => "track",
                mpfree_browser_ui::StemsBy::Channel => "channel",
            },
        );
        // The Looper's level, and the line input's latency once it was set
        // by hand (measured with a cable). The line input itself, and so
        // what the Looper records from, is off at every start.
        out.set_i64("loop-level", s.loop_level_db.round() as i64);
        out.set_bool("loop-tempo", s.loop_tempo);
        out.set_str(
            "smart-loop-end",
            &crate::app::smart_end_name(s.smart_end).to_lowercase(),
        );
        if s.loop_latency_set {
            out.set_i64("loop-latency", i64::from(s.loop_latency));
        }
        // A built-in theme or one from the themes folder; a theme file given
        // with --theme is for that run only.
        // Kept, not on trial: a theme "Keep this theme?" still asks about
        // is never what the next start opens with.
        if self.offers_theme(self.kept_theme()) {
            out.set_str("theme", self.kept_theme());
        }
        out
    }

    /// The "map" settings: each control found ("button 73", "cc 20") or
    /// skipped, by [`control_key`]. Measured constants (SHIFT, STOP...) are
    /// not kept.
    pub fn map_settings(&self) -> Settings {
        let mut out = Settings::default();
        for (i, c) in CONTROLS.iter().enumerate() {
            let value = match (c.job, self.mapper.marks[i]) {
                (Job::Fixed(_), _) => None,
                (_, Mark::Skipped) => Some("skipped".to_string()),
                (Job::None, Mark::Found(code)) => Some(code_text(code)),
                (Job::None, Mark::Left) => None,
                (job, _) => self.map.of(job).map(|n| code_text(Code::Button(n))),
            };
            if let Some(v) = value {
                out.set_str(&control_key(c.name), &v);
            }
        }
        out
    }

    /// Puts back what was kept. Returns the lines for the log: what was
    /// used, and anything left out.
    pub fn restore(&mut self, app: &Settings, map: &Settings) -> Vec<String> {
        let mut notes = Vec::new();
        let mut skipped = Vec::new();
        let themes: Vec<String> = self.theme_choices().map(|t| t.0.to_string()).collect();
        let mut theme_gone = None;
        let s = &mut self.settings;
        for (k, v) in app.iter() {
            let ok = match k {
                // Custom takes its bend after the loop, whichever line
                // comes first.
                "pad-curve" => Curve::choices(s.curve_bend)
                    .iter()
                    .find(|&&c| curve_key(c) == v)
                    .map(|&c| s.curve = c)
                    .is_some(),
                "curve-shape" => app
                    .get_i64(k)
                    .filter(|n| (-100..=100).contains(n))
                    .map(|n| s.curve_bend.shape = n as i8)
                    .is_some(),
                "curve-softest" => app
                    .get_i64(k)
                    .filter(|n| (1..=127).contains(n))
                    .map(|n| s.curve_bend.softest = n as u8)
                    .is_some(),
                "curve-loudest" => app
                    .get_i64(k)
                    .filter(|n| (1..=127).contains(n))
                    .map(|n| s.curve_bend.loudest = n as u8)
                    .is_some(),
                "pad-threshold" => {
                    use crate::play_feel::{THRESHOLD_MAX, THRESHOLD_MIN};
                    app.get_i64(k)
                        .filter(|n| {
                            (i64::from(THRESHOLD_MIN)..=i64::from(THRESHOLD_MAX)).contains(n)
                        })
                        .map(|n| s.pad_threshold = n as u8)
                        .is_some()
                }
                "qlink-speed" => crate::play_feel::Speed::parse(v)
                    .map(|x| s.qlink_speed = x)
                    .is_some(),
                "wheel-speed" => crate::play_feel::Speed::parse(v)
                    .map(|x| s.wheel_speed = x)
                    .is_some(),
                "wheel-speeds-up" => crate::play_feel::SpeedUp::parse(v)
                    .map(|x| s.wheel_speed_up = x)
                    .is_some(),
                "fine-with-shift" => app.get_bool(k).map(|b| s.fine_shift = b).is_some(),
                "audition-level" => {
                    use crate::preview::{LEVEL_MAX_DB, LEVEL_MIN_DB};
                    app.get_i64(k)
                        .filter(|n| (LEVEL_MIN_DB as i64..=LEVEL_MAX_DB as i64).contains(n))
                        .map(|n| s.audition_db = n as i8)
                        .is_some()
                }
                "metronome-sound" => crate::time::ClickSound::parse(v)
                    .map(|c| s.metronome_sound = c)
                    .is_some(),
                "stems-by" => match v {
                    "track" => {
                        s.stems_by = mpfree_browser_ui::StemsBy::Track;
                        true
                    }
                    "channel" => {
                        s.stems_by = mpfree_browser_ui::StemsBy::Channel;
                        true
                    }
                    _ => false,
                },
                "screen-velocity" => app
                    .get_i64(k)
                    .filter(|n| (10..=127).contains(n))
                    .map(|n| s.screen_velocity = n as u8)
                    .is_some(),
                "latch-keeps-pads" => match v {
                    "replace" => Some(LatchMode::Replace),
                    "toggle" => Some(LatchMode::Toggle),
                    "add" => Some(LatchMode::Add),
                    _ => None,
                }
                .map(|m| s.latch_mode = m)
                .is_some(),
                "audio-buffer" => app
                    .get_i64(k)
                    .filter(|n| (2..=3).contains(n))
                    .map(|n| {
                        s.periods = n as u32;
                        if !s.loop_latency_set {
                            s.loop_latency = crate::looping::estimated_latency(s.periods);
                        }
                    })
                    .is_some(),
                "developer-tools" => app.get_bool(k).map(|b| s.debug_mode = b).is_some(),
                "sustain-pedal-latches" => app.get_bool(k).map(|b| s.pedal_latches = b).is_some(),
                "quick-advance" => app.get_bool(k).map(|b| s.quick_advance = b).is_some(),
                "midi-cv-out" => app.get_bool(k).map(|b| s.sends_midi = b).is_some(),
                "sound-cores" => crate::cores::SoundCores::parse(v)
                    .map(|m| s.sound_cores = m)
                    .is_some(),
                "loop-memory" => crate::looping::LoopMemory::parse(v)
                    .map(|m| s.loop_memory = m)
                    .is_some(),
                "metronome" => app.get_bool(k).map(|b| s.metronome = b).is_some(),
                "tempo-follows" => match v {
                    "song" => {
                        s.tempo_follows_free = false;
                        true
                    }
                    "free loops" => {
                        s.tempo_follows_free = true;
                        true
                    }
                    _ => false,
                },
                "metronome-level" => app
                    .get_i64(k)
                    .and_then(|n| super::METRONOME_DBS.iter().find(|&&d| i64::from(d) == n))
                    .map(|&d| s.metronome_db = d)
                    .is_some(),
                "half-level" => app
                    .get_i64(k)
                    .and_then(|n| u8::try_from(n).ok().filter(|v| (1..=127).contains(v)))
                    .map(|v| s.half_level = v)
                    .is_some(),
                "timing-strip" => app.get_bool(k).map(|b| s.timing_strip = b).is_some(),
                "xy-pad" => crate::play_page::XY_CHOICES
                    .iter()
                    .position(|c| c.eq_ignore_ascii_case(v))
                    .map(|i| s.xy_effect = i.checked_sub(1))
                    .is_some(),
                "audio-memory" => crate::audiotracks::AudioMemory::parse(v)
                    .map(|m| s.audio_memory = m)
                    .is_some(),
                "stream-audio" => app.get_bool(k).map(|b| s.stream_audio = b).is_some(),
                "stream-pads" => app.get_bool(k).map(|b| s.stream_pads = b).is_some(),
                // Dev's switch before 4e.5 switched loops on for good.
                "loops-on-tracks" => app.get_bool(k).is_some(),
                "start-with" => match v {
                    "new" => Some(false),
                    "last" => Some(true),
                    _ => None,
                }
                .map(|b| s.open_last = b)
                .is_some(),
                // Before 16 Nov the key was at-start, and a new project was
                // the default, so every save wrote "new" whether or not it
                // was chosen. Last project is the default now (Jay, round 4:
                // the pads he set were gone after a restart), so only an
                // old "last" is kept.
                "at-start" => match v {
                    "last" => {
                        s.open_last = true;
                        true
                    }
                    "new" => true,
                    _ => false,
                },
                "export" => mpfree_export::Mode::from_key(v)
                    .map(|m| s.export_mode = m)
                    .is_some(),
                "export-file" => match v {
                    "24" => Some(mpfree_fx::Bits::I24),
                    "16" => Some(mpfree_fx::Bits::I16),
                    "float" => Some(mpfree_fx::Bits::F32),
                    _ => None,
                }
                .map(|b| s.export_bits = b)
                .is_some(),
                "export-rate" => app
                    .get_i64(k)
                    .and_then(|n| {
                        crate::app::EXPORT_RATES
                            .into_iter()
                            .find(|&r| i64::from(r) == n)
                    })
                    .map(|r| s.export_rate = r)
                    .is_some(),
                "pad-brightness" => {
                    use crate::pad_look::{BRIGHTNESS_MAX, BRIGHTNESS_MIN};
                    app.get_i64(k)
                        .filter(|n| {
                            (i64::from(BRIGHTNESS_MIN)..=i64::from(BRIGHTNESS_MAX)).contains(n)
                        })
                        .map(|n| s.pad_brightness = n as u8)
                        .is_some()
                }
                "held-pad" => crate::pad_look::HeldPad::parse(v)
                    .map(|h| s.held_pad = h)
                    .is_some(),
                "pads-show" => crate::pad_look::PadsShow::parse(v)
                    .map(|p| s.pads_show = p)
                    .is_some(),
                "empty-pads" => crate::pad_look::EmptyPads::parse(v)
                    .map(|e| s.empty_pads = e)
                    .is_some(),
                "hints" => crate::hints::Hints::parse(v).map(|h| s.hints = h).is_some(),
                "text-size" => crate::access::parse_size(v)
                    .map(|z| s.text_size = z)
                    .is_some(),
                "control-size" => crate::access::parse_controls(v)
                    .map(|c| s.control_size = c)
                    .is_some(),
                "contrast" => crate::access::Contrast::parse(v)
                    .map(|c| s.contrast = c)
                    .is_some(),
                "drag-after" => crate::access::DragAfter::parse(v)
                    .map(|d| s.drag_after = d)
                    .is_some(),
                "holds" => crate::access::Holds::parse(v)
                    .map(|h| s.holds = h)
                    .is_some(),
                // Prefs redesign 3's switch, before the four ways: On was
                // Persistent, Off is Off.
                "hint-line" => app
                    .get_bool(k)
                    .map(|b| {
                        s.hints = if b {
                            crate::hints::Hints::Persistent
                        } else {
                            crate::hints::Hints::Off
                        }
                    })
                    .is_some(),
                "hints-seen" => {
                    s.hints_seen = crate::hints::Seen::parse(v);
                    true
                }
                "loop-level" => app
                    .get_i64(k)
                    .filter(|n| (-24..=6).contains(n))
                    .map(|n| s.loop_level_db = n as f32)
                    .is_some(),
                "loop-tempo" => app.get_bool(k).map(|b| s.loop_tempo = b).is_some(),
                "smart-loop-end" => crate::app::SMART_ENDS
                    .into_iter()
                    .find(|&m| crate::app::smart_end_name(m).eq_ignore_ascii_case(v))
                    .map(|m| s.smart_end = m)
                    .is_some(),
                "loop-latency" => app
                    .get_i64(k)
                    .filter(|n| (0..=4096).contains(n))
                    .map(|n| (s.loop_latency, s.loop_latency_set) = (n as u32, true))
                    .is_some(),
                // Built in, or in the themes folder (listed before restore).
                // A theme file that is gone or was left out: the default
                // theme shows, and the log says so (a fallback).
                "theme" => {
                    match themes.iter().find(|t| *t == v) {
                        Some(t) => s.theme = t.clone(),
                        None => theme_gone = Some(v.to_string()),
                    }
                    true
                }
                _ => false,
            };
            if !ok {
                skipped.push(format!("{k} = {v}"));
            }
        }
        if let Curve::Custom(_) = s.curve {
            s.curve = Curve::Custom(s.curve_bend);
        }
        if !app.is_empty() {
            let s = &self.settings;
            let on = |b: bool| if b { "on" } else { "off" };
            notes.push(format!(
                "saved settings: pad curve {}, screen velocity {}, latch {}, audio buffer {} periods, \
                 developer tools {}, theme {}, sound cores {}, loop memory {} min, metronome {} at {} dB, \
                 loop level {:+.0} dB, tempo from the first loop {}, smart loop end {}, line input latency {}, at start {}, \
                 export {} ({}, {} Hz)",
                s.curve.label(),
                s.screen_velocity,
                match s.latch_mode {
                    LatchMode::Toggle => "toggle",
                    LatchMode::Add => "add",
                    _ => "replace",
                },
                s.periods,
                on(s.debug_mode),
                s.theme,
                s.sound_cores.name(),
                s.loop_memory.minutes(),
                on(s.metronome),
                s.metronome_db,
                s.loop_level_db,
                on(s.loop_tempo),
                crate::app::smart_end_name(s.smart_end).to_lowercase(),
                if s.loop_latency_set {
                    format!("{} frames", s.loop_latency)
                } else {
                    "estimated".to_string()
                },
                if s.open_last { "the last project" } else { "a new project" },
                s.export_mode.name(),
                s.export_bits.words(),
                s.export_rate,
            ));
        }
        let (mut found, mut gone) = (0, 0);
        for (k, v) in map.iter() {
            let Some(i) = CONTROLS.iter().position(|c| control_key(c.name) == k) else {
                skipped.push(format!("{k} = {v}"));
                continue;
            };
            let job = CONTROLS[i].job;
            // A control built in since it was saved (COPY and TC, found
            // with Map controls before): its own number, or a skip, changes
            // nothing, and the next save leaves it out.
            if let Job::Fixed(n) = job {
                if v != "skipped" && parse_code(v) != Some(Code::Button(n)) {
                    skipped.push(format!("{k} = {v}"));
                }
                continue;
            }
            match (v, parse_code(v)) {
                // A known button (REC, MENU...) is on every MPC One: a skip
                // kept from before it was known must not turn it off.
                ("skipped", _) if super::ButtonMap::measured().of(job).is_some() => {}
                ("skipped", _) => {
                    self.mapper.marks[i] = Mark::Skipped;
                    gone += 1;
                }
                (_, Some(Code::Button(n))) if job != Job::None => {
                    self.map.learn(job, Some(n));
                    self.mapper.marks[i] = Mark::Found(Code::Button(n));
                    found += 1;
                }
                (_, Some(code)) if job == Job::None => {
                    self.mapper.marks[i] = Mark::Found(code);
                    found += 1;
                }
                _ => skipped.push(format!("{k} = {v}")),
            }
        }
        if !map.is_empty() {
            notes.push(format!(
                "saved buttons: {found} found, {gone} skipped ({})",
                self.map.describe()
            ));
        }
        if !skipped.is_empty() {
            notes.push(format!(
                "saved settings left out (not understood): {}",
                skipped.join(", ")
            ));
        }
        if let Some(v) = theme_gone {
            notes.push(format!(
                "theme: the saved theme {v} can't be used now (its file is gone, or was left out: \
                 see the themes lines), so the default theme shows"
            ));
            self.theme_fallbacks += 1;
        }
        // What was just read is what the store holds: nothing to save yet.
        self.saved = [self.app_settings().to_text(), self.map_settings().to_text()];
        self.save_dirty = false;
        notes
    }

    /// Something the project keeps changed outside the app's own rows (a
    /// new track's own synth, step 4c): the work counts as unsaved.
    pub fn mark_project_edit(&mut self) {
        self.project_edit = true;
    }

    /// True once after a control changed something the project keeps (a
    /// Synth tab option, the arp): the screen counts the work as unsaved.
    /// Load and New aren't edits.
    /// Cheap: the arps are compared by a number, not as text.
    pub fn take_project_edit(&mut self) -> bool {
        let arps = self.arp_fingerprint();
        let arp = std::mem::replace(&mut self.arp_seen, arps) != arps;
        std::mem::take(&mut self.project_edit) || arp
    }

    /// The settings that changed since they were last handed out, if Prefs
    /// or a control changed. Cheap when nothing did.
    pub fn take_saves(&mut self) -> Vec<(&'static str, Settings)> {
        if !self.save_dirty {
            return Vec::new();
        }
        self.save_dirty = false;
        let mut out = Vec::new();
        for (slot, (owner, settings)) in [(APP, self.app_settings()), (MAP, self.map_settings())]
            .into_iter()
            .enumerate()
        {
            let text = settings.to_text();
            if text != self.saved[slot] {
                self.saved[slot] = text;
                out.push((owner, settings));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{ButtonMap, Item, View};
    use mpfree_controller::mpc_one::button;

    #[test]
    fn keys_are_plain() {
        assert_eq!(control_key("PAD BANK A/E"), "pad-bank-a-e");
        assert_eq!(control_key("TRACK MIX / PAD MIX"), "track-mix-pad-mix");
        assert_eq!(control_key("-"), "minus");
        assert_eq!(control_key("Other 10"), "other-10");
        for c in CONTROLS.iter() {
            assert!(mpfree_store::valid_key(&control_key(c.name)), "{}", c.name);
        }
        let keys: std::collections::HashSet<String> =
            CONTROLS.iter().map(|c| control_key(c.name)).collect();
        assert_eq!(keys.len(), CONTROLS.len());
    }

    #[test]
    fn prefs_and_buttons_come_back_as_they_were() {
        let mut a = App::new(44_100, false);
        a.restore(&Settings::default(), &Settings::default());
        assert!(
            a.take_saves().is_empty(),
            "nothing changed, nothing to save"
        );
        a.open_tab(crate::app::View::Prefs);
        let row = |a: &mut App, item: Item| a.prefs_go_to(item).unwrap();
        let r = row(&mut a, Item::Curve);
        a.step_item(r, 1);
        let r = row(&mut a, Item::Buffer);
        a.step_item(r, -1);
        let r = row(&mut a, Item::DebugMode);
        a.step_item(r, 1);
        // Quick advance (live shows B1) is kept too.
        let r = row(&mut a, Item::QuickAdvance);
        a.step_item(r, 1);
        // MIDI and CV out stay on across restarts (Jay, 16 Nov).
        let r = row(&mut a, Item::SendsMidi);
        a.step_item(r, 1);
        // The metronome, and the Looper's level and measured latency (its
        // tab's rows), are the system's too.
        a.settings.metronome = true;
        let r = row(&mut a, Item::AtStart);
        a.step_item(r, 1);
        let r = row(&mut a, Item::Export);
        a.step_item(r, 1);
        let r = row(&mut a, Item::ExportFile);
        a.step_item(r, 1);
        let r = row(&mut a, Item::ExportRate);
        a.step_item(r, 1);
        a.looper_setting(Item::LoopLevel, -1);
        a.looper_setting(Item::LoopLevel, -1);
        a.looper_setting(Item::LoopLatency, 1);
        a.map.learn(Job::Rec, Some(73));
        a.mapper.marks[CONTROLS.iter().position(|c| c.name == "Other 1").unwrap()] =
            Mark::Found(Code::Button(52));
        a.map.learn(Job::Sampler, Some(56));
        a.mapper.marks[CONTROLS.iter().position(|c| c.name == "Other 2").unwrap()] = Mark::Skipped;
        a.save_dirty = true;
        let saves = a.take_saves();
        assert_eq!(
            saves.iter().map(|(o, _)| *o).collect::<Vec<_>>(),
            vec![APP, MAP]
        );
        assert!(a.take_saves().is_empty());
        let (app, map) = (saves[0].1.clone(), saves[1].1.clone());
        assert_eq!(app.get_str("audio-buffer"), Some("2"));
        assert_eq!(app.get_bool("developer-tools"), Some(true));
        assert_eq!(app.get_bool("quick-advance"), Some(true));
        assert_eq!(app.get_bool("midi-cv-out"), Some(true));
        assert_eq!(app.get_bool("metronome"), Some(true));
        assert_eq!(app.get_str("start-with"), Some("last"));
        assert_eq!(app.get_str("export"), Some("listen"));
        assert_eq!(app.get_str("export-file"), Some("16"));
        assert_eq!(app.get_i64("export-rate"), Some(48_000));
        assert_eq!(app.get_str("loop-level"), Some("-2"));
        let latency = a.settings.loop_latency;
        assert_eq!(app.get_i64("loop-latency"), Some(i64::from(latency)));
        assert_eq!(
            app.get_str("loop-source"),
            None,
            "the line input is off at start"
        );
        assert_eq!(map.get_str("rec"), Some("button 73"));
        assert_eq!(map.get_str("other-1"), Some("button 52"));
        assert_eq!(map.get_str("sampler"), Some("button 56"));
        assert_eq!(map.get_str("other-2"), Some("skipped"));
        assert_eq!(map.get_str("copy"), None, "COPY is built in");
        assert_eq!(
            map.get_str("menu"),
            Some(&*format!("button {}", button::MENU))
        );
        assert_eq!(map.get_str("stop"), None, "measured constants are not kept");

        let mut b = App::new(44_100, false);
        let notes = b.restore(
            &Settings::parse(&app.to_text()),
            &Settings::parse(&map.to_text()),
        );
        assert_eq!(
            (b.settings.curve, b.settings.periods, b.settings.debug_mode),
            (a.settings.curve, 2, true)
        );
        assert_eq!(
            (
                b.settings.metronome,
                b.settings.loop_level_db,
                b.settings.open_last
            ),
            (true, -2.0, true)
        );
        assert_eq!(
            (b.settings.loop_latency, b.settings.loop_latency_set),
            (latency, true)
        );
        assert_eq!(b.settings.export_mode, mpfree_export::Mode::Listen);
        assert_eq!(
            (b.settings.export_bits, b.settings.export_rate),
            (mpfree_fx::Bits::I16, 48_000)
        );
        assert!(
            b.start().contains(&crate::app::Effect::Looper(
                crate::looping::LoopAction::Command(mpfree_looper::Command::SetLevel(
                    10f32.powf(-2.0 / 20.0)
                ))
            )),
            "the Looper starts at its kept level"
        );
        assert_eq!((b.map.rec, b.map.sampler), (Some(73), Some(56)));
        assert_eq!(b.map_settings(), map);
        assert!(
            notes[0].starts_with("saved settings: pad curve "),
            "{notes:?}"
        );
        assert!(notes[1].starts_with("saved buttons: "), "{notes:?}");
        assert!(!b.settings.line_input, "line input is never kept");
        assert!(b.settings.sends_midi, "MIDI and CV out stay on");
        assert!(b.settings.quick_advance, "Quick advance is kept");
        assert!(b.take_saves().is_empty());
    }

    /// Screen and lights' settings are kept, and a value out of range or
    /// unknown leaves the default.
    #[test]
    fn pad_lights_and_the_hints_are_kept() {
        use crate::pad_look::{EmptyPads, HeldPad, PadsShow};
        let mut a = App::new(44_100, false);
        a.settings.pad_brightness = 40;
        a.settings.held_pad = HeldPad::White;
        a.settings.pads_show = PadsShow::Heat;
        a.settings.empty_pads = EmptyPads::Dim;
        a.settings.hints = crate::hints::Hints::OnDemand;
        a.settings.hints_seen.visit("play");
        let text = a.app_settings().to_text();
        assert!(text.contains("hints = on-demand"), "{text}");
        assert!(text.contains("hints-seen = play 1"), "{text}");
        assert!(text.contains("pads-show = heat"), "{text}");
        let mut b = App::new(44_100, false);
        b.restore(&Settings::parse(&text), &Settings::default());
        let s = &b.settings;
        assert_eq!(
            (
                s.pad_brightness,
                s.held_pad,
                s.pads_show,
                s.empty_pads,
                s.hints,
                s.hints_seen.visits("play"),
            ),
            (
                40,
                HeldPad::White,
                PadsShow::Heat,
                EmptyPads::Dim,
                crate::hints::Hints::OnDemand,
                1
            )
        );
        // The switch Prefs had before the four ways: Off stays Off.
        let mut old = App::new(44_100, false);
        old.restore(
            &Settings::parse("hint-line = false\n"),
            &Settings::default(),
        );
        assert_eq!(old.settings.hints, crate::hints::Hints::Off);
        let mut c = App::new(44_100, false);
        c.restore(
            &Settings::parse("pad-brightness = 0\nheld-pad = purple\n"),
            &Settings::default(),
        );
        assert_eq!(
            (c.settings.pad_brightness, c.settings.held_pad),
            (100, HeldPad::Brighter)
        );
    }

    /// The custom curve, the pad threshold and the Controls card are
    /// kept; the custom curve comes back with its bend whichever line is
    /// read first.
    #[test]
    fn the_custom_curve_threshold_and_controls_are_kept() {
        use crate::play_feel::{Bend, Speed, SpeedUp};
        let bend = Bend {
            shape: 30,
            softest: 10,
            loudest: 120,
        };
        let mut a = App::new(44_100, false);
        a.settings.curve_bend = bend;
        a.settings.curve = Curve::Custom(bend);
        a.settings.pad_threshold = 6;
        a.settings.qlink_speed = Speed::Slow;
        a.settings.wheel_speed = Speed::Fast;
        a.settings.wheel_speed_up = SpeedUp::Some;
        a.settings.fine_shift = false;
        a.settings.audition_db = -12;
        a.settings.metronome_sound = crate::time::ClickSound::Beep;
        a.settings.stems_by = mpfree_browser_ui::StemsBy::Track;
        let text = a.app_settings().to_text();
        assert!(text.contains("pad-curve = custom"), "{text}");
        let mut b = App::new(44_100, false);
        b.restore(&Settings::parse(&text), &Settings::default());
        let s = &b.settings;
        assert_eq!(s.curve, Curve::Custom(bend));
        assert_eq!(
            (
                s.pad_threshold,
                s.qlink_speed,
                s.wheel_speed,
                s.wheel_speed_up,
                s.fine_shift
            ),
            (6, Speed::Slow, Speed::Fast, SpeedUp::Some, false)
        );
        assert_eq!(
            (s.audition_db, s.metronome_sound, s.stems_by),
            (
                -12,
                crate::time::ClickSound::Beep,
                mpfree_browser_ui::StemsBy::Track
            )
        );
        let mut c = App::new(44_100, false);
        c.restore(
            &Settings::parse("pad-curve = custom\ncurve-shape = -40\npad-threshold = 99\n"),
            &Settings::default(),
        );
        assert_eq!(
            c.settings.curve,
            Curve::Custom(Bend {
                shape: -40,
                ..Bend::default()
            })
        );
        assert_eq!(c.settings.pad_threshold, 1);
    }

    /// REC, OVERDUB, UNDO and PLAY START work on a fresh MPFree with
    /// nothing saved, and an old "skipped" kept for one of them doesn't
    /// turn it off. A number found with Map controls still wins.
    #[test]
    fn the_transport_buttons_work_with_no_saved_map_and_through_old_skips() {
        let fresh = App::new(44_100, false);
        assert_eq!(
            (
                fresh.map.rec,
                fresh.map.overdub,
                fresh.map.undo,
                fresh.map.play_start
            ),
            (
                Some(button::REC),
                Some(button::OVERDUB),
                Some(button::UNDO),
                Some(button::PLAY_START)
            )
        );
        let mut a = App::new(44_100, false);
        a.restore(
            &Settings::default(),
            &Settings::parse(
                "rec = skipped\noverdub = skipped\nundo = button 99\nother-1 = skipped\n",
            ),
        );
        assert_eq!(a.map.rec, Some(button::REC));
        assert_eq!(a.map.overdub, Some(button::OVERDUB));
        assert_eq!(a.map.undo, Some(99), "Map controls' own number wins");
        let map = a.map_settings();
        assert_eq!(map.get_str("rec"), Some("button 73"));
        assert_eq!(
            map.get_str("other-1"),
            Some("skipped"),
            "other skips are kept"
        );
    }

    #[test]
    fn every_button_is_built_in_and_a_saved_map_from_before_changes_nothing() {
        // A new stick: every button works with no saved map.
        let a = App::new(44_100, false);
        for c in CONTROLS.iter() {
            if !c.name.starts_with("Other ") {
                assert!(a.map.of(c.job).is_some(), "{} is built in", c.name);
            }
        }
        // The fifth creator stick's map, found with Map controls before the
        // numbers were built in: the same numbers, so nothing changes, and
        // nothing is "not understood".
        let saved = "rec = button 73\noverdub = button 80\nplay-start = button 83\n\
                     undo = button 67\ntap-tempo = button 53\npad-bank-a-e = button 35\n\
                     pad-bank-b-f = button 36\npad-bank-c-g = button 37\n\
                     pad-bank-d-h = button 38\n16-level = button 40\n\
                     note-repeat = button 11\nerase = button 9\ncopy = button 122\n\
                     tc = button 12\nmenu = button 123\nmain = button 52\n\
                     browse = button 50\ntrack-mix-pad-mix = button 116\n\
                     minus = button 55\nplus = button 54\nq-link = button 0\n\
                     track-mute = button 43\nnext-seq = button 42\nstep-seq = button 41\n\
                     sampler = button 125\nsample-edit = button 6\nprog-edit = button 2\n\
                     data-dial-push = button 111\n";
        let mut b = App::new(44_100, false);
        let notes = b.restore(&Settings::default(), &Settings::parse(saved));
        assert_eq!(b.map, ButtonMap::measured());
        assert!(
            notes.iter().all(|n| !n.contains("not understood")),
            "{notes:?}"
        );
        let map = b.map_settings();
        assert_eq!((map.get_str("copy"), map.get_str("tc")), (None, None));
        assert_eq!(map.get_str("q-link"), Some("button 0"));
        // Map controls' list starts with every button found.
        b.show(View::Map);
        let view = b.mapper.view();
        assert_eq!((view.found, view.skipped), (32, 0), "{:?}", view.rows);
    }

    #[test]
    fn what_is_not_understood_is_left_out() {
        let mut a = App::new(44_100, false);
        let notes = a.restore(
            &Settings::parse("audio-buffer = 9\npad-curve = loud\nline-input = true\n"),
            &Settings::parse("rec = cc 300\nstop = button 1\nnowhere = button 3\n"),
        );
        assert_eq!(a.settings.periods, 3);
        assert!(!a.settings.line_input);
        assert_eq!(a.map.rec, Some(button::REC), "REC keeps its known button");
        let last = notes.last().unwrap();
        for bad in [
            "audio-buffer = 9",
            "pad-curve = loud",
            "line-input = true",
            "rec = cc 300",
            "stop = button 1",
            "nowhere = button 3",
        ] {
            assert!(last.contains(bad), "{last}");
        }
    }
}
