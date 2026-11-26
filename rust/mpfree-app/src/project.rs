//! Whole projects: New, Save and Open (the Phase 2 gate; Jay's ask after
//! live test 3). The folder and its crash-safe save are `mpfree-library`'s
//! (docs/dev/design/browser.md, "Projects"); this is what the app puts in
//! it and how each engine takes its part back.
//!
//! The parts, one text file each in the project's `parts/`:
//!
//! | Part | Owner | Made by | Taken back by |
//! |---|---|---|---|
//! | `clips` | the time engine | [`mpfree_seq::save`]: tracks, clips, scenes, the song | a new [`TimeHost`] built on the screen thread and swapped in |
//! | `mixer` | the mixer | [`mixer_text`]: every strip's controls, each insert with its parameters (and a plugin's state) | [`mixer_load`] builds the effects on the screen thread (a plugin through the rack, in its own process); [`MixHost::open`] swaps them in over a few periods |
//! | `instruments` | each track's own instrument (`instruments.rs`) | [`instruments_text`]: each track's instrument with its parameters (and a plugin's state) | [`instruments_load`] makes them on the screen thread; the audio loop puts them in |
//! | `track-kits` | what each track plays (`sampler::TrackKits`) | [`track_kits_text`]: each track that plays another instrument than kit 1, by its id | [`track_kits_parse`]; the audio loop sets them |
//! | `instrument-list` | the project's instruments ([`InstrumentList`]): the shared synth, the tracks' own, the free places' and the kits | [`InstrumentList::text`]: each instrument's lasting id and what it is, and the next id | [`InstrumentList::parse`] on the screen thread; the audio loop swaps it in and gives kit places it lacks their ids |
//! | `mod` | the mod engine | `ModMix::save` | `ModMix::load`, once the inserts are in |
//! | `synth` | the synth | [`synth_text`]: the Synth tab's options and every engine's sound | the options go through the app (as at start), the sounds onto the engines |
//! | `sampler` | the Sample tab | `SamplePage::save_part`, with its sounds in `samples/` | `SamplePage::open_part` |
//! | `midi` | the I/O view | `mpfree_midi_ui::MidiPart` | the same |
//! | `looper` | the Looper | [`loops_part`], a WAV a layer in `samples/` | [`loops_open`] on a thread, then `LoopHost::open` |
//! | `arp` | the arps | `App::arp_part` | `App::open_arp` |
//! | `perform` | the Perform set (`perform_pads.rs`) | `PerformSet::text` | `PerformSet::parse`, then `App::set_perform_set` |
//! | `xy` | your XY layouts and which one plays (`xy_song.rs`), written only while there are some | `XySong::text` | `XySong::parse` on the audio loop; the one it played plays once the mixer is in |
//! | `pads` | what the pads play, the pad map (`app/pads_focus.rs`, sampler step 15b): the base for every bank (the selected track's instrument, or one chosen for them), each bank's own entry and the layers | `App::pads_part` (`PadMap::text`) | `App::open_pads`, after the list; none (New) follows the track |
//! | `tunings` | the instruments with a tuning of their own (`crate::tunings`), written only while one has | `App::tunings_part` | `App::open_tunings`, after the synth part (the song's tuning) and the list of instruments |
//! | `audiotracks` | the audio tracks | [`audio_part`]: each track's settings and regions, a WAV a take in `samples/` | [`audio_open`] on a thread, then [`crate::audiotracks::TrackHost::open`] |
//!
//! The project's tempo is `project.txt`'s `tempo`, and its format
//! ([`FORMAT_KEY`]) says what the parts mean together: 4 since the pads
//! part is the pad map (sampler step 15b; 3 had kits as instruments with
//! ids, step 14). A project of an older format is refused, not
//! converted ([`check`]): mpfree is early, and no project made before
//! needs keeping (Jay, 22 Nov 2026).
//!
//! **Saving** (SHIFT + BROWSE, or Save in the browser): the screen asks
//! the audio loop ([`crate::gui::FromUi::SaveProject`]); the loop copies what
//! its engines hold ([`Collected`], a few small allocations once) and
//! sends it to the screen, which writes the text, adds its own parts and
//! hands the lot to the browser's worker thread. Nothing is written on
//! the audio thread.
//!
//! **Opening** and **New project**: the screen reads every part and builds
//! what is costly there (the time engine with its compiled clips, the
//! mixer's effects), then sends one [`Opening`] to the audio loop, which
//! swaps the pieces in between two periods and gives the old ones back to
//! be freed on the screen thread. New project opens the parts the app
//! started with ([`Defaults`]): an empty song of eight tracks, the mixer
//! as it starts, the start presets, the factory kits.

use std::fmt::Write as _;

use mpfree_fx::ids::mixer as mx;
use mpfree_fx::{Insert, Mixer, StripId};
use mpfree_instruments::sound::is_design_key;
use mpfree_library::Snapshot;
use mpfree_node::Node;

use crate::instrument_list::{InstrumentId, InstrumentList, Kind};
use crate::synth::Engine;
use crate::time::TimeHost;
use crate::PERIOD;

/// The parts' owners (their file names in `parts/`).
pub const CLIPS: &str = "clips";
pub const MIXER: &str = "mixer";
pub const MOD: &str = "mod";
pub const SYNTH: &str = "synth";
pub const SAMPLER: &str = "sampler";
pub const MIDI: &str = "midi";
pub const LOOPER: &str = "looper";
/// Each track's arp and its Note Repeat rate (`App::arp_part`).
pub const ARP: &str = "arp";
/// Each track's own instrument ([`instruments_text`]).
pub const INSTRUMENTS: &str = "instruments";
/// The Perform set: its pages and what each pad does
/// (`perform_pads::PerformSet::text`).
pub const PERFORM: &str = "perform";
/// Your XY layouts and which one the pad plays (`xy_song::XySong::text`).
pub const XY: &str = "xy";
/// What each track plays: a kit or an instrument of the project's list
/// (`sampler::TrackKits::text`).
pub const TRACK_KITS: &str = "track-kits";
/// The project's instruments, each with its lasting id
/// ([`InstrumentList::text`]).
pub const INSTRUMENT_LIST: &str = "instrument-list";
/// What the pads play: the pad map (`App::pads_part`, the instrument
/// redesign's step 3, the pads part version 2 of sampler step 15b), its
/// banks' own and its layers too.
pub const PADS: &str = "pads";
/// The Song view's audio tracks and their takes ([`audio_part`]).
pub const AUDIOTRACKS: &str = "audiotracks";
/// The instruments with a tuning of their own (tunings step T5): a line
/// each by id, written only while one has (`crate::tunings::Tunings`).
pub const TUNINGS: &str = "tunings";
/// The song's patches (live shows C1, `mpfree_patch::Patches`): what the
/// keys play. Written only while there are some.
pub const PATCHES: &str = "patches";

/// The mixer part's first line.
/// Version 1 was saved before the Filter effect's 6 to 48 dB slopes (23 Nov
/// 2026), when its Slope's 0 was 12 dB and 1 was 24 dB: such a part is
/// read with each effect setting converted ([`mpfree_fx::mixer_upgrade`]).
pub const MIXER_FORMAT: &str = "mpfree-mixer 2";
/// The words before the version on the mixer part's first line.
const MIXER_WORD: &str = "mpfree-mixer";
/// The synth part's first line.
pub const SYNTH_FORMAT: &str = "mpfree-synth 1";
/// The first line of the instruments part.
/// Its version follows the preset format's ([`mpfree_node::preset::VERSION`]):
/// a part of version N holds settings in that preset format's meaning, so
/// a part from before a setting changed meaning (1: Poly's envelope times
/// and velocity) is converted as it is read ([`mpfree_node::Node::upgrade`]).
pub const INSTRUMENTS_FORMAT: &str = "mpfree-instruments 2";
/// The words before the version on the first line.
const INSTRUMENTS_WORD: &str = "mpfree-instruments";

/// The version of an instruments part's first line, if this build reads
/// it (1 to [`mpfree_node::preset::VERSION`]).
fn instruments_version(line: &str) -> Option<u32> {
    let v: u32 = line
        .trim()
        .strip_prefix(INSTRUMENTS_WORD)?
        .trim()
        .parse()
        .ok()?;
    (1..=mpfree_node::preset::VERSION).contains(&v).then_some(v)
}
/// The first line of the track kits part. Version 3 names every
/// instrument a track plays by its id, a kit's too (`track 4 instrument
/// 7`).
pub const TRACK_KITS_FORMAT: &str = "mpfree-track-kits 3";

/// `project.txt`'s line for what the parts mean together: `format = 4`.
/// Format 4 saves the pads as one pad map with its layers (the sampler
/// refactor's step 15b, the pads part version 2); 3 had kits in the list
/// of instruments (step 14); 2 had ids for synths only (the instrument
/// redesign's step 2a), and no line was format 1. The library's own first line
/// (`mpfree-project 1`) is the folder's format; this one is the app's,
/// kept in the library so the MPC importer writes it too.
pub const FORMAT_KEY: &str = mpfree_library::project::PARTS_FORMAT_KEY;
/// The project format this build writes, and the only one it opens: an
/// older or a newer project is refused ([`check`]).
pub const FORMAT: u32 = mpfree_library::project::PARTS_FORMAT;
/// `project.txt`'s line naming what a project needs that an older build
/// hasn't got, by feature, space-separated (`needs = audio-tracks`). A
/// build that lacks one doesn't open the project, and says which
/// ([`check`]; docs/dev/design/project-safety.md). Written while the
/// project has a synth that no track has ([`SYNTHS_WITHOUT_TRACKS`]), an
/// audio track ([`AUDIO_TRACKS`]), an audio clip ([`AUDIO_CLIPS`]), a
/// linked song list ([`LINKED_SONG_LIST`]), a scene that keeps a track
/// playing ([`SCENE_KEEP`]), patches ([`PATCHES_NEED`]), a free loop
/// ([`FREE_LOOPS`]), a scene that sets the tempo ([`SCENE_TEMPO`]), an
/// instrument with a tuning of its own ([`OWN_TUNINGS`]), a loop cell on
/// an audio track ([`AUDIO_LOOPS`]), a grain layer with routes
/// ([`GRAIN_ROUTES_NEED`]), loops kept as recordings
/// ([`LOOP_RECORDINGS`]) or audio following the tempo ([`AUDIO_TEMPO`]).
pub const NEEDS_KEY: &str = "needs";
/// A project with a synth in a free place (the instrument redesign's step
/// 6: one picked for the pads, no track's): an older build would read the
/// instruments part's `free` block's settings as the last track's
/// instrument's, so it must not open it.
pub const SYNTHS_WITHOUT_TRACKS: &str = "synths-without-tracks";
/// A project with an audio track in its track list (the audio tracks
/// rethink, phase 1a): an older build would open it as an empty note
/// track, and its recordings as its own 8 audio tracks' under the song.
/// The clips part is `mpfree-clips 3` too, which such a build doesn't
/// read; the line says it in words before anything is read.
pub const AUDIO_TRACKS: &str = "audio-tracks";
/// A project with an audio clip in a cell (the audio tracks rethink,
/// phase 2): a build from before would refuse the clips part only after
/// starting to read it, or, before phase 1, open the clip as an empty note
/// clip; the line says it in words before anything is read.
pub const AUDIO_CLIPS: &str = "audio-clips";
/// A project whose song list is linked to its song, or whose song's
/// markers carry their sections' scenes and passes (the Arrange
/// refactor's phase 4b): an older build would show the list empty and
/// lose them. The clips part is `mpfree-clips 4` too, which such a build
/// doesn't read; the line says it in words before anything is read.
pub const LINKED_SONG_LIST: &str = "linked-song-list";
/// A project with patches (live shows C1): an older build would play the
/// keys as routed, unsaid, and drop the patches on its next save.
pub const PATCHES_NEED: &str = "patches";
/// A project with a scene whose empty cells keep playing on some track
/// (the Arrange refactor's 5.2, `mpfree_seq::Scene::keep`): an older
/// build would skip the scene's `keep` line and stop those tracks at the
/// scene change, so it must not open it.
pub const SCENE_KEEP: &str = "scene-keep";

/// A project with a learned control that names a kit's pad or a synth by
/// its number in the list of instruments (sampler step 16,
/// `Owner::KitPad`, `Owner::Sound`): an older build can't read those
/// `learn` lines, and would drop them at its next save.
pub const LEARN_BY_INSTRUMENT: &str = "learn-by-instrument";

/// A project with settings on a kit strip (sampler step 15d, part 2: the
/// mixer strip of a kit no track plays): an older build would play the
/// kit on the pad channels and lose the strip's settings at its next
/// save, so it must not open it.
pub const KIT_STRIPS_NEED: &str = "kit-strips";

/// A project with a free loop (Sync: Free, [`mpfree_looper::Clock::Free`]):
/// an older build would read its loop line's `clock=free` as nothing and
/// play it as a song loop, in the song's time and at its tempo, and lose
/// the free clock's line.
pub const FREE_LOOPS: &str = "free-loops";
/// A project with a scene that sets the tempo (the Arrange refactor's
/// 5.2b, `mpfree_seq::Scene::tempo`): an older build would skip the
/// scene's `bpm` line and play on at the tempo before, so it must not
/// open it.
pub const SCENE_TEMPO: &str = "scene-tempo";
/// A project with an instrument on a tuning of its own (tunings step T5):
/// an older build would play it in the song's tuning without saying so,
/// and lose its own at the next save.
pub const OWN_TUNINGS: &str = "own-tunings";

/// A project with a loop cell on an audio track, or a block of one (the
/// audio tracks rethink, phase 4b): a build from before phase 4 would read its `loopclip` line as
/// unknown and open it as an empty note clip, so it refuses the project
/// instead.
pub const AUDIO_LOOPS: &str = "audio-loops";
/// A project whose loops are kept as the looper holds them, each layer as
/// a recording (`mpfree-looper 2`, the audio tracks rethink's phase
/// 4c.2): a build from before it
/// can't read the looper's part, so it refuses the project with this
/// reason instead.
pub const LOOP_RECORDINGS: &str = "loop-recordings";

/// A project with a region or an audio clip's region that follows the
/// song's tempo or has a tempo of its own, or a take whose tempo changed
/// as it recorded (the audio tracks rethink, phase 5): a build from before
/// would skip those words and play the audio at its recorded rate, and
/// drop them at its next save, so it refuses the project instead.
pub const AUDIO_TEMPO: &str = "audio-tempo";
/// A project with a take a render made, which says where it came from
/// (the audio tracks rethink, phase 6.0.1, `mpfree_audiotracks::render`):
/// a build from before would skip those words and drop them at its next
/// save, so the recording could no longer be traced to its source; it
/// refuses the project instead.
pub const AUDIO_PROVENANCE: &str = "audio-provenance";
/// A project with a region or an audio clip's region played backwards
/// (the audio tracks rethink, phase 6.1): its frames are counted in its
/// recording reversed, so a build from before would play it forwards from
/// the wrong frames; it refuses the project instead.
pub const AUDIO_REVERSE: &str = "audio-reverse";
/// A project with a grain layer's routes from velocity, pressure or the
/// key (sampler step 17c, `mpfree_sampler::model::GrainRoutes`): an older
/// build would play the layer without them and drop them at its next
/// save, so it must not open it.
pub const GRAIN_ROUTES_NEED: &str = "grain-routes";
/// The features this build has, of those a project can need.
pub const KNOWN_NEEDS: &[&str] = &[
    SYNTHS_WITHOUT_TRACKS,
    AUDIO_TRACKS,
    AUDIO_CLIPS,
    LINKED_SONG_LIST,
    PATCHES_NEED,
    SCENE_KEEP,
    LEARN_BY_INSTRUMENT,
    KIT_STRIPS_NEED,
    FREE_LOOPS,
    SCENE_TEMPO,
    OWN_TUNINGS,
    AUDIO_LOOPS,
    GRAIN_ROUTES_NEED,
    LOOP_RECORDINGS,
    AUDIO_TEMPO,
    AUDIO_PROVENANCE,
    AUDIO_REVERSE,
];

// ------------------------------------------------------------ the loop's side

/// What the audio loop copies out of its engines for a save: everything
/// but the parts the screen thread has itself (the kits, the I/O setup).
pub struct Collected {
    pub tempo: f64,
    /// The transport's swing (the Play page's Swing knob).
    pub swing: mpfree_transport::time::Swing,
    pub clips: mpfree_seq::Project,
    pub mixer: String,
    pub modu: String,
    pub synth: String,
    /// The arps ([`crate::app::App::arp_part`]).
    pub arp: String,
    /// The Perform set ([`crate::perform_pads::PerformSet::text`]).
    pub perform: String,
    /// Your XY layouts ([`crate::xy_song::XySong::text`]); not saved when
    /// empty.
    pub xy: String,
    /// Each track's own instrument ([`instruments_text`]).
    pub instruments: String,
    /// What each track plays (`sampler::TrackKits::text`).
    pub track_kits: String,
    /// The project's instruments ([`InstrumentList::text`]).
    pub instrument_list: String,
    /// What the pads play ([`crate::app::App::pads_part`]); not saved
    /// when empty.
    pub pads: String,
    /// The instruments' own tunings ([`crate::app::App::tunings_part`]);
    /// not saved while it has no instrument (just its first line).
    pub tunings: String,
    /// The Looper's loops with their layers' audio (read as they play:
    /// [`crate::looping::LoopHost::save`]); None when the looper couldn't
    /// save. Freed on the screen thread.
    pub loops: Option<mpfree_looper::save::Saved>,
    /// The audio tracks with every take's audio (read over a few periods:
    /// [`mpfree_audiotracks::host::AudioHost::save`]); None when they
    /// couldn't save. Freed on the screen thread.
    pub audio: Option<mpfree_audiotracks::save::Saved>,
}

impl std::fmt::Debug for Collected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Collected({} BPM, {} tracks)",
            self.tempo,
            self.clips.tracks.len()
        )
    }
}

/// What the audio loop swaps in for an open or a New project. Each piece
/// is optional: a project without a part leaves that engine as it is.
pub struct Opening {
    pub tempo: Option<f64>,
    pub swing: Option<mpfree_transport::time::Swing>,
    pub time: Option<Box<TimeHost>>,
    pub mix: Option<Box<MixLoad>>,
    /// The Synth tab's options (`settings/synth.conf`'s lines) and the
    /// engines' sounds.
    pub synth: Option<(mpfree_store::Settings, Vec<(Engine, String)>)>,
    /// The arp part's text; None (New, or a project saved before it had
    /// one) puts every arp back to its default.
    pub arp: Option<String>,
    /// The Perform set's part; None (New, or a project saved before it
    /// had one) gives the new project's set: the loop keys on page A,
    /// Play's throws on B.
    pub perform: Option<String>,
    /// Your XY layouts' part; None (New, or a project without any): none.
    pub xy: Option<String>,
    /// Each track's own instrument, made here. Every track not in it
    /// (all of them for New, or a project saved before the part) plays
    /// the kit.
    pub instruments: Vec<Option<Loaded>>,
    /// What the tracks play other than kit 1 ([`track_kits_parse`]): a
    /// track (from 0) and its kit (from 0), or None for the shared synth.
    /// Every track not in it (all of them for New, or a project saved
    /// before the part) plays kit 1.
    pub track_kits: Vec<(usize, Option<usize>)>,
    /// The tracks that play another track's own instrument (step 4): the
    /// track and the instrument's track, from 0. The loop sets them once
    /// the instruments are in.
    pub sends: Vec<(usize, usize)>,
    /// The project's instruments: the audio loop takes it in place of its
    /// own, which comes back in the box to be freed on the screen thread.
    pub instrument_list: InstrumentList,
    /// What the pads play (the pads part); None (New, or a project saved
    /// before it had one): they follow the selected track.
    pub pads: Option<String>,
    /// The instruments' own tunings (the tunings part); None: every
    /// instrument on the song's.
    pub tunings: Option<String>,
    /// Lines for the log: parts that didn't read.
    pub notes: Vec<String>,
    /// What of the project's was left out (an effect or instrument this
    /// stick can't make, say), a few words each for the musician: a save
    /// would lose it, so the project isn't saved over
    /// (docs/dev/design/project-safety.md).
    pub left_out: Vec<String>,
    /// What it is, for the log ("Night drive", "a new project").
    pub what: String,
    /// The Looper's loops are cleared (always: a project without a looper
    /// part has no loops). Its loops, read on a thread of their own,
    /// follow (`FromUi::OpenLoops`).
    pub clear_loops: bool,
    /// The audio tracks are emptied (always, as the loops). Its tracks and
    /// takes, read on a thread of their own, follow (`FromUi::OpenAudio`).
    pub clear_audio: bool,
    /// Which project track each of the audio engine's tracks plays
    /// ([`audio_slots`]): set as the tracks are emptied.
    pub audio_slots: crate::audiotracks::Slots,
    /// Its patches as the audio loop plays them (none: the keys play as
    /// routed). The loop swaps them in, and the old ones come back in the
    /// box.
    pub patches: Option<Box<crate::patch_in::PatchRig>>,
    /// Its patches as the screen keeps them, taken out before the box goes
    /// to the audio loop.
    pub patch_list: mpfree_patch::Patches,
}

impl std::fmt::Debug for Opening {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Opening({})", self.what)
    }
}

/// [`Opening`] and [`Collected`] travel in boxes between the threads;
/// the messages compare by address only.
impl PartialEq for Opening {
    fn eq(&self, o: &Opening) -> bool {
        std::ptr::eq(self, o)
    }
}

impl PartialEq for Collected {
    fn eq(&self, o: &Collected) -> bool {
        std::ptr::eq(self, o)
    }
}

/// The loop's parts at start, before anything is played or changed: what
/// New project opens. Made once, before the sound starts.
#[derive(Clone, Debug, Default)]
pub struct Defaults {
    pub tempo: f64,
    pub mixer: String,
    pub modu: String,
    pub synth: String,
}

/// `project.txt`'s line for the transport's swing: `swing = 240 58`
/// (the grid in ticks, then the amount).
pub const SWING: &str = "swing";

fn swing_text(s: mpfree_transport::time::Swing) -> String {
    format!("{} {}", s.grid, s.amount)
}

fn parse_swing(v: &str) -> Option<mpfree_transport::time::Swing> {
    let (g, a) = v.trim().split_once(' ')?;
    mpfree_transport::time::Swing::new(g.trim().parse().ok()?, a.trim().parse().ok()?)
}

/// Whether the MIDI part `text` has a learned control that names a kit's
/// pad or a synth by its number in the list (sampler step 16): what the
/// [`LEARN_BY_INSTRUMENT`] need is written for.
pub fn learns_by_instrument(text: &str) -> bool {
    use mpfree_play::mpfree_param::Owner;
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == "learn").then(|| mpfree_midi::learn::Saved::parse(v.trim()))?
        })
        .any(|l| matches!(l.target.owner, Owner::KitPad(..) | Owner::Sound(_)))
}

/// The project as text, from what the loop collected and the screen's own
/// parts (`extra`: the sampler's, the I/O setup's, the loops').
pub fn snapshot(c: &Collected, extra: Vec<(String, String)>) -> Snapshot {
    let mut parts = vec![
        (CLIPS.to_string(), mpfree_seq::save::to_text(&c.clips)),
        (MIXER.to_string(), c.mixer.clone()),
        (MOD.to_string(), c.modu.clone()),
        (SYNTH.to_string(), c.synth.clone()),
        (ARP.to_string(), c.arp.clone()),
        (PERFORM.to_string(), c.perform.clone()),
    ];
    if c.instruments.lines().count() > 1 {
        parts.push((INSTRUMENTS.to_string(), c.instruments.clone()));
    }
    if c.track_kits.lines().count() > 1 {
        parts.push((TRACK_KITS.to_string(), c.track_kits.clone()));
    }
    if !c.instrument_list.is_empty() {
        parts.push((INSTRUMENT_LIST.to_string(), c.instrument_list.clone()));
    }
    if !c.pads.is_empty() {
        parts.push((PADS.to_string(), c.pads.clone()));
    }
    if !c.xy.is_empty() {
        parts.push((XY.to_string(), c.xy.clone()));
    }
    let own_tunings = c.tunings.lines().count() > 1;
    if own_tunings {
        parts.push((TUNINGS.to_string(), c.tunings.clone()));
    }
    parts.extend(extra);
    let mut extra = vec![
        (FORMAT_KEY.to_string(), FORMAT.to_string()),
        (SWING.to_string(), swing_text(c.swing)),
    ];
    let mut needs: Vec<&str> = Vec::new();
    if c.instruments.lines().any(|l| l.starts_with("free ")) {
        needs.push(SYNTHS_WITHOUT_TRACKS);
    }
    if c.clips.tracks.iter().any(mpfree_seq::Track::is_audio) {
        needs.push(AUDIO_TRACKS);
    }
    // An audio clip in a cell, or among the song's own clips (a block
    // made unique, or a deleted cell's clip the song still plays).
    if c.clips
        .cell_clips()
        .map(|(_, _, clip)| clip)
        .chain(c.clips.arrangement.clips.iter())
        .any(|clip| clip.audio.is_some())
    {
        needs.push(AUDIO_CLIPS);
    }
    if c.clips.arrangement.uses_sections() {
        needs.push(LINKED_SONG_LIST);
    }
    if parts.iter().any(|(k, _)| k == PATCHES) {
        needs.push(PATCHES_NEED);
    }
    if c.clips.scenes.iter().any(|s| s.keep != 0) {
        needs.push(SCENE_KEEP);
    }
    let midi = parts
        .iter()
        .find(|(k, _)| k == MIDI)
        .map(|(_, t)| t.as_str());
    if midi.is_some_and(learns_by_instrument) {
        needs.push(LEARN_BY_INSTRUMENT);
    }
    if kit_strip_settings(&c.mixer) {
        needs.push(KIT_STRIPS_NEED);
    }
    if parts
        .iter()
        .any(|(name, text)| name == LOOPER && has_free_loops(text))
    {
        needs.push(FREE_LOOPS);
    }
    if c.clips.scenes.iter().any(|s| s.tempo.is_some()) {
        needs.push(SCENE_TEMPO);
    }
    if own_tunings {
        needs.push(OWN_TUNINGS);
    }
    if c.clips.loop_places().next().is_some() {
        needs.push(AUDIO_LOOPS);
    }
    if parts
        .iter()
        .any(|(name, text)| name == SAMPLER && mpfree_sampler::save::has_grain_routes(text))
    {
        needs.push(GRAIN_ROUTES_NEED);
    }
    if parts
        .iter()
        .any(|(name, text)| name == LOOPER && text.starts_with(mpfree_looper::save::FORMAT_2))
    {
        needs.push(LOOP_RECORDINGS);
    }
    // Audio following the tempo (phase 5): a clip's region, or the audio
    // tracks' part's.
    let clip_follows = c
        .clips
        .cell_clips()
        .map(|(_, _, clip)| clip)
        .chain(c.clips.arrangement.clips.iter())
        .filter_map(|clip| clip.audio.as_ref())
        .any(mpfree_seq::AudioClip::follows_tempo);
    if clip_follows
        || parts
            .iter()
            .any(|(name, text)| name == AUDIOTRACKS && mpfree_audiotracks::save::needs_tempo(text))
    {
        needs.push(AUDIO_TEMPO);
    }
    // Takes a render made, with where they came from (phase 6.0.1).
    if parts
        .iter()
        .any(|(name, text)| name == AUDIOTRACKS && mpfree_audiotracks::save::needs_provenance(text))
    {
        needs.push(AUDIO_PROVENANCE);
    }
    // Audio played backwards (phase 6.1): a clip's region, or the audio
    // tracks' part's.
    let clip_reversed = c
        .clips
        .cell_clips()
        .map(|(_, _, clip)| clip)
        .chain(c.clips.arrangement.clips.iter())
        .filter_map(|clip| clip.audio.as_ref())
        .any(|a| a.regions.iter().any(|r| r.reverse));
    if clip_reversed
        || parts.iter().any(|(name, text)| {
            name == AUDIOTRACKS && mpfree_audiotracks::save::needs_reverse(text)
        })
    {
        needs.push(AUDIO_REVERSE);
    }
    if !needs.is_empty() {
        extra.push((NEEDS_KEY.to_string(), needs.join(" ")));
    }
    Snapshot {
        meta: mpfree_library::Meta {
            tempo: c.tempo,
            app: format!("mpfree {}", env!("CARGO_PKG_VERSION")),
            extra,
            ..Default::default()
        },
        parts,
    }
}

/// Whether the looper's part `text` holds a free loop.
fn has_free_loops(text: &str) -> bool {
    mpfree_looper::save::from_text(text).is_ok_and(|s| {
        s.loops
            .iter()
            .any(|(_, f)| f.clock == mpfree_looper::Clock::Free)
    })
}

/// Whether this build can open `snap` whole, checked before anything
/// changes: its format ([`FORMAT_KEY`], 1 with no line, and only
/// [`FORMAT`] opens), what it needs
/// ([`NEEDS_KEY`]), and each part that is read later or elsewhere (the
/// kits, the loops, the audio tracks, the arps, the list of instruments,
/// what the tracks play). Gives the format, or why not, in
/// words for the musician. A part [`opening`] reads itself is checked
/// there. Lines a part doesn't know (a newer build's) are skipped as
/// ever, and things a build can't make (an effect, an instrument, a
/// sound) are left out and said: neither stops the open.
pub fn check(snap: &Snapshot) -> Result<u32, String> {
    check_against(snap, KNOWN_NEEDS)
}

/// [`check`] for a build that has the features `known`: how an older
/// build's gate answers, for the tests.
fn check_against(snap: &Snapshot, known: &[&str]) -> Result<u32, String> {
    let format = match snap.meta.extra.iter().find(|(k, _)| k == FORMAT_KEY) {
        None => {
            return Err(format!(
                "it was saved by an older MPFree, which this one doesn't open (project format 1; this one opens {FORMAT})"
            ))
        }
        Some((_, v)) => match v.trim().parse::<u32>() {
            Ok(FORMAT) => FORMAT,
            Ok(f) if f < FORMAT => {
                return Err(format!(
                    "it was saved by an older MPFree, which this one doesn't open (project format {f}; this one opens {FORMAT})"
                ))
            }
            Ok(f) => {
                return Err(format!(
                    "it was saved by a newer MPFree (project format {f}; this one opens up to {FORMAT}). Update MPFree to open it"
                ))
            }
            _ => return Err(format!("its format line (\"{v}\") can't be read")),
        },
    };
    let mut lacking: Vec<&str> = Vec::new();
    for need in snap
        .meta
        .extra
        .iter()
        .filter(|(k, _)| k == NEEDS_KEY)
        .flat_map(|(_, v)| v.split_whitespace())
    {
        if !known.contains(&need) && !lacking.contains(&need) {
            lacking.push(need);
        }
    }
    if !lacking.is_empty() {
        return Err(format!(
            "it needs {}, which this MPFree hasn't got. Update MPFree to open it",
            lacking.join(", ")
        ));
    }
    // Not the pads part: what the pads play is how you play, not the
    // song, so one that doesn't read is said and the pads follow the track
    // (`App::open_pads`).
    type Reads = fn(&str) -> Result<(), String>;
    let checks: [(&str, Reads); 8] = [
        (SAMPLER, |t| starts_with(t, mpfree_sampler::save::FORMAT)),
        (LOOPER, |t| mpfree_looper::save::from_text(t).map(drop)),
        (AUDIOTRACKS, |t| {
            mpfree_audiotracks::save::from_text(t).map(drop)
        }),
        (ARP, |t| starts_with(t, crate::app::ARP_HEADER)),
        (INSTRUMENT_LIST, |t| InstrumentList::parse(t).map(drop)),
        (TRACK_KITS, |t| track_kits_parse(t).map(drop)),
        // Any file name reads here: one that isn't here is said at the
        // open, and its instrument plays the song's.
        (TUNINGS, |t| {
            crate::tunings::Tunings::parse(t, |_| Some(0)).map(drop)
        }),
        (PATCHES, |t| {
            mpfree_patch::Patches::parse(t)
                .map(drop)
                .map_err(|e| e.to_string())
        }),
    ];
    for (name, reads) in checks {
        if let Some(text) = snap.part(name) {
            reads(text).map_err(|e| format!("{} can't be read ({e})", part_words(name)))?;
        }
    }
    Ok(format)
}

/// Whether a part's first line is `first`.
fn starts_with(text: &str, first: &str) -> Result<(), String> {
    match text.lines().map(str::trim).find(|l| !l.is_empty()) {
        Some(l) if l == first => Ok(()),
        _ => Err(format!("it doesn't start with \"{first}\"")),
    }
}

/// A part's name for the musician: \"its loops\" for `looper`.
fn part_words(part: &str) -> String {
    let words = match part {
        CLIPS => "clips",
        MIXER => "mixer",
        MOD => "modulation",
        SYNTH => "synth",
        SAMPLER => "kits",
        MIDI => "MIDI setup",
        LOOPER => "loops",
        ARP => "arps",
        INSTRUMENTS => "tracks' instruments",
        PERFORM => "Perform set",
        TRACK_KITS => "list of what its tracks play",
        INSTRUMENT_LIST => "list of instruments",
        PADS => "pads settings",
        AUDIOTRACKS => "audio tracks",
        TUNINGS => "tunings",
        PATCHES => "patches",
        other => other,
    };
    format!("its {words}")
}

/// `snap` with every part New project has that it lacks (the clips, the
/// mixer, the modulation, the synth) taken from New's, so that no engine
/// keeps the last project's part: a project saved before a part existed
/// opens with that part as New has it.
pub fn completed(snap: &Snapshot, d: &Defaults) -> Snapshot {
    let mut snap = snap.clone();
    for (name, text) in new_snapshot(d).parts {
        if [CLIPS, MIXER, MOD, SYNTH].contains(&name.as_str()) && snap.part(&name).is_none() {
            snap.parts.push((name, text));
        }
    }
    snap
}

/// Whether `snap` has every part [`completed`] adds.
pub fn is_complete(snap: &Snapshot) -> bool {
    [CLIPS, MIXER, MOD, SYNTH]
        .iter()
        .all(|name| snap.part(name).is_some())
}

/// The project's list of instruments. One that is missing is said, and
/// the new project's list is used (the audio loop gives the kits their
/// ids); one that doesn't read stops the open ([`check`]).
fn instrument_list(snap: &Snapshot, notes: &mut Vec<String>) -> InstrumentList {
    match snap.part(INSTRUMENT_LIST) {
        // New project's list, said only where something named an
        // instrument of the missing one by its id (a track's pick, its own
        // instrument's id): an MPC program brought in by
        // `mpfree-mpc-import` has only its kit, and nothing to say.
        None => InstrumentList::new(),
        Some(text) => InstrumentList::parse(text).unwrap_or_else(|e| {
            notes.push(format!(
                "project: its list of instruments wasn't opened ({e}); the synth is instrument 1"
            ));
            InstrumentList::new()
        }),
    }
}

/// The tracks' own instruments in the list (step 2b): each track the
/// instruments part gave one (`held`, a bit each) keeps the id the list
/// gives it, or gets a new one, said. An id whose track has no
/// instrument (it wasn't in the part, or couldn't be made) is gone from
/// the list, said.
fn own_ids(list: &mut InstrumentList, held: u128, notes: &mut Vec<String>) {
    let tracks = 0..crate::instrument_list::TRACKS;
    let mut missing = 0u128;
    for t in tracks.clone() {
        match (held >> t & 1 == 1, list.own_of(t)) {
            (true, None) => missing |= 1 << t,
            (false, Some(id)) => notes.push(format!(
                "project: instrument {id} (track {}'s own) isn't there, so it is gone from the list",
                t + 1
            )),
            _ => {}
        }
    }
    list.follow(held);
    for t in tracks.filter(|&t| missing >> t & 1 == 1) {
        if let Some(id) = list.own_of(t) {
            notes.push(format!(
                "project: track {}'s own instrument had no id in the list; it is instrument {id} now",
                t + 1
            ));
        }
    }
}

/// The free places' instruments in the list (step 6): each place the
/// instruments part gave one (`held`, a bit each) keeps the id the list
/// gives it, or gets a new one, said; an id whose place has none (it
/// couldn't be made) is gone from the list, said.
fn free_ids(list: &mut InstrumentList, held: u16, notes: &mut Vec<String>) {
    let places = 0..crate::instrument_list::FREE;
    let mut missing = 0u16;
    for n in places.clone() {
        match (held >> n & 1 == 1, list.free_of(n)) {
            (true, None) => missing |= 1 << n,
            (false, Some(id)) => notes.push(format!(
                "project: instrument {id} (free place {}'s) isn't there, so it is gone from the list",
                n + 1
            )),
            _ => {}
        }
    }
    list.follow_free(held);
    for n in places.filter(|&n| missing >> n & 1 == 1) {
        if let Some(id) = list.free_of(n) {
            notes.push(format!(
                "project: free place {}'s instrument had no id in the list; it is instrument {id} now",
                n + 1
            ));
        }
    }
}

/// What the tracks play, from the track kits part's picks, each an
/// instrument by its id: a kit or the shared synth (`Some(kit)` or None in
/// the first list), or another track's own instrument (step 4) or a free
/// place's (step 6), a send in the second list (the track and the
/// instrument's holder, `instruments::free` for a free place). A track
/// whose instrument the list hasn't got, or that points at its own, is
/// left out, so it plays its kit (kit 1 when it has no other), and said.
#[allow(clippy::type_complexity)]
fn tracks_play(
    picks: Vec<(usize, InstrumentId)>,
    list: &InstrumentList,
    notes: &mut Vec<String>,
    left_out: &mut Vec<String>,
) -> (Vec<(usize, Option<usize>)>, Vec<(usize, usize)>) {
    let mut out = Vec::with_capacity(picks.len());
    let mut sends = Vec::new();
    for (track, id) in picks {
        match list.kind(id) {
                Some(Kind::Kit { kit }) => out.push((track, Some(kit))),
                Some(Kind::SharedSynth) => out.push((track, None)),
                Some(Kind::Own { track: of }) if of != track => sends.push((track, of)),
                Some(Kind::Free { place }) => {
                    sends.push((track, crate::instruments::free(place)));
                }
                Some(Kind::Own { .. }) => notes.push(format!(
                    "project: track {} plays its own instrument {id} (it said it plays it from another track)",
                    track + 1
                )),
                None => {
                    notes.push(format!(
                        "project: track {} plays its kit (its instrument {id} isn't in the project's list)",
                        track + 1
                    ));
                    left_out.push(format!("what track {} plays", track + 1));
                }
        }
    }
    (out, sends)
}

/// The track kits part: `track 6 instrument 2` for what each track plays
/// by the instrument's id in `list`: its entry when it isn't kit 1 (a kit,
/// or the shared synth: [`TrackKits::entry`]), then another track's own
/// instrument or a free place's when it plays one by a send (step 4),
/// which sounds over its entry until the send ends. A track's own
/// instrument is the instruments part's. Only the first line while every
/// track plays kit 1, so the part isn't saved.
/// A send past the project's `tracks` tracks (Add a part's New track
/// while it tries, composing tools S2.6b; a track UNDO took away) isn't
/// saved.
///
/// [`TrackKits::entry`]: crate::sampler::TrackKits::entry
pub fn track_kits_text(
    kits: &crate::sampler::TrackKits,
    inst: &crate::instruments::Instruments,
    list: &InstrumentList,
    tracks: usize,
) -> String {
    use std::fmt::Write as _;
    let mut s = format!("{TRACK_KITS_FORMAT}\n");
    for t in 0..crate::instruments::TRACKS {
        let entry = match kits.kit_of(t) {
            Some(0) => None,
            Some(k) => list.of_kit(k),
            None => Some(InstrumentId::SHARED_SYNTH),
        };
        let sent = (t < tracks)
            .then(|| inst.send(t))
            .flatten()
            .and_then(|o| list.of_holder(o));
        for id in [entry, sent].into_iter().flatten() {
            let _ = writeln!(s, "track {} instrument {id}", t + 1);
        }
    }
    s
}

/// Reads the loop's parts of `snap` and builds what is costly here (the
/// time engine, the mixer's effects): an [`Opening`] for the audio loop.
/// `rate` is the sound's. All or nothing: a project this build can't open
/// ([`check`]), or a part that doesn't read, gives why, in words for the
/// musician, and nothing is opened, so the project already open stays as
/// it is. Things a build can't make (an effect, an instrument) are left
/// out with a line saying so.
/// Why a project with a Loop track doesn't open (phase 4e.5).
pub const LOOP_TRACKS_REFUSED: &str = "it has Loop tracks, which this MPFree has made audio tracks";

pub fn opening(
    snap: &Snapshot,
    rate: u32,
    what: &str,
    plugins: &crate::plugins::Plugins,
) -> Result<Opening, String> {
    let mut notes = Vec::new();
    let mut left_out = Vec::new();
    let tempo = Some(snap.meta.tempo).filter(|t| t.is_finite() && *t >= 20.0 && *t <= 300.0);
    let swing = snap
        .meta
        .extra
        .iter()
        .find(|(k, _)| k == SWING)
        .and_then(|(_, v)| parse_swing(v));
    let mut note_fx = None;
    let mut audio = crate::audiotracks::Slots::default();
    check(snap)?;
    let since_4b = saved_since_4b(snap);
    let cant = |part: &str, e: String| format!("{} can't be read ({e})", part_words(part));
    let time = match snap.part(CLIPS) {
        None => None,
        Some(text) => {
            // Loops play on audio tracks (phase 4e.5): a project with a
            // Loop track is refused, nothing of it sent anywhere. Old
            // projects aren't converted.
            let mut p = mpfree_seq::save::from_text(text).map_err(|e| match e {
                e if e == mpfree_seq::save::LOOP_TRACKS => LOOP_TRACKS_REFUSED.to_string(),
                e => cant(CLIPS, e),
            })?;
            if !since_4b {
                let old = old_strip_targets(&mut p);
                if old != OldStripTargets::default() {
                    notes.push(old.line());
                }
            }
            // Each track's lasting id (step 2c): a project saved before
            // tracks had them gets 1, 2, 3 ... silently; in a newer one (it
            // says the next id) a track without one, or sharing one, is
            // said.
            let had_ids = p.next_track != 0;
            let given = p.give_track_ids();
            if had_ids && given > 0 {
                notes.push(format!(
                    "project: {given} of its tracks had no lasting id, or shared one; they have new ones"
                ));
            }
            // Each clip's lasting id (Arrange 1.1), the same way.
            let had_ids = p.next_clip != 0;
            let given = p.give_clip_ids();
            if had_ids && given > 0 {
                notes.push(format!(
                    "project: {given} of its clips had no lasting id, or shared one; they have new ones"
                ));
            }
            // The audio tracks in the track list (phase 1a), and the
            // recordings their clips name (phase 2).
            audio = audio_slots(&p, snap.part(AUDIOTRACKS))?;
            audio_clips(&mut p, snap.part(AUDIOTRACKS), rate)?;
            let mut fx = Box::new([mpfree_notefx::TrackFx::default(); mpfree_seq::MAX_TRACKS]);
            for (t, tr) in p.tracks.iter().enumerate().take(mpfree_seq::MAX_TRACKS) {
                fx[t] = tr.note_fx;
            }
            note_fx = Some(fx);
            let host = TimeHost::with_project(rate, tempo.unwrap_or(120.0), p)
                .map_err(|e| format!("its clips can't be played ({e})"))?;
            Some(Box::new(host))
        }
    };
    let mut mix = match snap.part(MIXER) {
        None => None,
        Some(text) => {
            let mut m =
                mixer_load(text, snap.part(MOD), rate, plugins).map_err(|e| cant(MIXER, e))?;
            m.note_fx = note_fx;
            Some(Box::new(m))
        }
    };
    let synth = match snap.part(SYNTH) {
        None => None,
        Some(text) => Some(synth_parse(text).map_err(|e| cant(SYNTH, e))?),
    };
    if let Some(m) = &mix {
        notes.extend(m.notes.iter().cloned());
        left_out.extend(m.left_out.iter().cloned());
    }
    let instruments = match snap.part(INSTRUMENTS) {
        None => Vec::new(),
        Some(text) => {
            let (slots, more, left) =
                instruments_read(text, rate, plugins).map_err(|e| cant(INSTRUMENTS, e))?;
            notes.extend(more);
            left_out.extend(left);
            slots
        }
    };
    // Where track 1's own instrument played, in a project saved before
    // Drums was track 1's strip (`MixLoad::track1_own`).
    if let Some(m) = mix.as_mut() {
        m.track1_own = instruments.iter().flatten().any(|l| l.track == 0);
    }
    let mut instrument_list = instrument_list(snap, &mut notes);
    let held = instruments
        .iter()
        .flatten()
        .filter(|l| l.track < crate::instrument_list::TRACKS)
        .fold(0u128, |bits, l| bits | 1 << l.track);
    own_ids(&mut instrument_list, held, &mut notes);
    let held_free = instruments
        .iter()
        .flatten()
        .filter_map(|l| l.track.checked_sub(crate::instrument_list::TRACKS))
        .filter(|&n| n < crate::instrument_list::FREE)
        .fold(0u16, |bits, n| bits | 1 << n);
    free_ids(&mut instrument_list, held_free, &mut notes);
    let (track_kits, sends) = match snap.part(TRACK_KITS) {
        None => (Vec::new(), Vec::new()),
        Some(text) => {
            let picks = track_kits_parse(text).map_err(|e| cant(TRACK_KITS, e))?;
            tracks_play(picks, &instrument_list, &mut notes, &mut left_out)
        }
    };
    // Its patches (live shows C1); none plays the keys as routed.
    let patch_list = match snap.part(PATCHES) {
        None => mpfree_patch::Patches::default(),
        Some(text) => {
            mpfree_patch::Patches::parse(text).map_err(|e| cant(PATCHES, e.to_string()))?
        }
    };
    Ok(Opening {
        tempo,
        swing,
        time,
        mix,
        synth,
        arp: snap.part(ARP).map(str::to_string),
        perform: snap.part(PERFORM).map(str::to_string),
        xy: snap.part(XY).map(str::to_string),
        instruments,
        track_kits,
        sends,
        instrument_list,
        pads: snap.part(PADS).map(str::to_string),
        tunings: snap.part(TUNINGS).map(str::to_string),
        notes,
        left_out,
        what: what.to_string(),
        // Always: a project without loops or audio tracks has none, not
        // the last project's.
        clear_loops: true,
        clear_audio: true,
        audio_slots: audio,
        patches: Some(crate::patch_in::PatchRig::of(&patch_list)),
        patch_list,
    })
}

// ------------------------------------------------------------ learned controls

/// The MIDI part `text` as the project opens, with each learned
/// control kept with the project that names a kit's pad or a synth by its
/// track (`t3.pad5.2`, `t3.inst.12`: a project saved before sampler step
/// 16) moved up to name what that track plays (the opening's
/// [`Opening::track_kits`], [`Opening::sends`] and list), by its number in
/// the list
/// (`kit9.pad5.2`, `i9.12`), so it stays on that sound when the track
/// picks another. A pad's setting names the track's kit (none for a track
/// on the synth); a synth's knob the track's own instrument, the one it
/// plays by a send, else the shared synth, as Learn turned it before.
/// Controls kept for every project, and every other line, stay as they
/// are. Gives how many moved.
pub fn learns_moved_up(
    text: &str,
    track_kits: &[(usize, Option<usize>)],
    sends: &[(usize, usize)],
    list: &InstrumentList,
) -> (String, usize) {
    use mpfree_midi::learn::Saved;
    use mpfree_play::mpfree_param::{Owner, ParamAddr};
    let number = |id: Option<InstrumentId>| id.and_then(|id| u16::try_from(id.number()).ok());
    let up = |target: ParamAddr| -> Option<ParamAddr> {
        let owner = match target.owner {
            Owner::Pad(t, pad) => {
                let t = usize::from(t);
                let kit = match track_kits.iter().rev().find(|(tt, _)| *tt == t) {
                    Some((_, kit)) => (*kit)?,
                    None => 0,
                };
                Owner::KitPad(number(list.of_kit(kit))?, pad)
            }
            Owner::Inst(t) => {
                let t = usize::from(t);
                let sent = sends.iter().find(|(tt, _)| *tt == t).map(|&(_, h)| h);
                let id = match (list.own_of(t), sent) {
                    (Some(id), _) => Some(id),
                    (None, Some(h)) => list.of_holder(h),
                    (None, None) => Some(InstrumentId::SHARED_SYNTH),
                };
                Owner::Sound(number(id)?)
            }
            _ => return None,
        };
        Some(ParamAddr::new(owner, target.param))
    };
    let mut out = String::with_capacity(text.len());
    let mut moved = 0;
    for line in text.lines() {
        let saved = line
            .split_once('=')
            .filter(|(k, _)| k.trim() == "learn")
            .and_then(|(_, v)| Saved::parse(v.trim()));
        match saved.and_then(|l| up(l.target).map(|t| (l, t))) {
            Some((mut l, target)) => {
                l.target = target;
                out.push_str("learn = ");
                out.push_str(&l.text());
                moved += 1;
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    (out, moved)
}

// ------------------------------------------------------------ what the tracks play

/// Reads the track kits part ([`track_kits_text`]):
///
/// ```text
/// mpfree-track-kits 3
/// track 2 instrument 4
/// track 4 instrument 1
/// ```
///
/// Tracks are numbered from 1, as the screen shows them; gives them from
/// 0, each with the instrument it plays by its id: a kit, the shared
/// synth, another track's own instrument or a free place's. A track past
/// what there is now is the audio loop's to refuse, and an instrument the
/// list hasn't got the opener's ([`opening`]).
pub fn track_kits_parse(text: &str) -> Result<Vec<(usize, InstrumentId)>, String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some(TRACK_KITS_FORMAT) {
        return Err(format!("not a {TRACK_KITS_FORMAT} part"));
    }
    let mut picks = Vec::new();
    for line in lines {
        let w: Vec<&str> = line.split_whitespace().collect();
        let number = |s: &str| s.parse::<usize>().ok().filter(|&n| n >= 1).map(|n| n - 1);
        let instrument = |s: &str| s.parse().ok().and_then(InstrumentId::from_number);
        let pick = match w.as_slice() {
            ["track", t, "instrument", i] => number(t).zip(instrument(i)),
            _ => None,
        };
        match pick {
            Some(p) => picks.push(p),
            None => return Err(format!("can't read \"{line}\"")),
        }
    }
    Ok(picks)
}

// ------------------------------------------------------------ the looper

/// The looper's part's text, its layers' sounds to write (name, audio) and
/// the layers' files to copy (names), from [`loops_part`].
pub type LoopsPart = (String, Vec<(String, Vec<f32>)>, Vec<String>);

/// The looper's part and its layers' sounds for the project's `samples/`,
/// each layer named for its audio (`loop-<id>.wav`), so a layer saved
/// before is not written again. A layer kept as the looper holds it with
/// its recording (audio tracks phase 4c.2) is named by the recording
/// (`loop_<rec>.wav`, its audio as written), which never changes once the
/// layer is closed. The third list is the layers a snapshot save found in
/// their recordings' synced files (phase 4c.4,
/// [`crate::looping::copied`]): the project copies each file whole
/// ([`find_layer_file`]), and no audio of theirs was read.
pub fn loops_part(mut saved: mpfree_looper::save::Saved) -> LoopsPart {
    let mut files = Vec::new();
    let mut copies: Vec<String> = Vec::new();
    for (_, f) in &mut saved.loops {
        for k in 0..f.layers.len() {
            if crate::looping::copied(f, k) {
                let name = f.layers[k].file.clone();
                if !copies.contains(&name) {
                    copies.push(name);
                }
                continue;
            }
            let y = &mut f.layers[k];
            let (n, rec) = y
                .raw
                .as_ref()
                .map_or((2 * f.frames, 0), |r| (2 * r.size, r.rec));
            let mut audio = std::mem::take(&mut y.audio);
            audio.truncate(n);
            y.file = match rec {
                0 => format!("loop-{}.wav", audio_id(&audio, saved.rate)),
                rec => format!("loop_{rec:032x}.wav"),
            };
            if !files.iter().any(|(name, _)| *name == y.file) {
                files.push((y.file.clone(), audio));
            }
        }
    }
    copies.retain(|c| !files.iter().any(|(name, _)| name == c));
    (mpfree_looper::save::to_text(&saved), files, copies)
}

/// Where a loop layer's synced file `name` (`loop_<rec>.wav`, phase 4c.3)
/// is now, for a save to copy it: the audio tracks' work folder, where it
/// was written, until a project save holds a copy and the work folder's
/// goes (`Files::saved_into`); then the samples of the project it was
/// saved into or opened from, newest first (`dirs`). Regular files only.
pub fn find_layer_file(
    name: &str,
    work: Option<&std::path::Path>,
    dirs: &[std::path::PathBuf],
) -> Option<std::path::PathBuf> {
    work.into_iter()
        .chain(dirs.iter().rev().map(|d| d.as_path()))
        .map(|d| d.join(name))
        .find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file()))
}

/// 128 bits for a layer's audio: two FNV-1a lanes over the samples' bits,
/// the rate and the length, each mixed at the end (splitmix64).
fn audio_id(audio: &[f32], rate: u32) -> String {
    let (mut a, mut b) = (0xcbf2_9ce4_8422_2325u64, 0x6c62_272e_07bb_0142u64);
    for x in std::iter::once(rate)
        .chain(std::iter::once(audio.len() as u32))
        .chain(audio.iter().map(|v| v.to_bits()))
    {
        a = (a ^ u64::from(x)).wrapping_mul(0x0000_0100_0000_01b3);
        b = (b ^ u64::from(x.rotate_left(16))).wrapping_mul(0x9e37_79b9_7f4a_7c15 | 1);
    }
    let mix = |mut z: u64| {
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    format!("{:016x}{:016x}", mix(a), mix(b))
}

/// Reads the looper's part and each layer's sound (`read` gives a file's
/// bytes from the project's `samples/`). The files can be big: run it off
/// the screen thread. A loop whose sound can't be read is left out, with
/// a line saying so; the third list says what was left out, a few words
/// each ([`Opening::left_out`]).
pub fn loops_open(
    text: &str,
    read: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Read<mpfree_looper::save::Saved>, String> {
    let mut saved = mpfree_looper::save::from_text(text)?;
    let mut notes = Vec::new();
    let mut left = Vec::new();
    saved.loops.retain_mut(|(n, f)| {
        for y in &mut f.layers {
            match read(&y.file).and_then(|b| mpfree_looper::save::from_wav(&b)) {
                Ok((audio, _)) => y.audio = audio,
                Err(e) => {
                    notes.push(format!(
                        "project: loop {} wasn't opened ({}: {e})",
                        *n + 1,
                        y.file
                    ));
                    left.push(format!("loop {}", *n + 1));
                    return false;
                }
            }
        }
        true
    });
    Ok((saved, notes, left))
}

/// A part read off the screen thread: the part, lines for the log, and
/// what was left out, a few words each ([`Opening::left_out`]).
pub type Read<T> = (T, Vec<String>, Vec<String>);

// ------------------------------------------------------------ the audio tracks

/// A take's sound for the project's `samples/`, under the name its take
/// line gives.
#[derive(Debug, PartialEq)]
pub enum TakeAudio {
    /// A finished file that holds the whole take, copied in as it is: a
    /// take recorded to its file, or one a project opened
    /// (`mpfree_audiotracks::save::TakeFile::path`).
    Copy {
        file: String,
        from: std::path::PathBuf,
    },
    /// Samples (interleaved) to write as a WAV, with their channels: a take
    /// with no finished file of its own.
    Write {
        file: String,
        audio: Vec<f32>,
        channels: usize,
    },
}

impl TakeAudio {
    pub fn file(&self) -> &str {
        match self {
            TakeAudio::Copy { file, .. } | TakeAudio::Write { file, .. } => file,
        }
    }
}

/// The audio tracks' part and their takes' sounds for the project's
/// `samples/`, each under the name the audio tracks gave it: a recorded
/// take's file, `NAME_ID.wav`; a take opened keeps its name; any other is
/// `take_ID.wav` (ID its lasting id). A name the project already has is
/// not written again by the save. The audio is moved, not copied.
pub fn audio_part(mut saved: mpfree_audiotracks::save::Saved) -> (String, Vec<TakeAudio>) {
    let mut files: Vec<TakeAudio> = Vec::new();
    for k in &mut saved.takes {
        if k.file.is_empty() {
            k.file = format!("take_{}.wav", k.rec);
        }
        let audio = std::mem::take(&mut k.audio);
        if files.iter().any(|f| f.file() == k.file) {
            continue;
        }
        files.push(match k.path.take() {
            Some(from) => TakeAudio::Copy {
                file: k.file.clone(),
                from,
            },
            None => TakeAudio::Write {
                file: k.file.clone(),
                audio,
                channels: k.channels,
            },
        });
    }
    (mpfree_audiotracks::save::to_text(&saved), files)
}

/// Reads the audio tracks' part and each take's sound (`find` gives where
/// a file of the project's `samples/` is); `rate` is the sound's. Each
/// take keeps where its file is (`path`), so a later save copies it from
/// there. The files can be big: run it off the screen thread. A take whose
/// sound can't be read, or isn't the take's, is left out with the regions
/// playing it, and a line says so (and the third list).
///
/// With `streams` (takes play from their files, phase 3b), a take's sound
/// isn't read: its file's header is checked and the take opens as its
/// file ([`mpfree_audiotracks::host::AudioHost::load`]). Takes recorded
/// at another rate, and a second take of one recording, are still read.
///
/// Takes recorded at another rate are converted to `rate`
/// ([`mpfree_audiotracks::save::Saved::convert`]), so they play at their
/// own speed and pitch, and a line says so; with `streams` the host then
/// writes each to a file of its own and plays it from there.
pub fn audio_open(
    text: &str,
    rate: u32,
    streams: bool,
    find: impl Fn(&str) -> Result<std::path::PathBuf, String>,
) -> Result<Read<mpfree_audiotracks::save::Saved>, String> {
    let mut saved = mpfree_audiotracks::save::from_text(text)?;
    let mut notes = Vec::new();
    let mut left = Vec::new();
    let converts = saved.rate != rate;
    if converts {
        notes.push(format!(
            "project: the audio tracks were recorded at {} Hz; their takes were converted to {rate} Hz to play at their own speed",
            saved.rate
        ));
    }
    let mut gone = Vec::new();
    let headers_only = streams && saved.rate == rate;
    let mut recs = std::collections::HashSet::new();
    saved.takes.retain_mut(|k| {
        let got = find(&k.file).and_then(|path| {
            if headers_only && recs.insert(k.rec) {
                return mpfree_audiotracks::streaming::check_file(&path, k.channels, k.frames, rate)
                    .map(|()| (Vec::new(), path));
            }
            let (audio, ch, _) = std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|b| mpfree_audiotracks::save::from_wav(&b))?;
            if ch != k.channels || audio.len() != k.frames * k.channels {
                Err("not this take's sound".to_string())
            } else {
                Ok((audio, path))
            }
        });
        match got {
            Ok((audio, path)) => {
                k.audio = audio;
                k.path = Some(path);
                true
            }
            Err(e) => {
                notes.push(format!(
                    "project: a take of audio {} wasn't opened ({}: {e}); the regions playing it are left out",
                    k.track + 1,
                    k.file
                ));
                left.push(format!("a take of audio {}", k.track + 1));
                gone.push(k.id);
                false
            }
        }
    });
    if !gone.is_empty() {
        for t in &mut saved.tracks {
            t.regions.retain(|r| !gone.contains(&r.take));
        }
    }
    if converts {
        // Each take read whole (none by its header only): converted, and
        // the regions playing it scaled with it.
        saved.convert(rate);
    }
    Ok((saved, notes, left))
}

/// The audio tracks' places in the track list as a project opens (the
/// audio tracks rethink, phase 1a): which project track each of the audio
/// engine's tracks plays ([`crate::audiotracks::Slots`]), from the clips
/// part's project `p` and the audio tracks part (`part`, None without
/// one). Checked before anything changes, so a refusal changes nothing.
///
/// - The part names its tracks by id: each must be an audio track of `p`,
///   and each keeps its engine track.
/// - An audio track of `p` that the part doesn't name gets a free engine
///   track.
///
/// Refused when the part can't be read (a part an older mpfree saved,
/// before audio tracks were tracks, among them), or when the audio tracks
/// are more than the engine's [`mpfree_audiotracks::MAX_TRACKS`].
pub fn audio_slots(
    p: &mpfree_seq::Project,
    part: Option<&str>,
) -> Result<crate::audiotracks::Slots, String> {
    use mpfree_audiotracks::save::{from_text, OLDER};
    use mpfree_seq::TrackId;
    let mut slots = crate::audiotracks::Slots::default();
    if let Some(text) = part {
        let saved = from_text(text).map_err(|e| match e.as_str() {
            OLDER => format!("its audio tracks were {OLDER}"),
            _ => format!("its audio tracks can't be read ({e})"),
        })?;
        for t in &saved.tracks {
            let id = TrackId(t.id);
            let ok = p.track_with(id).is_some_and(|i| p.tracks[i].is_audio());
            if !ok {
                return Err(format!(
                    "its audio tracks part names audio {} for a track it hasn't got",
                    t.index + 1
                ));
            }
            slots.0[t.index] = id;
        }
    }
    for t in &p.tracks {
        if !t.is_audio() || slots.slot_of(t.id).is_some() {
            continue;
        }
        let Some(s) = slots.free() else {
            return Err(format!(
                "it has more audio tracks than the {} this MPFree plays",
                mpfree_audiotracks::MAX_TRACKS
            ));
        };
        slots.0[s] = t.id;
    }
    Ok(slots)
}

/// The audio clips of `p` against the project's recordings (the take
/// lines of the audio tracks part, `part`): every recording a clip names
/// is there, and the last region's has the frame the clip ends on, or the
/// open stops, saying which clip. Recordings made at another rate are
/// converted to `rate` as they go in (`audio_open`), so the clips' frame
/// counts are scaled to match ([`mpfree_seq::AudioClip::convert`]).
pub fn audio_clips(
    p: &mut mpfree_seq::Project,
    part: Option<&str>,
    rate: u32,
) -> Result<(), String> {
    let saved = match part.map(mpfree_audiotracks::save::from_text) {
        Some(Ok(s)) => Some(s),
        // Said by `audio_slots`.
        Some(Err(_)) => return Ok(()),
        None => None,
    };
    let frames_of = |rec: mpfree_seq::RecId| {
        saved
            .as_ref()?
            .takes
            .iter()
            .find(|k| k.rec.0 == rec.0)
            .map(|k| k.frames)
    };
    let clips = p
        .cell_clips()
        .map(|(_, _, c)| c)
        .chain(p.arrangement.clips.iter());
    for c in clips {
        let Some(a) = &c.audio else { continue };
        if a.recordings().any(|r| frames_of(r).is_none()) {
            return Err(format!(
                "its audio clip \"{}\" names a recording the project hasn't got",
                c.name
            ));
        }
        let last = a.regions.last().map(|r| r.rec).and_then(frames_of);
        if last.is_some_and(|n| a.last_frame > n as i64) {
            return Err(format!(
                "its audio clip \"{}\" ends past the end of its recording",
                c.name
            ));
        }
    }
    if let Some(s) = saved.filter(|s| s.rate != rate) {
        for t in &mut p.tracks {
            for (_, c) in t.slots.iter_mut() {
                if let Some(a) = &mut c.audio {
                    a.convert(s.rate, rate);
                }
            }
        }
        let song: Vec<_> = p
            .arrangement
            .clips
            .iter()
            .filter(|c| c.audio.is_some())
            .map(|c| c.id)
            .collect();
        for id in song {
            if let Some(a) = p
                .arrangement
                .clips
                .get_mut(id)
                .and_then(|c| c.audio.as_mut())
            {
                a.convert(s.rate, rate);
            }
        }
    }
    Ok(())
}

/// New project: the parts the app started with, and an empty song, its
/// song list linked to it (the Arrange refactor's 4b.4).
pub fn new_snapshot(d: &Defaults) -> Snapshot {
    let clips = crate::time::new_project();
    Snapshot {
        meta: mpfree_library::Meta {
            tempo: d.tempo,
            extra: vec![
                (FORMAT_KEY.to_string(), FORMAT.to_string()),
                (
                    SWING.to_string(),
                    swing_text(mpfree_transport::time::Swing::default()),
                ),
            ],
            ..Default::default()
        },
        parts: vec![
            (CLIPS.to_string(), mpfree_seq::save::to_text(&clips)),
            (MIXER.to_string(), d.mixer.clone()),
            (MOD.to_string(), d.modu.clone()),
            (SYNTH.to_string(), d.synth.clone()),
            (INSTRUMENT_LIST.to_string(), InstrumentList::new().text()),
        ],
    }
}

// ------------------------------------------------------------ old strip targets

/// Whether the project was saved since Drums became track 1's strip
/// (sampler R3 part 4b): its mixer part has a `track1` line
/// ([`mixer_text_lent`]).
fn saved_since_4b(snap: &Snapshot) -> bool {
    snap.part(MIXER)
        .is_some_and(|t| t.lines().any(|l| l.trim_start().starts_with("track1 ")))
}

/// What [`old_strip_targets`] did to a project saved before part 4b.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OldStripTargets {
    /// Lanes on tracks 2 and up that named the track's strip or one of its
    /// inserts, now naming that strip by number, so they move what they did.
    pub lanes: usize,
    /// Such lanes left as they were, because the clip already had a lane on
    /// that strip's parameter (they now move the track's own strip).
    pub clashes: usize,
    /// Step locks on tracks 2 and up on the track's strip: a lock can only
    /// name its own track's ([`mpfree_seq::Lock::addr`]). Most came from the
    /// step lanes, which meant the track's own strip, so they are kept and
    /// now reach it (the sequencer thread's call, 18 Nov).
    pub strip_locks: usize,
    /// Step locks on tracks 2 and up on an insert: only a knob on another
    /// strip's effect (Synth's, Loop's, Audio's) made those, and kept they
    /// would turn whatever effect has that slot id on the track's own
    /// strip, so they are dropped.
    pub effect_locks: usize,
}

impl OldStripTargets {
    /// The open's log line.
    pub fn line(&self) -> String {
        let mut parts = Vec::new();
        if self.lanes > 0 {
            parts.push(format!(
                "{} lanes on tracks 2 and up keep the strip they moved (Synth, Loop, Audio or another, now named by number)",
                self.lanes
            ));
        }
        if self.clashes > 0 {
            parts.push(format!(
                "{} such lanes clashed with a lane already there and now move their track's own strip",
                self.clashes
            ));
        }
        if self.strip_locks > 0 {
            parts.push(format!(
                "{} strip locks on tracks 2 and up now reach their track's own strip",
                self.strip_locks
            ));
        }
        if self.effect_locks > 0 {
            parts.push(format!(
                "{} effect locks on tracks 2 and up dropped: they turned another strip's effects (Synth, Loop or Audio), not this track's",
                self.effect_locks
            ));
        }
        format!(
            "project: saved before Drums was track 1's strip: {}",
            parts.join("; ")
        )
    }
}

/// Where a clip on track `t` reached with "this track's strip" (or an
/// insert on it) before sampler R3 part 4b: mixer track `t`, by number
/// (`OnTrack::on` used the track as the strip: Synth for track 2, Loop
/// for 3, Audio for 4). Track 1's reached Drums, as it does now.
fn old_strip_target(
    target: mpfree_seq::mpfree_moves::Target,
    t: u8,
) -> Option<mpfree_seq::mpfree_moves::Target> {
    use mpfree_seq::mpfree_moves::Target;
    use mpfree_seq::mpfree_param::{OnTrack, Owner, ParamAddr, Strip};
    let Target::Track(rel) = target else {
        return None;
    };
    let owner = match rel.on {
        OnTrack::Strip => Owner::Strip(Strip::Track(t)),
        OnTrack::Insert(uid) => Owner::Insert(Strip::Track(t), uid),
        _ => return None,
    };
    (t > 0).then_some(Target::Fixed(ParamAddr::new(owner, rel.param)))
}

/// A clip's lanes with the old strip targets of track `t` named by their
/// strip (`old_strip_target`): (rewritten, clashed). Allocates, once.
fn old_strip_lanes(m: &mut mpfree_seq::mpfree_moves::Moves, t: u8) -> (usize, usize) {
    if !m
        .lanes()
        .iter()
        .any(|l| old_strip_target(l.target, t).is_some())
    {
        return (0, 0);
    }
    let (mut moved, mut clashed) = (0, 0);
    let mut out = mpfree_seq::mpfree_moves::Moves::new();
    let taken: Vec<_> = m.lanes().iter().map(|l| l.target).collect();
    for l in m.lanes() {
        let target = match old_strip_target(l.target, t) {
            Some(fixed) if !taken.contains(&fixed) => {
                moved += 1;
                fixed
            }
            Some(_) => {
                clashed += 1;
                l.target
            }
            None => l.target,
        };
        // The lanes were checked as they were read; the same points under
        // another target fit as well.
        let _ = out
            .reserve(target, l.map, l.points.len())
            .and_then(|_| out.restore(target, l.map, 0, u32::MAX, &l.points));
    }
    *m = out;
    (moved, clashed)
}

/// A clip's step locks on track 2 and up (`old_strip_targets`): those on
/// the track's strip are kept and counted, those on an insert dropped and
/// counted.
fn old_strip_locks(locks: &mut Vec<mpfree_seq::Lock>, out: &mut OldStripTargets) {
    use mpfree_seq::mpfree_param::OnTrack;
    out.strip_locks += locks.iter().filter(|l| l.addr.on == OnTrack::Strip).count();
    let before = locks.len();
    locks.retain(|l| !matches!(l.addr.on, OnTrack::Insert(_)));
    out.effect_locks += before - locks.len();
}

/// A project saved before Drums was track 1's strip (sampler R3 part 4b)
/// plays as it did: each clip on track 2 and up whose lanes named "this
/// track's strip" or one of its inserts now names the strip they moved
/// (`old_strip_target`), its Original's too. A step lock can only name its
/// own track's strip: one there now reaches it, one on an insert is
/// dropped (`old_strip_locks`). Track 1's reach Drums, as before.
pub fn old_strip_targets(p: &mut mpfree_seq::Project) -> OldStripTargets {
    let mut out = OldStripTargets::default();
    for (t, track) in p.tracks.iter_mut().enumerate().skip(1) {
        let Ok(t) = u8::try_from(t) else {
            break;
        };
        for clip in track.slots.clips_mut() {
            let (moved, clashed) = old_strip_lanes(&mut clip.moves, t);
            out.lanes += moved;
            out.clashes += clashed;
            old_strip_locks(&mut clip.locks, &mut out);
            if let Some(o) = clip.original.as_mut() {
                let (moved, clashed) = old_strip_lanes(&mut o.moves, t);
                out.lanes += moved;
                out.clashes += clashed;
                old_strip_locks(&mut o.locks, &mut out);
            }
        }
    }
    out
}

// ------------------------------------------------------------ the mixer

/// A strip as text: `in0`, `ps3`, `t1`, `bus0`, `ret0`, `master`.
pub fn strip_text(s: StripId) -> String {
    match s {
        StripId::Input(n) => format!("in{n}"),
        StripId::Pad(n) => format!("ps{n}"),
        StripId::Track(n) => format!("t{n}"),
        StripId::Bus(n) => format!("bus{n}"),
        StripId::Return(n) => format!("ret{n}"),
        StripId::Master => "master".to_string(),
    }
}

pub fn parse_strip(w: &str) -> Option<StripId> {
    let n = |p: &str| -> Option<usize> {
        let d = w.strip_prefix(p)?;
        (!d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            .then(|| d.parse().ok())
            .flatten()
    };
    if w == "master" {
        return Some(StripId::Master);
    }
    n("ps")
        .map(StripId::Pad)
        .or_else(|| n("in").map(StripId::Input))
        .or_else(|| n("bus").map(StripId::Bus))
        .or_else(|| n("ret").map(StripId::Return))
        .or_else(|| n("t").map(StripId::Track))
}

/// Whether a strip control belongs to the project. Not the master fader
/// (it is the Level, the room's, never louder from a file), not the line
/// input's source, monitoring and arming (they follow Prefs and the
/// looper), not a pad channel's mute (kept on their own, `chanmutes`).
pub(crate) fn saved_control(s: StripId, id: u16) -> bool {
    if !mpfree_fx::mixer_param_applies(s, id) {
        return false;
    }
    match s {
        StripId::Master => id != mx::VOLUME,
        StripId::Input(_) => !matches!(id, mx::SOURCE | mx::MONITOR | mx::ARM),
        StripId::Pad(_) => id != mx::MUTE,
        _ => true,
    }
}

/// Whether `st` is a track's own instrument channel with nothing set:
/// every control at its default and no effects. The mixer part leaves these
/// out (a mixer has one for every sequencer track, up to 128), and an open
/// sets the ones a project leaves out back to their defaults
/// ([`crate::mixing::MixHost::tend_open`]).
pub fn untouched_channel(mixer: &Mixer, st: StripId) -> bool {
    let spare = match st {
        StripId::Track(t) => t >= crate::mixing::TRACKS,
        // A pad channel past kit 1's A1-A16: lent only while it has
        // something set (`mixing::PadChannels`).
        StripId::Pad(p) => p >= crate::mixing::PADS,
        _ => false,
    };
    spare
        && mixer.chain(st).is_none_or(|c| c.is_empty())
        && mpfree_fx::strip_params()
            .iter()
            .filter(|p| saved_control(st, p.id))
            .all(|p| mixer.param(st, p.id) == p.default)
}

/// The mixer part: every strip's controls (but [`untouched_channel`]s),
/// then each insert with its parameters (and a plugin's state, base64), and
/// kit 1's pad channels muted in the Mix tab (`chanmutes`, a bit each, only
/// if any). A mixer of the app's adds the pads its lent pad channels are
/// lent to and where track 1 plays ([`mixer_text_lent`]); here it plays
/// into Drums.
///
/// ```text
/// mpfree-mixer 2
/// chanmutes 5
/// track1 t0
/// strip t0 0=-3 1=0 3=0 4=0 5=0 6=-80 ...
/// insert t0 1 1 mpfree.fx.dj_filter
/// param 0 0.5
/// insert master 4 1 clap:com.example.verb file=verb.clap key=t1
/// state AAECAw==
/// ```
pub fn mixer_text(mixer: &Mixer, pad_mutes: u16) -> String {
    let drums = StripId::Track(crate::mixing::DRUMS);
    mixer_text_lent(mixer, pad_mutes, &[], drums, &[])
}

/// Whether mixer text `text` has settings on a kit strip a kit holds (a
/// `kitstrip` line's strip with a `strip` or `insert` line of its own):
/// what the [`KIT_STRIPS_NEED`] need is written for. A plain strip isn't: an
/// older build plays its kit on the pad channels and loses nothing.
pub fn kit_strip_settings(text: &str) -> bool {
    text.lines()
        .filter_map(|l| l.strip_prefix("kitstrip "))
        .filter_map(|l| l.split(' ').next())
        .any(|st| {
            text.lines().any(|l| {
                let mut w = l.split(' ');
                matches!(w.next(), Some("strip" | "insert")) && w.next() == Some(st)
            })
        })
}

/// [`mixer_text`], with a `lent` line for each pad channel lent to a pad
/// (its strip, kit and pad): `lent ps16 1 20` is kit 2's pad B5; the
/// `track1` line, the strip track 1 plays into (`t0`, Drums, or `t4`, its
/// old own channel: [`MixLoad::track1`]); and a `kitstrip` line for each
/// kit strip a kit holds (its strip and kit, sampler step 15d):
/// `kitstrip t148 6` is kit 7's.
pub fn mixer_text_lent(
    mixer: &Mixer,
    pad_mutes: u16,
    lent: &[(StripId, usize, usize)],
    track1: StripId,
    places: &[Option<u8>],
) -> String {
    let mut s = String::with_capacity(4096);
    s.push_str(MIXER_FORMAT);
    s.push('\n');
    // Kit 1's 16 pad channels muted in the Mix tab (their sound, for
    // every track). A pad mute is a track's since the instrument
    // redesign's step 10, saved on the track; the old `padmutes` and
    // `padsolos` lines are only read ([`MixLoad::old_pad_mutes`]).
    if pad_mutes != 0 {
        let _ = writeln!(s, "chanmutes {pad_mutes}");
    }
    let _ = writeln!(s, "track1 {}", strip_text(track1));
    for &(st, kit, pad) in lent {
        let _ = writeln!(s, "lent {} {kit} {pad}", strip_text(st));
    }
    for (n, kit) in places.iter().enumerate() {
        if let Some(kit) = kit {
            let st = StripId::Track(crate::mixing::kit_channel(n));
            let _ = writeln!(s, "kitstrip {} {kit}", strip_text(st));
        }
    }
    let strips: Vec<StripId> = mixer
        .strips()
        .filter(|&st| !untouched_channel(mixer, st))
        .collect();
    for &st in &strips {
        let _ = write!(s, "strip {}", strip_text(st));
        for p in mpfree_fx::strip_params() {
            if saved_control(st, p.id) {
                let _ = write!(s, " {}={}", p.id, mixer.param(st, p.id));
            }
        }
        s.push('\n');
    }
    for &st in &strips {
        let Some(chain) = mixer.chain(st) else {
            continue;
        };
        for slot in 0..chain.len() {
            let (Some(node), Some(uid)) = (chain.node(slot), chain.uid(slot)) else {
                continue;
            };
            let _ = write!(
                s,
                "insert {} {uid} {} {}",
                strip_text(st),
                u8::from(chain.is_on(slot)),
                node.info().id
            );
            if let Some(k) = mixer.key(st, slot) {
                let _ = write!(s, " key={}", strip_text(k));
            }
            for (k, v) in node.save_extras() {
                if word_ok(&k) && word_ok(&v) && k != "key" {
                    let _ = write!(s, " {k}={v}");
                }
            }
            s.push('\n');
            for p in node.params() {
                if !p.readonly {
                    let _ = writeln!(s, "param {} {}", p.id, node.param(p.id));
                }
            }
            if let Some(state) = node.save_state() {
                let _ = writeln!(s, "state {}", base64(&state));
            }
        }
    }
    s
}

/// A word that fits a `key=value` on one line.
fn word_ok(w: &str) -> bool {
    !w.is_empty() && !w.contains(char::is_whitespace) && !w.contains('=')
}

/// An insert as a project has it, with the strip keying it (if any).
pub type Keyed = (Insert, Option<StripId>);

/// An insert being read: its strip, slot id, on or off, node and key.
type Reading = (StripId, u16, bool, Box<dyn Node>, Option<StripId>);

/// The mixer as a project had it, built here (the effects made and set)
/// for the audio loop to swap in ([`crate::mixing::MixHost::open`]).
pub struct MixLoad {
    /// Kit 1's 16 pad channels muted in the Mix tab (`chanmutes`).
    pub pad_mutes: u16,
    /// A project saved before the instrument redesign's step 10 muted and
    /// soloed kit 1's pads A1-A16 here (`padmutes`, `padsolos`), on their
    /// channels, for every track on kit 1: the app gives them to each
    /// track that plays kit 1 as it opens (a pad mute is a track's now).
    pub old_pad_mutes: u16,
    pub old_pad_solos: u16,
    /// The pad channels lent to pads: strip, kit and pad.
    pub lent: Vec<(StripId, u8, u8)>,
    /// The kit each kit strip held (`kitstrip`, sampler step 15d), so a
    /// kit opens on the strip, and with the settings, it had.
    pub kit_strips: [Option<u8>; crate::mixing::KIT_STRIPS],
    /// The strip track 1 played into when the project was saved (its
    /// `track1` line): Drums, or its old own channel (`MixHost::old_first`).
    /// None for a project saved before Drums was track 1's strip (sampler
    /// R3 part 4b); Drums, said in `notes`, for a strip it can't be.
    pub track1: Option<StripId>,
    /// Track 1 has its own instrument in the project (set by [`opening`]
    /// from the instruments part): in a project saved before part 4b it
    /// played into its own channel, so it keeps that.
    pub track1_own: bool,
    pub strips: Vec<(StripId, Vec<(u16, f32)>)>,
    /// Each strip's inserts, in order.
    pub chains: Vec<(StripId, Vec<Keyed>)>,
    /// The mod engine's part, loaded once the inserts are in.
    pub modu: Option<String>,
    /// The project's tracks' MIDI effects, so the mod engine's part can
    /// name their settings when it loads (`ModMix::set_note_fx`).
    pub note_fx: Option<Box<[mpfree_notefx::TrackFx; mpfree_seq::MAX_TRACKS]>>,
    pub notes: Vec<String>,
    /// What was left out, a few words each ([`Opening::left_out`]).
    pub left_out: Vec<String>,
    /// Keys set once their inserts are in: (strip, slot, key strip).
    /// Filled by the audio loop as it puts them in.
    pub keys: Vec<(StripId, usize, StripId)>,
}

/// Makes the effect a project names: a built-in one (`mpfree_fx_ui::make`)
/// or a plugin (`clap:...`), started in its own process by the rack
/// (which waits for it: the screen thread's job). Err says why not, with
/// the plugin's file (`file=` in `extras`) when it isn't there.
pub fn make_node(
    id: &str,
    extras: &[(String, String)],
    plugins: &crate::plugins::Plugins,
) -> Result<Box<dyn Node>, String> {
    if crate::plugins::Plugins::is_plugin(id) {
        return make_plugin(id, extras, plugins);
    }
    mpfree_fx_ui::make(id).ok_or_else(|| "this build can't make it".to_string())
}

/// A plugin a project names, started by the rack; Err names its file
/// (`file=` in `extras`) when this stick hasn't got it.
fn make_plugin(
    id: &str,
    extras: &[(String, String)],
    plugins: &crate::plugins::Plugins,
) -> Result<Box<dyn Node>, String> {
    check_plugin(id, extras, plugins)?;
    plugins.make(id)
}

/// Whether plugin `id` is on this stick; if not, which file the project
/// names.
fn check_plugin(
    id: &str,
    extras: &[(String, String)],
    plugins: &crate::plugins::Plugins,
) -> Result<(), String> {
    if plugins.find(id).is_none() {
        let file = extras
            .iter()
            .find(|(k, _)| k == "file")
            .map_or(String::new(), |(_, f)| format!(" ({f})"));
        return Err(format!(
            "the plugin{file} isn't in files/plugins/ on this stick"
        ));
    }
    Ok(())
}

/// Reads the mixer part and builds its effects (allocates: not on the
/// audio thread). An effect this build can't make is left out, with a
/// line saying so; a strip the mixer hasn't got is skipped.
pub fn mixer_load(
    text: &str,
    modu: Option<&str>,
    rate: u32,
    plugins: &crate::plugins::Plugins,
) -> Result<MixLoad, String> {
    let mut lines = text.lines().enumerate();
    let version = lines
        .next()
        .and_then(|(_, l)| {
            l.trim()
                .strip_prefix(MIXER_WORD)?
                .trim()
                .parse::<u32>()
                .ok()
        })
        .filter(|v| (1..=mpfree_fx::MIXER_VERSION).contains(v))
        .ok_or_else(|| format!("not an {MIXER_FORMAT} part"))?;
    let mut out = MixLoad {
        pad_mutes: 0,
        old_pad_mutes: 0,
        old_pad_solos: 0,
        lent: Vec::new(),
        kit_strips: [None; crate::mixing::KIT_STRIPS],
        track1: None,
        track1_own: false,
        strips: Vec::new(),
        chains: Vec::new(),
        modu: modu.map(str::to_string),
        note_fx: None,
        notes: Vec::new(),
        left_out: Vec::new(),
        // Room for every key, so the audio loop never grows it.
        keys: Vec::with_capacity(64),
    };
    // The insert being read: its node and slot settings, or None when it
    // was left out (its params and state are skipped too).
    let mut open: Option<Option<Reading>> = None;
    let finish = |open: &mut Option<Option<Reading>>, out: &mut MixLoad| {
        if let Some(Some((strip, uid, on, node, key))) = open.take() {
            let mut ins = Insert::new(node, rate, PERIOD).with_uid(uid);
            if !on {
                ins = ins.off();
            }
            match out.chains.iter_mut().find(|(s, _)| *s == strip) {
                Some((_, v)) => v.push((ins, key)),
                None => out.chains.push((strip, vec![(ins, key)])),
            }
        }
    };
    for (i, raw) in lines {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || format!("line {}: {line}", i + 1);
        let mut w = line.split_whitespace();
        match w.next() {
            Some("chanmutes") => {
                out.pad_mutes = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
            }
            Some("padmutes") => {
                out.old_pad_mutes = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
            }
            Some("padsolos") => {
                out.old_pad_solos = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
            }
            Some("track1") => {
                let st = w.next().and_then(parse_strip).ok_or_else(bad)?;
                let (drums, old) = (crate::mixing::DRUMS, crate::mixing::TRACKS);
                match st {
                    StripId::Track(t) if t == drums || t == old => out.track1 = Some(st),
                    _ => {
                        out.track1 = Some(StripId::Track(drums));
                        out.notes.push(format!(
                            "project: track 1 can't play into {}; it plays into Drums",
                            strip_text(st)
                        ));
                    }
                }
            }
            Some("lent") => {
                let st = w.next().and_then(parse_strip).ok_or_else(bad)?;
                let kit: u8 = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                let pad: u8 = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                if pad < 128 && kit < 128 {
                    out.lent.push((st, kit, pad));
                }
            }
            Some("kitstrip") => {
                let st = w.next().and_then(parse_strip).ok_or_else(bad)?;
                let kit: u8 = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                let place = match st {
                    StripId::Track(t) => t.checked_sub(crate::mixing::KIT_FIRST),
                    _ => None,
                };
                // Kit 1 never takes one; a strip past the mixer's is left
                // out.
                let fresh = kit > 0 && kit < 128 && !out.kit_strips.contains(&Some(kit));
                if let Some(at) = place.and_then(|n| out.kit_strips.get_mut(n)) {
                    if fresh {
                        *at = Some(kit);
                    }
                }
            }
            Some("strip") => {
                finish(&mut open, &mut out);
                let st = w.next().and_then(parse_strip).ok_or_else(bad)?;
                let mut values = Vec::new();
                for kv in w {
                    let (k, v) = kv.split_once('=').ok_or_else(bad)?;
                    let id: u16 = k.parse().map_err(|_| bad())?;
                    let v: f32 = v.parse().map_err(|_| bad())?;
                    if v.is_finite() && saved_control(st, id) {
                        values.push((id, v));
                    }
                }
                out.strips.push((st, values));
            }
            Some("insert") => {
                finish(&mut open, &mut out);
                let st = w.next().and_then(parse_strip).ok_or_else(bad)?;
                let uid: u16 = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                let on = match w.next() {
                    Some("0") => false,
                    Some("1") => true,
                    _ => return Err(bad()),
                };
                let id = w.next().ok_or_else(bad)?;
                let mut key = None;
                let mut extras = Vec::new();
                for kv in w {
                    let (k, v) = kv.split_once('=').ok_or_else(bad)?;
                    if k == "key" {
                        key = Some(parse_strip(v).ok_or_else(bad)?);
                    } else {
                        extras.push((k.to_string(), v.to_string()));
                    }
                }
                open = Some(match make_node(id, &extras, plugins) {
                    Ok(n) => Some((st, uid, on, n, key)),
                    Err(e) => {
                        out.notes.push(format!(
                            "project: the effect {id} on {} is left out: {e}",
                            strip_text(st)
                        ));
                        out.left_out
                            .push(format!("the effect {id} on {}", crate::mixing::name(st)));
                        None
                    }
                });
            }
            Some("param") => {
                let Some(o) = open.as_mut() else {
                    return Err(bad());
                };
                let id: u16 = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                let v: f32 = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                if let Some((_, _, _, node, _)) = o.as_mut() {
                    // An unknown id (a newer build's) is skipped by the node.
                    if v.is_finite() && node.params().iter().any(|p| p.id == id && !p.readonly) {
                        node.set_param(
                            id,
                            mpfree_fx::mixer_upgrade(version, node.info().id, id, v),
                        );
                    }
                }
            }
            Some("state") => {
                let Some(o) = open.as_mut() else {
                    return Err(bad());
                };
                let bytes = unbase64(w.next().unwrap_or("")).ok_or_else(bad)?;
                if let Some((st, _, _, node, _)) = o.as_mut() {
                    if let Err(e) = node.load_state(&bytes) {
                        out.notes.push(format!(
                            "project: the effect {} on {} didn't take its state ({e})",
                            node.info().id,
                            strip_text(*st)
                        ));
                        out.left_out.push(format!(
                            "the settings of the effect {} on {}",
                            node.info().id,
                            crate::mixing::name(*st)
                        ));
                    }
                }
            }
            // A newer build's line.
            _ => {}
        }
    }
    finish(&mut open, &mut out);
    Ok(out)
}

// ------------------------------------------------------------ the tracks' instruments

/// A holder's name in the log: "track 3", "free place 2".
fn holder_name(holder: usize) -> String {
    match holder.checked_sub(crate::instruments::TRACKS) {
        Some(n) => format!("free place {}", n + 1),
        None => format!("track {}", holder + 1),
    }
}

/// A track's own instrument, or a free place's (step 6), as a project had
/// it, made on the screen thread, for the audio loop to put in
/// (`Instruments::put`).
pub struct Loaded {
    /// Its holder: the track, from 0, or the free place
    /// (`instruments::free`).
    pub track: usize,
    pub instrument: mpfree_track::Instrument,
    pub held: crate::instruments::Held,
}

/// The instruments part: a `track` line for each track that has its own
/// instrument (numbered from 1, as the screen shows them) with its node
/// id and `key=value` extras, then a `sound` line for each line of a
/// sound's design (its effects and macros: `mpfree_instruments::Sound`),
/// then its parameters and a plugin's state.
/// Called on the audio thread when a project is saved (a few small
/// allocations, once): a plugin's state is its last snapshot, never a
/// round trip.
///
/// A free place's instrument (step 6) is a `free` block the same way,
/// numbered from 1, after the tracks'.
///
/// ```text
/// mpfree-instruments 2
/// track 2 mpfree.fm
/// param 0 5
/// track 3 mpfree.keys
/// sound fx.1 = mpfree.fx.ensemble
/// sound macro.1 = Space
/// sound macro.1.map = fx-1.mix 0 80 linear
/// param 64512 40
/// track 4 clap:org.example.synth file=synth.clap
/// param 0 0.5
/// state AAECAw==
/// free 1 mpfree.poly
/// param 0 3
/// ```
pub fn instruments_text(inst: &crate::instruments::Instruments) -> String {
    use crate::instruments::{HOLDERS, TRACKS};
    let mut s = String::with_capacity(1024);
    s.push_str(INSTRUMENTS_FORMAT);
    s.push('\n');
    for t in 0..HOLDERS {
        let Some(node) = inst.node(t) else {
            continue;
        };
        if t < TRACKS {
            let _ = write!(s, "track {} {}", t + 1, node.info().id);
        } else {
            let _ = write!(s, "free {} {}", t - TRACKS + 1, node.info().id);
        }
        let extras = node.save_extras();
        let (design, words): (Vec<_>, Vec<_>) = extras.iter().partition(|(k, _)| is_design_key(k));
        for (k, v) in words {
            if word_ok(k) && word_ok(v) {
                let _ = write!(s, " {k}={v}");
            }
        }
        s.push('\n');
        for (k, v) in design {
            if word_ok(k) && !v.contains(['\n', '\r']) {
                let _ = writeln!(s, "sound {k} = {v}");
            }
        }
        for p in node.params() {
            if !p.readonly {
                let _ = writeln!(s, "param {} {}", p.id, node.param(p.id));
            }
        }
        if let Some(state) = node.save_state() {
            let _ = writeln!(s, "state {}", base64(&state));
        }
    }
    s
}

/// Reads the instruments part and makes each track's instrument (an
/// engine, or a plugin through the rack in its own process), ready to go
/// in: allocates and waits, so not on the audio thread. An instrument that
/// can't be made is left out with a line saying so, and its track plays
/// the kit. Gives the instruments and the lines (the tests'; the open
/// takes what was left out too).
#[cfg(test)]
pub fn instruments_load(
    text: &str,
    rate: u32,
    plugins: &crate::plugins::Plugins,
) -> Result<(Vec<Option<Loaded>>, Vec<String>), String> {
    instruments_read(text, rate, plugins).map(|(slots, notes, _)| (slots, notes))
}

/// The instruments, the lines and what was left out
/// ([`Opening::left_out`]).
type InstrumentsRead = (Vec<Option<Loaded>>, Vec<String>, Vec<String>);

/// [`instruments_load`], with what was left out, a few words each.
fn instruments_read(
    text: &str,
    rate: u32,
    plugins: &crate::plugins::Plugins,
) -> Result<InstrumentsRead, String> {
    let mut lines = text.lines().enumerate();
    // The preset format its settings are in.
    let format = match lines.next().and_then(|(_, l)| instruments_version(l)) {
        Some(v) => v,
        None => return Err(format!("not an {INSTRUMENTS_FORMAT} part")),
    };
    let mut notes = Vec::new();
    let mut left = Vec::new();
    // A track, its node and its plugin instance (0 for an engine).
    type Made = (usize, Box<dyn Node>, u64);
    let mut made: Vec<Made> = Vec::new();
    // The track being read: Some(None) while it is left out (its params
    // and state are skipped too).
    let mut open: Option<Option<Made>> = None;
    // Its sound's design lines, put in before its first param or state
    // (a sound's macros come first among its params, so they are set
    // before what they move).
    let mut design: Vec<(String, String)> = Vec::new();
    for (i, raw) in lines {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || format!("line {}: {line}", i + 1);
        let mut w = line.split_whitespace();
        let first = w.next();
        if !design.is_empty() && first != Some("sound") {
            if let Some(Some(m)) = open.as_mut() {
                design_in(m, &design, format, rate, &mut notes, &mut left);
            }
            design.clear();
        }
        match first {
            Some(kind @ ("track" | "free")) => {
                if let Some(Some(m)) = open.take() {
                    made.push(m);
                }
                let n: usize = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                let id = w.next().ok_or_else(bad)?;
                let mut extras = Vec::new();
                for kv in w {
                    let (k, v) = kv.split_once('=').ok_or_else(bad)?;
                    extras.push((k.to_string(), v.to_string()));
                }
                // A track's from 0, or a free place's holder past them.
                let (whose, holder) = if kind == "track" {
                    (
                        format!("track {n}'s"),
                        n.checked_sub(1).filter(|t| *t < crate::instruments::TRACKS),
                    )
                } else {
                    (
                        format!("free place {n}'s"),
                        n.checked_sub(1)
                            .filter(|k| *k < crate::instruments::FREE)
                            .map(crate::instruments::free),
                    )
                };
                let holder = holder.filter(|h| !made.iter().any(|m| m.0 == *h));
                let instead = if kind == "track" {
                    "the track plays the kit"
                } else {
                    "nothing plays it"
                };
                open = Some(match holder {
                    None => {
                        notes.push(format!(
                            "project: {whose} instrument is left out (no such place, or named twice)"
                        ));
                        left.push(format!("track {n}'s instrument {id}"));
                        None
                    }
                    // Not even made: the most at once already are.
                    Some(_) if made.len() >= crate::instruments::SLOTS => {
                        notes.push(format!(
                            "project: {whose} instrument {id} is left out: {} instruments are loaded already, the most at once; {instead}",
                            crate::instruments::SLOTS
                        ));
                        left.push(format!("track {n}'s instrument {id}"));
                        None
                    }
                    Some(t) => match make_instrument_node(id, &extras, rate, plugins) {
                        Ok((node, instance)) => Some((t, node, instance)),
                        Err(e) => {
                            notes.push(format!(
                                "project: {whose} instrument {id} is left out: {e}; {instead}"
                            ));
                            left.push(format!("track {n}'s instrument {id}"));
                            None
                        }
                    },
                });
            }
            Some("sound") => {
                if open.is_none() {
                    return Err(bad());
                }
                let rest = line["sound".len()..].trim();
                let (k, v) = rest.split_once('=').ok_or_else(bad)?;
                design.push((k.trim().to_string(), v.trim().to_string()));
            }
            Some("param") => {
                let Some(o) = open.as_mut() else {
                    return Err(bad());
                };
                let id: u16 = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                let v: f32 = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                if let Some((_, node, _)) = o.as_mut() {
                    if v.is_finite() && node.params().iter().any(|p| p.id == id && !p.readonly) {
                        let v = if format < mpfree_node::preset::VERSION {
                            node.upgrade(format, id, v)
                        } else {
                            v
                        };
                        node.set_param(id, v);
                    }
                }
            }
            Some("state") => {
                let Some(o) = open.as_mut() else {
                    return Err(bad());
                };
                let bytes = unbase64(w.next().unwrap_or("")).ok_or_else(bad)?;
                if let Some((t, node, _)) = o.as_mut() {
                    if let Err(e) = node.load_state(&bytes) {
                        notes.push(format!(
                            "project: {}'s instrument {} didn't take its state ({e})",
                            holder_name(*t),
                            node.info().id
                        ));
                        left.push(format!(
                            "the settings of track {}'s instrument {}",
                            *t + 1,
                            node.info().id
                        ));
                    }
                }
            }
            // A newer build's line.
            _ => {}
        }
    }
    if let Some(Some(m)) = open.as_mut() {
        if !design.is_empty() {
            design_in(m, &design, format, rate, &mut notes, &mut left);
        }
    }
    if let Some(Some(m)) = open.take() {
        made.push(m);
    }
    let slots = made
        .into_iter()
        .map(|(track, node, instance)| {
            // The Wavetable synth went into Poly (19 Nov): its sound, read
            // as it was saved, plays on Poly.
            let node = if node.info().id == crate::synth::WAVETABLE {
                match crate::synth::as_poly(node) {
                    Ok(n) => {
                        notes.push(format!(
                            "project: {}'s Wavetable sound plays on Poly now (the Wavetable synth is part of Poly)",
                            holder_name(track)
                        ));
                        n
                    }
                    Err(e) => {
                        notes.push(format!(
                            "project: {}'s Wavetable sound didn't move to Poly ({e}); it is left out",
                            holder_name(track)
                        ));
                        left.push(format!("track {}'s Wavetable sound", track + 1));
                        return None;
                    }
                }
            } else {
                node
            };
            let held = crate::instruments::Held {
                id: node.info().id,
                name: node.info().name,
                instance,
            };
            Some(Loaded {
                track,
                instrument: mpfree_track::Instrument::new(node, rate, PERIOD),
                held,
            })
        })
        .collect();
    Ok((slots, notes, left))
}

/// Puts a track's sound's design (its `sound` lines, saved in preset
/// format `format`) around the engine just made: the effects and macros
/// its preset brought. One that can't be built leaves the engine plain,
/// said in `notes` and `left`.
fn design_in(
    m: &mut (usize, Box<dyn Node>, u64),
    lines: &[(String, String)],
    format: u32,
    rate: u32,
    notes: &mut Vec<String>,
    left: &mut Vec<String>,
) {
    let (track, node, _) = m;
    let id = node.info().id;
    if crate::plugins::Plugins::is_plugin(id) {
        return;
    }
    let Some(engine) = crate::synth::engine_node(id, rate) else {
        return;
    };
    let built = mpfree_instruments::Sound::new(engine, &mpfree_instruments::Design::default())
        .and_then(|mut s| s.set_design_lines_from(lines, format).map(|()| s));
    match built {
        Ok(mut s) => {
            s.prepare_effects(rate, mpfree_node::MAX_BLOCK);
            *node = Box::new(s);
        }
        Err(e) => {
            notes.push(format!(
                "project: track {}'s sound didn't build ({e}); it plays without its effects and macros",
                *track + 1
            ));
            left.push(format!("track {}'s sound's effects and macros", *track + 1));
        }
    }
}

/// A track's instrument a project names: an engine at its defaults (the
/// part's params follow) or a plugin through the rack, with its instance
/// there (0 for an engine), which its presets load into.
fn make_instrument_node(
    id: &str,
    extras: &[(String, String)],
    rate: u32,
    plugins: &crate::plugins::Plugins,
) -> Result<(Box<dyn Node>, u64), String> {
    if crate::plugins::Plugins::is_plugin(id) {
        check_plugin(id, extras, plugins)?;
        let (instance, node) = plugins.make_instance(id)?;
        return Ok((node, instance));
    }
    crate::synth::engine_node(id, rate)
        .map(|n| (n, 0))
        .ok_or_else(|| "this build can't make it".to_string())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= c.len() {
                s.push(B64[(n >> (18 - 6 * k)) as usize & 63] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

pub fn unbase64(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=');
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = B64.iter().position(|&x| x == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ------------------------------------------------------------ the synth

/// The synth part: the Synth tab's options as `settings/synth.conf` has
/// them, then each engine's sound as a preset.
///
/// ```text
/// mpfree-synth 1
/// [options]
/// engine = fm
/// scale = off
/// [sound Poly]
/// mpfree-preset 1
/// ...
/// ```
pub fn synth_text(options: &mpfree_store::Settings, sounds: &[(Engine, String)]) -> String {
    let mut s = format!("{SYNTH_FORMAT}\n[options]\n");
    s.push_str(&options.to_text());
    for (e, text) in sounds {
        let _ = writeln!(s, "[sound {}]", e.name());
        for line in text.lines() {
            // A section line inside a preset can't be told apart: never
            // made by the preset writer, dropped if it ever is.
            if !line.starts_with('[') {
                s.push_str(line);
                s.push('\n');
            }
        }
    }
    s
}

pub fn synth_parse(text: &str) -> Result<(mpfree_store::Settings, Vec<(Engine, String)>), String> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(SYNTH_FORMAT) {
        return Err(format!("not an {SYNTH_FORMAT} part"));
    }
    let mut options = String::new();
    let mut sounds: Vec<(Engine, String)> = Vec::new();
    let mut wavetable: Option<String> = None;
    // None: options; Some(Some(i)): sound i (usize::MAX: the Wavetable
    // synth's); Some(None): an unknown section.
    let mut at: Option<Option<usize>> = None;
    for line in lines {
        if let Some(head) = line
            .trim()
            .strip_prefix('[')
            .and_then(|l| l.strip_suffix(']'))
        {
            at = if head == "options" {
                None
            } else if let Some(name) = head.strip_prefix("sound ") {
                match Engine::ALL.iter().find(|e| e.name() == name) {
                    Some(&e) => {
                        sounds.push((e, String::new()));
                        Some(Some(sounds.len() - 1))
                    }
                    None if name == "Wavetable" => {
                        wavetable = Some(String::new());
                        Some(Some(usize::MAX))
                    }
                    None => Some(None),
                }
            } else {
                Some(None)
            };
            continue;
        }
        match at {
            None => {
                options.push_str(line);
                options.push('\n');
            }
            Some(Some(usize::MAX)) => {
                if let Some(w) = wavetable.as_mut() {
                    w.push_str(line);
                    w.push('\n');
                }
            }
            Some(Some(i)) => {
                sounds[i].1.push_str(line);
                sounds[i].1.push('\n');
            }
            Some(None) => {}
        }
    }
    let settings = mpfree_store::Settings::parse(&options);
    // The Wavetable synth went into Poly (19 Nov): where the pads played
    // it, its sound is Poly's now (it loads as Poly's, synth::poly_text);
    // otherwise Poly keeps its own.
    let on_pads = settings
        .iter()
        .any(|(k, v)| k == "engine" && v.eq_ignore_ascii_case("Wavetable"));
    if let Some(text) = wavetable.filter(|_| on_pads) {
        sounds.retain(|(e, _)| *e != Engine::Poly);
        sounds.push((Engine::Poly, text));
    }
    Ok((settings, sounds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixing::MixHost;

    #[test]
    fn base64_round_trips() {
        for n in 0..20 {
            let b: Vec<u8> = (0..n).map(|k| (k * 37 + 11) as u8).collect();
            assert_eq!(unbase64(&base64(&b)).unwrap(), b);
        }
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(unbase64("TW!u"), None);
    }

    #[test]
    fn strips_read_back() {
        for s in [
            StripId::Input(0),
            StripId::Pad(15),
            StripId::Track(2),
            StripId::Bus(1),
            StripId::Return(0),
            StripId::Master,
        ] {
            assert_eq!(parse_strip(&strip_text(s)), Some(s));
        }
        assert_eq!(parse_strip("t"), None);
        assert_eq!(parse_strip("tx1"), None);
        assert_eq!(parse_strip("ps-1"), None);
    }

    #[test]
    fn the_mixer_part_reads_back_into_the_same_mixer() {
        let mut a = MixHost::new(44_100, -6.0, 0.0);
        a.mixer.set_now(StripId::Track(1), mx::VOLUME, -7.5);
        a.mixer.set_now(StripId::Track(0), mx::PAN, 0.25);
        a.mixer.set_now(StripId::Master, mx::VOLUME, -20.0);
        a.add_insert(StripId::Track(1), "mpfree.fx.drive").unwrap();
        a.mixer.set_now(StripId::Track(1), mx::MUTE, 1.0);
        // The inserts go in with the next periods.
        for _ in 0..50 {
            a.run_silent_period();
        }
        let text = mixer_text(&a.mixer, 0b101);
        let load = mixer_load(
            &text,
            Some("x = 1\n"),
            44_100,
            &crate::plugins::Plugins::none(),
        )
        .unwrap();
        assert_eq!(load.pad_mutes, 0b101, "kit 1's channels muted");
        assert_eq!((load.old_pad_mutes, load.old_pad_solos), (0, 0));
        // A project saved before step 10 kept kit 1's pad mutes here:
        // read as the old ones, for the tracks to take, no channel muted.
        let old = text.replace("chanmutes 5", "padmutes 5\npadsolos 2");
        let old = mixer_load(&old, None, 44_100, &crate::plugins::Plugins::none()).unwrap();
        assert_eq!(
            (old.pad_mutes, old.old_pad_mutes, old.old_pad_solos),
            (0, 0b101, 0b10)
        );
        assert!(load.notes.is_empty(), "{:?}", load.notes);
        assert_eq!(load.modu.as_deref(), Some("x = 1\n"));
        // The master fader (the Level) isn't the project's.
        let master = load
            .strips
            .iter()
            .find(|(s, _)| *s == StripId::Master)
            .unwrap();
        assert!(!master.1.iter().any(|(id, _)| *id == mx::VOLUME));
        let t1 = load
            .strips
            .iter()
            .find(|(s, _)| *s == StripId::Track(1))
            .unwrap();
        assert!(t1.1.contains(&(mx::VOLUME, -7.5)));
        assert!(t1.1.contains(&(mx::MUTE, 1.0)));
        // Every insert came back in its place, with its id and parameters.
        let chain = |l: &MixLoad, s: StripId| -> Vec<(&'static str, Option<u16>)> {
            l.chains
                .iter()
                .find(|(x, _)| *x == s)
                .map(|(_, v)| {
                    v.iter()
                        .map(|(i, _)| (i.node().info().id, i.uid()))
                        .collect()
                })
                .unwrap_or_default()
        };
        let t1_chain = chain(&load, StripId::Track(1));
        assert_eq!(t1_chain.len(), 1);
        assert_eq!(t1_chain[0].0, "mpfree.fx.drive");
        assert_eq!(chain(&load, StripId::Track(0))[0].0, "mpfree.fx.dj_filter");
        // Opening it into a fresh mixer gives the same text back (but the
        // Level, which stays the room's).
        let mut b = MixHost::new(44_100, -6.0, 0.0);
        b.open(Box::new(load));
        for _ in 0..400 {
            b.tend_open();
            b.run_silent_period();
        }
        assert!(!b.opening());
        let again = mixer_text(&b.mixer, b.pad_mutes());
        let strip_master = |t: &str| {
            t.lines()
                .filter(|l| !l.starts_with("strip master"))
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(strip_master(&again), strip_master(&text));
        assert_eq!(b.mixer.param(StripId::Master, mx::VOLUME), -6.0);
    }

    #[test]
    fn a_tracks_own_channel_is_saved_only_once_something_is_set_on_it() {
        let own = |t: usize| StripId::Track(crate::instruments::first_track() + t);
        let mut a = MixHost::new(44_100, -6.0, 0.0);
        let text = mixer_text(&a.mixer, 0);
        assert!(
            text.contains("strip t0 "),
            "the engines' tracks are always saved"
        );
        assert!(
            !text.contains(&format!("strip {} ", strip_text(own(0)))),
            "{text}"
        );
        a.mixer.set_now(own(2), mx::VOLUME, -9.0);
        let text = mixer_text(&a.mixer, 0);
        assert!(
            text.contains(&format!("strip {} 0=-9", strip_text(own(2)))),
            "{text}"
        );
        assert!(!text.contains(&format!("strip {} ", strip_text(own(1)))));
        // A project that leaves a channel out opens with it at its
        // defaults, whatever the last project had there.
        let mut b = MixHost::new(44_100, -6.0, 0.0);
        b.mixer.set_now(own(5), mx::PAN, -40.0);
        b.mixer.set_now(own(5), mx::MUTE, 1.0);
        let load = mixer_load(&text, None, 44_100, &crate::plugins::Plugins::none()).unwrap();
        b.open(Box::new(load));
        for _ in 0..400 {
            b.tend_open();
            b.run_silent_period();
        }
        assert!(!b.opening());
        assert_eq!(b.mixer.param(own(2), mx::VOLUME), -9.0);
        assert_eq!(b.mixer.param(own(5), mx::PAN), 0.0);
        assert_eq!(b.mixer.param(own(5), mx::MUTE), 0.0);
        assert!(untouched_channel(&b.mixer, own(5)));
    }

    /// A pad channel lent to a pad (R3 part 4a) is saved with the pad it
    /// is lent to, and opens lent to it again, playing into its kit's
    /// track; a lent line for a pad that has its own, or past the kits, is
    /// left out.
    #[test]
    fn a_lent_pad_channel_is_saved_and_opens_lent_to_its_pad() {
        use crate::mixing::{MixHost, PADS};
        let mut a = MixHost::new(44_100, -6.0, 0.0);
        let s = a.lend_pad(1, 20).unwrap();
        a.mixer.set_now(s, mx::PAN, 30.0);
        let mut text = a.mixer_text();
        assert!(
            text.contains(&format!("lent {} 1 20\n", strip_text(s))),
            "{text}"
        );
        text.push_str(&format!(
            "lent {} 0 3\n",
            strip_text(StripId::Pad(PADS + 1))
        ));
        let load = mixer_load(&text, None, 44_100, &crate::plugins::Plugins::none()).unwrap();
        assert_eq!(load.lent.len(), 2);
        let mut b = MixHost::new(44_100, -6.0, 0.0);
        let _ = b.pads_homed(&[0, 2]);
        b.open(Box::new(load));
        for _ in 0..400 {
            b.tend_open();
            b.run_silent_period();
        }
        assert!(!b.opening());
        assert_eq!(b.pad_channels.channel(1, 20), Some(s));
        assert_eq!(
            b.pad_channels.holder(StripId::Pad(PADS + 1)),
            None,
            "A4 has its own"
        );
        assert_eq!(b.mixer.param(s, mx::PAN), 30.0);
        let track = crate::instruments::first_track() + 1;
        assert_eq!(b.mixer.param(s, mx::OUTPUT_TRACK), track as f32);
    }

    /// A kit with a grain layer's routes (sampler step 17c) says the
    /// project needs grain routes, so an older build refuses it; a kit
    /// without them needs nothing.
    #[test]
    fn grain_routes_say_the_project_needs_them() {
        use mpfree_sampler::model::*;
        let c = collected(String::new(), InstrumentList::new().text());
        let kit = |routes: GrainRoutes| {
            let mut p = Project::new();
            let s = p.add_source(Source::new("s", 44_100, 1, vec![0.1; 4_410]).unwrap());
            let mut r = Region::whole(p.source(s).unwrap());
            r.mode = PlayMode::Granular;
            r.grain_routes = routes;
            p.set_pad(0, Some(Pad::new("cloud", Layer::new(r))), None)
                .unwrap();
            let text = mpfree_sampler::save::to_text(&[("Kit", &p)], 0, &|_| "s.wav".into());
            snapshot(&c, vec![(SAMPLER.to_string(), text)])
        };
        let need = (NEEDS_KEY.to_string(), GRAIN_ROUTES_NEED.to_string());
        assert!(!kit(GrainRoutes::OFF).meta.extra.contains(&need));
        let mut routes = GrainRoutes::OFF;
        routes.0[3] = GrainRoute {
            from: RouteFrom::Pressure,
            to: GrainField::Density,
            depth: 0.5,
        };
        let snap = kit(routes);
        assert!(snap.meta.extra.contains(&need));
        assert_eq!(check(&snap), Ok(FORMAT), "this build opens it");
        assert!(
            check_against(&snap, &[]).is_err(),
            "one without them doesn't"
        );
    }

    /// A kit strip a kit holds (sampler step 15d, part 2) is saved with
    /// its kit, and opens holding it, with its settings, so the kit comes
    /// back to the strip it had; a line for kit 1, for a kit a strip
    /// already has, or past the strips is left out. Settings on a strip
    /// say the project needs kit strips; a plain one doesn't.
    #[test]
    fn a_kit_strip_is_saved_with_its_kit_and_opens_holding_it() {
        use crate::mixing::{kit_channel, KIT_STRIPS};
        let homeless = [0u8; 8];
        let mut a = MixHost::new(44_100, -6.0, 0.0);
        a.strip_kits(&[Some(6)], &homeless);
        let strip = StripId::Track(kit_channel(0));
        let plain = a.mixer_text();
        assert!(
            plain.contains(&format!("kitstrip {} 6\n", strip_text(strip))),
            "{plain}"
        );
        assert!(!kit_strip_settings(&plain), "a plain strip needs nothing");
        a.mixer.set_now(strip, mx::PAN, 30.0);
        let mut text = a.mixer_text();
        assert!(kit_strip_settings(&text));
        let mut c = collected(String::new(), InstrumentList::new().text());
        c.mixer = text.clone();
        let snap = snapshot(&c, Vec::new());
        assert!(snap
            .meta
            .extra
            .contains(&(NEEDS_KEY.to_string(), KIT_STRIPS_NEED.to_string())));
        assert_eq!(check(&snap), Ok(FORMAT));
        for (n, kit) in [(1, 0), (2, 6), (KIT_STRIPS, 9)] {
            let st = StripId::Track(kit_channel(n));
            text.push_str(&format!("kitstrip {} {kit}\n", strip_text(st)));
        }
        let load = mixer_load(&text, None, 44_100, &crate::plugins::Plugins::none()).unwrap();
        let mut want = [None; KIT_STRIPS];
        want[0] = Some(6);
        assert_eq!(load.kit_strips, want);
        let mut b = MixHost::new(44_100, -6.0, 0.0);
        b.open(Box::new(load));
        for _ in 0..400 {
            b.tend_open();
            b.run_silent_period();
        }
        assert!(!b.opening());
        assert_eq!(b.kit_strips(), want);
        assert_eq!(b.mixer.param(strip, mx::PAN), 30.0);
        // Named again with no track: kit 7 on its strip, as it was.
        b.strip_kits(&[Some(6)], &homeless);
        assert_eq!(b.kit_strip(6), Some(0));
        assert_eq!(b.strip_name(strip), "Kit 7");
    }

    #[test]
    fn an_effect_this_build_cannot_make_is_left_out_and_said() {
        let text = format!(
            "{MIXER_FORMAT}\ninsert t0 3 1 clap:com.example.nothing file=x.clap\nparam 0 1\nstate AAEC\ninsert t1 4 0 mpfree.fx.drive\nparam 0 3\nsparkle 9\n"
        );
        let load = mixer_load(&text, None, 44_100, &crate::plugins::Plugins::none()).unwrap();
        assert_eq!(load.notes.len(), 1);
        assert!(load.notes[0].contains("clap:com.example.nothing"));
        // Left out, so a save would lose it (the project isn't saved
        // over); a newer build's line isn't.
        assert_eq!(
            load.left_out,
            vec![format!(
                "the effect clap:com.example.nothing on {}",
                crate::mixing::name(StripId::Track(0))
            )]
        );
        assert_eq!(load.chains.len(), 1);
        let (s, v) = &load.chains[0];
        assert_eq!(*s, StripId::Track(1));
        assert!(!v[0].0.is_on());
        assert_eq!(v[0].0.uid(), Some(4));
        assert!(mixer_load(
            "mpfree-mixer 9\n",
            None,
            44_100,
            &crate::plugins::Plugins::none()
        )
        .is_err());
        assert!(mixer_load(
            &format!("{MIXER_FORMAT}\nparam 0 1\n"),
            None,
            44_100,
            &crate::plugins::Plugins::none()
        )
        .is_err());
        assert!(mixer_load(
            &format!("{MIXER_FORMAT}\nstrip zz 0=1\n"),
            None,
            44_100,
            &crate::plugins::Plugins::none()
        )
        .is_err());
    }

    /// Phase 4c.4: a loop layer's synced file is found in the work
    /// folder first, then in the samples of the projects it went into,
    /// newest first; not a folder or a missing file.
    #[test]
    fn a_layers_file_is_found_where_it_was_written_or_saved() {
        let root = std::env::temp_dir().join(format!("mpfree-layer-find-{}", std::process::id()));
        let (work, a, b) = (root.join("work"), root.join("a"), root.join("b"));
        for d in [&work, &a, &b] {
            std::fs::create_dir_all(d).unwrap();
        }
        let name = "loop_00000000000000000000000000000001.wav";
        let dirs = vec![a.clone(), b.clone()];
        assert_eq!(find_layer_file(name, Some(&work), &dirs), None);
        std::fs::write(a.join(name), b"a").unwrap();
        assert_eq!(
            find_layer_file(name, Some(&work), &dirs),
            Some(a.join(name))
        );
        std::fs::write(b.join(name), b"b").unwrap();
        assert_eq!(find_layer_file(name, None, &dirs), Some(b.join(name)));
        std::fs::write(work.join(name), b"w").unwrap();
        assert_eq!(
            find_layer_file(name, Some(&work), &dirs),
            Some(work.join(name))
        );
        std::fs::create_dir_all(root.join("c").join(name)).unwrap();
        assert_eq!(find_layer_file(name, None, &[root.join("c")]), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_filter_effect_saved_before_its_six_slopes_keeps_its_slope() {
        // Version 1 had the Filter effect's Slope as 0 for 12 dB and 1 for
        // 24 dB; it opens on the same slopes in the new list, and a part of
        // this version keeps what it says.
        use mpfree_fx::ids::filter as f;
        assert_eq!(
            MIXER_FORMAT,
            format!("{MIXER_WORD} {}", mpfree_fx::MIXER_VERSION)
        );
        let slopes = |text: &str| {
            let load = mixer_load(text, None, 44_100, &crate::plugins::Plugins::none()).unwrap();
            load.chains[0]
                .1
                .iter()
                .map(|(ins, _)| ins.node().param(f::SLOPE))
                .collect::<Vec<f32>>()
        };
        let insert = "insert t0 1 1 mpfree.fx.filter";
        let old = format!(
            "mpfree-mixer 1\n{insert}\nparam 1 0\nparam 2 800\n{insert}\nparam 1 1\ninsert t0 2 1 mpfree.fx.drive\nparam 1 1\n"
        );
        assert_eq!(slopes(&old), [f::SLOPE_12, f::SLOPE_24, 1.0]);
        let new = format!("{MIXER_FORMAT}\n{insert}\nparam 1 0\n{insert}\nparam 1 5\n");
        assert_eq!(slopes(&new), [f::SLOPE_6, f::SLOPE_48]);
    }

    #[test]
    fn loop_layers_are_named_for_their_audio_and_a_missing_one_is_said() {
        use mpfree_looper::save::{LayerFile, LoopFile, Saved};
        let layer = |audio: Vec<f32>| LayerFile {
            level: 1.0,
            pan: 0.0,
            muted: false,
            solo: false,
            faded: 1.0,
            file: String::new(),
            audio,
            raw: None,
        };
        let one = |n: usize, layers: Vec<LayerFile>| {
            (
                n,
                LoopFile {
                    frames: 2,
                    ticks: 96,
                    origin: 0,
                    level: 1.0,
                    muted: false,
                    bars: None,
                    after: mpfree_looper::After::Play,
                    tempo: mpfree_looper::LoopTempo::default(),
                    starts: mpfree_looper::Starts::Bar,
                    fade_old: 1.0,
                    speed: 0,
                    rate: 0,
                    id: 0,
                    clock: mpfree_looper::Clock::Song,
                    layers,
                    raw: None,
                },
            )
        };
        let saved = Saved {
            rate: 44_100,
            selected: 0,
            loops: vec![
                // The same audio twice is one file; a layer read longer
                // than the loop is cut to it.
                one(
                    0,
                    vec![
                        layer(vec![0.1, 0.2, 0.3, 0.4]),
                        layer(vec![0.1, 0.2, 0.3, 0.4, 9.0]),
                    ],
                ),
                one(3, vec![layer(vec![0.5; 4])]),
            ],
            free_clock: None,
            kept: Vec::new(),
        };
        let (text, files, _) = loops_part(saved.clone());
        assert_eq!(files.len(), 2);
        assert!(files
            .iter()
            .all(|(f, a)| f.starts_with("loop-") && f.len() == 41 && a.len() == 4));
        assert_ne!(files[0].0, files[1].0);
        // Named the same each time.
        assert_eq!(loops_part(saved).1[0].0, files[0].0);
        let read = |f: &str| {
            files
                .iter()
                .find(|(n, _)| n == f)
                .map(|(_, a)| mpfree_looper::save::wav(a, 44_100))
                .ok_or_else(|| "not there".to_string())
        };
        let (back, notes, left) = loops_open(&text, read).unwrap();
        assert!(notes.is_empty() && left.is_empty());
        assert_eq!(back.loops.len(), 2);
        assert_eq!(back.loops[1].1.layers[0].audio, vec![0.5; 4]);
        // Loop 4's file gone: it is left out, and said.
        let (back, notes, left) = loops_open(&text, |f| {
            if f == files[1].0 {
                Err("gone".into())
            } else {
                read(f)
            }
        })
        .unwrap();
        assert_eq!(back.loops.len(), 1);
        assert!(
            notes[0].starts_with("project: loop 4 wasn't opened"),
            "{notes:?}"
        );
        assert_eq!(left, vec!["loop 4".to_string()]);
        assert!(loops_open("nope", read).is_err());
    }

    /// Two tracks with their own instruments, one with a sound of its
    /// own, written and read back: the same tracks, engines and sounds.
    #[test]
    fn the_tracks_instruments_read_back() {
        use crate::instruments::{make, Instruments};
        use crate::synth::Engine;
        let rate = 44_100;
        let plugins = crate::plugins::Plugins::none();
        let synth = crate::synth::Synth::new(rate);
        let mut inst = Instruments::new(rate, PERIOD);
        assert_eq!(instruments_text(&inst), format!("{INSTRUMENTS_FORMAT}\n"));
        let (fm, extras, mut values) = synth.sound_of(Engine::Fm);
        // The values are in the order of the sound's own settings: its
        // engine's, then its effects' and macros' when its preset is a
        // sound (FM's start preset is).
        let params = crate::synth::fresh_node(fm, &extras, &values, rate)
            .unwrap()
            .params();
        let k = params
            .iter()
            .position(|p| !p.readonly && p.max > p.min)
            .unwrap();
        values[k] = if values[k] == params[k].max {
            params[k].min
        } else {
            params[k].max
        };
        let made = make(&plugins, fm, &extras, &values, rate, PERIOD).unwrap();
        let tuning = synth.tuning_now();
        assert!(inst
            .put(1, made, synth.pads_for(Engine::Fm), &tuning)
            .is_ok());
        let (poly, px, pv) = synth.sound_of(Engine::Poly);
        let made = make(&plugins, poly, &px, &pv, rate, PERIOD).unwrap();
        assert!(inst
            .put(3, made, synth.pads_for(Engine::Poly), &tuning)
            .is_ok());
        let text = instruments_text(&inst);
        assert!(text.contains("\ntrack 2 mpfree.fm\n"), "{text}");
        assert!(text.contains("\ntrack 4 mpfree.poly\n"), "{text}");

        let (slots, notes) = instruments_load(&text, rate, &plugins).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let back: Vec<&Loaded> = slots.iter().flatten().collect();
        assert_eq!(back.iter().map(|l| l.track).collect::<Vec<_>>(), [1, 3]);
        for l in back {
            assert_eq!(Some(l.held), inst.held(l.track));
            let (was, now) = (inst.node(l.track).unwrap(), l.instrument.node());
            for p in now.params().iter().filter(|p| !p.readonly) {
                assert_eq!(now.param(p.id), was.param(p.id), "{}", p.name);
            }
        }
        let fm_back = slots[0].as_ref().unwrap().instrument.node();
        assert_eq!(fm_back.param(params[k].id), values[k], "its own sound");
    }

    /// A track's sound with its own effects and macros (a setting turned
    /// after its macro moved) is written with its design and read back to
    /// the bit; one whose design can't be built plays plain, said.
    #[test]
    fn a_tracks_sound_keeps_its_effects_and_macros() {
        use crate::instruments::{make, Instruments};
        use mpfree_instruments::sound::{FX_BASE, MACRO_BASE};
        use mpfree_instruments::{Design, Macro, MacroMap, Sound};
        let rate = 44_100;
        let plugins = crate::plugins::Plugins::none();
        let mut inst = Instruments::new(rate, PERIOD);
        let design = Design {
            fx: vec!["mpfree.fx.ensemble".into()],
            macros: vec![Macro {
                name: "Wide Space".into(),
                maps: vec![MacroMap {
                    target: FX_BASE + mpfree_fx::ids::ensemble::MIX,
                    from: 0.0,
                    to: 80.0,
                    curve: mpfree_mod::MapCurve::S,
                }],
            }],
        };
        let mut sound = Sound::new(
            crate::synth::engine_node("mpfree.keys", rate).unwrap(),
            &design,
        )
        .unwrap();
        sound.set_param(MACRO_BASE, 70.0);
        sound.set_param(FX_BASE + mpfree_fx::ids::ensemble::MIX, 33.0);
        let values: Vec<f32> = sound.params().iter().map(|p| sound.param(p.id)).collect();
        let made = make(
            &plugins,
            "mpfree.keys",
            &sound.save_extras(),
            &values,
            rate,
            PERIOD,
        )
        .unwrap();
        let pads = std::array::from_fn(|p| mpfree_arp::scale::pads::Pad::single(60 + p as i16));
        assert!(inst
            .put(2, made, pads, &mpfree_node::Tuning::standard())
            .is_ok());
        let text = instruments_text(&inst);
        assert!(
            text.contains("\ntrack 3 mpfree.keys\nsound fx.1 = mpfree.fx.ensemble\nsound macro.1 = Wide Space\nsound macro.1.map = fx-1.mix 0 80 s\nparam 64512 70\n"),
            "{text}"
        );
        let (slots, notes) = instruments_load(&text, rate, &plugins).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let back = slots[0].as_ref().unwrap().instrument.node();
        assert_eq!(back.params().len(), sound.params().len());
        for p in sound.params() {
            assert_eq!(
                back.param(p.id).to_bits(),
                sound.param(p.id).to_bits(),
                "{}",
                p.name
            );
        }
        // An effect this build hasn't got: the engine plays plain, said.
        let odd = text.replace("mpfree.fx.ensemble", "mpfree.fx.sparkle");
        let (slots, notes) = instruments_load(&odd, rate, &plugins).unwrap();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].contains("track 3's sound didn't build"),
            "{notes:?}"
        );
        let plain = slots[0].as_ref().unwrap().instrument.node();
        assert_eq!(plain.info().id, "mpfree.keys");
        assert!(plain.params().iter().all(|p| p.id < FX_BASE));
    }

    /// A part saved before preset format 2 holds Poly's old envelope
    /// times and velocity share; they are converted as it is read, so the
    /// track sounds as it did, and its sound's macros too. This build
    /// writes version 2.
    #[test]
    fn an_older_instruments_part_is_converted_as_it_is_read() {
        use mpfree_synth::params as pp;
        let plugins = crate::plugins::Plugins::none();
        let old = format!(
            "mpfree-instruments 1\ntrack 2 mpfree.poly\nparam {} 100\nparam {} 300\nparam {} 60\n",
            pp::AMP_A,
            pp::AMP_D,
            pp::VEL_AMP
        );
        let (slots, notes) = instruments_load(&old, 44_100, &plugins).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let node = slots[0].as_ref().unwrap().instrument.node();
        assert!((node.param(pp::AMP_A) - 31.877).abs() < 0.01);
        assert_eq!(node.param(pp::AMP_D), 300.0, "decay keeps its meaning");
        assert!((node.param(pp::VEL_AMP) - 7.957).abs() < 0.01);
        let now = old.replace("mpfree-instruments 1", "mpfree-instruments 2");
        let (slots, _) = instruments_load(&now, 44_100, &plugins).unwrap();
        let node = slots[0].as_ref().unwrap().instrument.node();
        assert_eq!(node.param(pp::AMP_A), 100.0);
        assert_eq!(INSTRUMENTS_FORMAT, "mpfree-instruments 2");
        assert_eq!(instruments_version("mpfree-instruments 1"), Some(1));
        assert_eq!(instruments_version("mpfree-instruments 3"), None);
        assert_eq!(instruments_version("mpfree-instrumentsx 2"), None);
    }

    /// A track that played the Wavetable synth (gone into Poly on 19 Nov)
    /// opens on Poly: its settings converted, its effects and macros kept,
    /// and a line says so.
    #[test]
    fn a_wavetable_track_opens_on_poly() {
        use mpfree_instruments::sound::FX_BASE;
        use mpfree_synth::params as pp;
        use mpfree_synth::wavetable::params as wp;
        use mpfree_synth::wavetable::to_poly::poly_value;
        let plugins = crate::plugins::Plugins::none();
        let text = format!(
            "{INSTRUMENTS_FORMAT}\ntrack 2 mpfree.wavetable\n\
             sound fx.1 = mpfree.fx.ensemble\n\
             param {} 1\nparam {} 40\nparam {} 900\nparam {} -3\n",
            wp::OSC_B + wp::TABLE,
            wp::POSITION,
            wp::CUTOFF,
            wp::LEVEL,
        );
        let (slots, notes) = instruments_load(&text, 44_100, &plugins).unwrap();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("track 2's Wavetable sound plays on Poly"));
        let slot = slots[0].as_ref().unwrap();
        assert_eq!(slot.held.id, "mpfree.poly");
        let node = slot.instrument.node();
        assert_eq!(node.info().id, "mpfree.poly");
        assert_eq!(node.param(pp::OSC1_WAVE), f32::from(pp::WAVE_TABLE));
        assert_eq!(node.param(pp::OSC2_TABLE), 1.0);
        assert_eq!(node.param(pp::OSC1_POS), 40.0);
        assert_eq!(node.param(pp::CUTOFF), 900.0);
        assert_eq!(
            node.param(pp::LEVEL),
            poly_value(wp::LEVEL, -3.0).unwrap().1
        );
        assert!(
            node.params().iter().any(|p| p.id >= FX_BASE),
            "the effect came along"
        );
        // Without a design it is the bare engine, as a Poly track is.
        let bare = text.replace("sound fx.1 = mpfree.fx.ensemble\n", "");
        let (slots, _) = instruments_load(&bare, 44_100, &plugins).unwrap();
        let node = slots[0].as_ref().unwrap().instrument.node();
        assert!(node.params().iter().all(|p| p.id < FX_BASE));
        assert_eq!(node.param(pp::OSC1_POS), 40.0);
    }

    /// A missing plugin, a track that isn't there or is named twice, and
    /// an engine this build hasn't got are each left out and said; the
    /// rest still open.
    #[test]
    fn a_tracks_instrument_that_cannot_be_made_is_left_out_and_said() {
        let plugins = crate::plugins::Plugins::none();
        // One past the last track (numbered from 1, as the part names them).
        let past = crate::instruments::TRACKS + 1;
        let text = format!(
            "{INSTRUMENTS_FORMAT}\n\
             track 1 clap:com.example.synth file=synth.clap\nparam 0 1\nstate AAEC\n\
             track {past} mpfree.poly\nparam 0 1\n\
             track 2 mpfree.poly\nparam 9999 1\nsparkle 3\n\
             track 2 mpfree.fm\n\
             track 3 mpfree.theremin\n"
        );
        let (slots, notes) = instruments_load(&text, 44_100, &plugins).unwrap();
        let back: Vec<usize> = slots.iter().flatten().map(|l| l.track).collect();
        assert_eq!(back, [1], "only track 2's Poly");
        assert_eq!(slots[0].as_ref().unwrap().held.id, "mpfree.poly");
        assert_eq!(notes.len(), 4, "{notes:?}");
        assert!(
            notes[0].contains("clap:com.example.synth")
                && notes[0].contains("(synth.clap) isn't in files/plugins/")
                && notes[0].ends_with("the track plays the kit"),
            "{notes:?}"
        );
        assert!(notes[1].contains(&format!("track {past}")), "{notes:?}");
        assert!(notes[2].contains("track 2") && notes[2].contains("named twice"));
        assert!(notes[3].contains("mpfree.theremin") && notes[3].contains("can't make it"));

        assert!(instruments_load("mpfree-instruments 9\n", 44_100, &plugins).is_err());
        assert!(
            instruments_load(
                &format!("{INSTRUMENTS_FORMAT}\nparam 0 1\n"),
                44_100,
                &plugins
            )
            .is_err(),
            "a param before any track"
        );
        assert!(instruments_load(
            &format!("{INSTRUMENTS_FORMAT}\ntrack 1 mpfree.fm\nstate !!\n"),
            44_100,
            &plugins
        )
        .is_err());
    }

    /// What each track plays goes in its own part, only once a track plays
    /// something other than kit 1, and comes back on open; a part that
    /// doesn't read is said, and every track plays kit 1.
    #[test]
    fn the_tracks_kits_are_kept_and_come_back() {
        let c = |track_kits: String| Collected {
            tempo: 120.0,
            swing: mpfree_transport::time::Swing::new(240, 50).unwrap(),
            clips: mpfree_seq::Project::default(),
            mixer: format!("{MIXER_FORMAT}\n"),
            modu: String::new(),
            synth: format!("{SYNTH_FORMAT}\n"),
            arp: format!("{}\n", crate::app::ARP_HEADER),
            perform: String::new(),
            xy: String::new(),
            instruments: format!("{INSTRUMENTS_FORMAT}\n"),
            track_kits,
            instrument_list: InstrumentList::new().text(),
            pads: String::new(),
            tunings: String::new(),
            loops: None,
            audio: None,
        };
        // Nine kits, so the synth is entry 9; the kits are instruments 2
        // to 10 in the list.
        let mut kits = crate::sampler::TrackKits::new(9);
        let mut list = InstrumentList::new();
        list.follow_kits(9);
        let inst = crate::instruments::Instruments::new(44_100, 128);
        let c = |track_kits: String| Collected {
            instrument_list: list.text(),
            ..c(track_kits)
        };
        let none = track_kits_text(&kits, &inst, &list, crate::instruments::TRACKS);
        let snap = snapshot(&c(none), Vec::new());
        assert!(
            snap.part(TRACK_KITS).is_none(),
            "not written while every track plays kit 1"
        );
        let o = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
        assert!(o.track_kits.is_empty());
        assert!(kits.set(1, 2) && kits.set(3, 9));
        let picks = track_kits_text(&kits, &inst, &list, crate::instruments::TRACKS);
        assert_eq!(
            picks,
            format!("{TRACK_KITS_FORMAT}\ntrack 2 instrument 4\ntrack 4 instrument 1\n")
        );
        let snap = snapshot(&c(picks), Vec::new());
        assert!(snap.part(TRACK_KITS).is_some());
        let o = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
        assert_eq!(o.track_kits, [(1, Some(2)), (3, None)]);
        let mut snap = snap;
        for (name, text) in &mut snap.parts {
            if name == TRACK_KITS {
                text.push_str("track two instrument 2\n");
            }
        }
        // A line that doesn't read: the project doesn't open (phase 0).
        let why = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).err();
        assert_eq!(
            why.as_deref(),
            Some("its list of what its tracks play can't be read (can't read \"track two instrument 2\")")
        );
        assert!(track_kits_parse("mpfree-track-kits 2\n").is_err());
        assert!(track_kits_parse(&format!("{TRACK_KITS_FORMAT}\ntrack 0 instrument 2\n")).is_err());
        assert!(track_kits_parse(&format!("{TRACK_KITS_FORMAT}\ntrack 1 kit 1\n")).is_err());
    }

    /// The parts a test project saves: what a save collects, with these
    /// track kits and list of instruments.
    fn collected(track_kits: String, instrument_list: String) -> Collected {
        Collected {
            tempo: 120.0,
            swing: mpfree_transport::time::Swing::new(240, 50).unwrap(),
            clips: mpfree_seq::Project::default(),
            mixer: format!("{MIXER_FORMAT}\n"),
            modu: String::new(),
            synth: format!("{SYNTH_FORMAT}\n"),
            arp: format!("{}\n", crate::app::ARP_HEADER),
            perform: String::new(),
            xy: String::new(),
            instruments: format!("{INSTRUMENTS_FORMAT}\n"),
            track_kits,
            instrument_list,
            pads: String::new(),
            tunings: String::new(),
            loops: None,
            audio: None,
        }
    }

    /// New project's parts at their emptiest that still read.
    fn test_defaults() -> Defaults {
        Defaults {
            tempo: 120.0,
            mixer: format!("{MIXER_FORMAT}\n"),
            modu: String::new(),
            synth: format!("{SYNTH_FORMAT}\n"),
        }
    }

    /// The lines of an open's log about the project's format and its
    /// instruments (a test project's empty parts say more).
    fn instrument_notes(o: &Opening) -> Vec<&String> {
        o.notes
            .iter()
            .filter(|n| n.contains("format") || n.contains("instrument"))
            .collect()
    }

    /// Sampler refactor step 14: a project saved before kits were
    /// instruments (format 2, its tracks' kits by place), before
    /// instruments had ids (no format line), or by a newer mpfree, is
    /// refused in plain words, and nothing changes (Jay, 22 Nov: refused,
    /// not converted).
    #[test]
    fn a_project_of_another_format_is_refused() {
        let none = &crate::plugins::Plugins::none();
        let old = |format: Option<&str>| {
            let mut snap = snapshot(
                &collected(
                    "mpfree-track-kits 2\ntrack 2 kit 3\ntrack 4 instrument 1\n".to_string(),
                    "mpfree-instrument-list 1\nnext 2\ninstrument 1 shared-synth\n".to_string(),
                ),
                Vec::new(),
            );
            snap.meta.extra.retain(|(k, _)| k != FORMAT_KEY);
            if let Some(f) = format {
                snap.meta
                    .extra
                    .push((FORMAT_KEY.to_string(), f.to_string()));
            }
            snap
        };
        for (format, n) in [(Some("3"), 3), (Some("2"), 2), (None, 1)] {
            assert_eq!(
                opening(&old(format), 44_100, "an old project", none).err(),
                Some(format!(
                    "it was saved by an older MPFree, which this one doesn't open (project format {n}; this one opens {FORMAT})"
                ))
            );
        }
        assert_eq!(
            opening(&old(Some("5")), 44_100, "a newer one", none).err(),
            Some(format!(
                "it was saved by a newer MPFree (project format 5; this one opens up to {FORMAT}). Update MPFree to open it"
            ))
        );
    }

    /// A track pointing at an instrument the list hasn't got plays its kit,
    /// said; the others keep theirs. A line in an older part's words (a kit
    /// by its place, `synth`) doesn't read, and the project doesn't open
    /// (phase 0: never half a project).
    #[test]
    fn a_track_whose_instrument_is_not_listed_plays_kit_1_and_says_so() {
        let none = &crate::plugins::Plugins::none();
        let list = InstrumentList::new().text();
        let kits = format!("{TRACK_KITS_FORMAT}\ntrack 2 instrument 5\ntrack 3 instrument 1\n");
        let o = opening(
            &snapshot(&collected(kits, list.clone()), Vec::new()),
            44_100,
            "x",
            none,
        )
        .unwrap();
        assert_eq!(o.track_kits, [(2, None)]);
        assert_eq!(
            instrument_notes(&o),
            ["project: track 2 plays its kit (its instrument 5 isn't in the project's list)"]
        );
        for kits in [
            format!("{TRACK_KITS_FORMAT}\ntrack 3 synth\n"),
            format!("{TRACK_KITS_FORMAT}\ntrack 3 kit 2\n"),
            "mpfree-track-kits 2\ntrack 3 instrument 1\n".to_string(),
            format!("{TRACK_KITS_FORMAT}\ntrack 3 instrument 0\n"),
        ] {
            let snap = snapshot(&collected(kits.clone(), list.clone()), Vec::new());
            let why = opening(&snap, 44_100, "x", none).err().unwrap_or_default();
            assert!(
                why.starts_with("its list of what its tracks play can't be read"),
                "{kits}: {why}"
            );
        }
    }

    /// Every save and New project is format 3 with the list of
    /// instruments. A project with no list opens with the new project's
    /// list, saying nothing for it (the track on the shared synth still
    /// plays it, by id 1). A format line that doesn't read and a list that
    /// doesn't read stop the open, in plain words (phase 0).
    #[test]
    fn the_project_format_and_the_list_are_written_and_a_problem_is_said() {
        let none = &crate::plugins::Plugins::none();
        let kits = format!("{TRACK_KITS_FORMAT}\ntrack 4 instrument 1\n");
        let good = snapshot(
            &collected(kits.clone(), InstrumentList::new().text()),
            Vec::new(),
        );
        let new = new_snapshot(&test_defaults());
        for snap in [&good, &new] {
            assert!(snap
                .meta
                .extra
                .contains(&(FORMAT_KEY.to_string(), FORMAT.to_string())));
            assert_eq!(
                snap.part(INSTRUMENT_LIST),
                Some(InstrumentList::new().text().as_str())
            );
            let o = opening(snap, 44_100, "x", none).unwrap();
            assert!(instrument_notes(&o).is_empty(), "{:?}", o.notes);
        }
        let with = |format: Option<&str>, list: Option<&str>| {
            let mut snap = good.clone();
            snap.meta.extra.retain(|(k, _)| k != FORMAT_KEY);
            if let Some(f) = format {
                snap.meta
                    .extra
                    .push((FORMAT_KEY.to_string(), f.to_string()));
            }
            snap.parts.retain(|(o, _)| o != INSTRUMENT_LIST);
            if let Some(l) = list {
                snap.parts
                    .push((INSTRUMENT_LIST.to_string(), l.to_string()));
            }
            opening(&snap, 44_100, "x", none)
        };
        let list = InstrumentList::new().text();
        let o = with(Some(&FORMAT.to_string()), None).unwrap();
        assert!(instrument_notes(&o).is_empty(), "{:?}", o.notes);
        assert_eq!(o.instrument_list, InstrumentList::new());
        assert_eq!(o.track_kits, [(3, None)]);
        // An MPC program brought in by mpfree-mpc-import: the format line
        // and its kit, nothing else. It opens, saying nothing.
        let imported = mpfree_library::Snapshot {
            meta: mpfree_library::Meta {
                extra: vec![(FORMAT_KEY.to_string(), FORMAT.to_string())],
                ..Default::default()
            },
            parts: vec![(
                "sampler".to_string(),
                mpfree_sampler::save::to_text(
                    &[("Kit", &mpfree_sampler::model::Project::new())],
                    0,
                    &mpfree_sampler::wav::file_name,
                ),
            )],
        };
        let o = opening(&imported, 44_100, "x", none).expect("an imported program opens");
        assert!(o.notes.is_empty() && o.left_out.is_empty(), "{:?}", o.notes);
        assert_eq!(
            with(Some("two"), Some(list.as_str())).err(),
            Some("its format line (\"two\") can't be read".to_string())
        );
        let why = with(
            Some(&FORMAT.to_string()),
            Some("mpfree-instrument-list 1\n"),
        )
        .err()
        .unwrap_or_default();
        assert!(
            why.starts_with("its list of instruments can't be read"),
            "{why}"
        );
    }

    /// Phase 2: every recording an audio clip names must be among the
    /// project's recordings, with the frame its clip ends on, or the open
    /// stops naming the clip; recordings at another rate convert, and the
    /// clips' frames with them.
    #[test]
    fn audio_clips_need_their_recordings_and_follow_a_rate_change() {
        use mpfree_audiotracks::save::{to_text, Saved, TakeFile};
        use mpfree_audiotracks::RecordingId;
        use mpfree_seq::{AudioClip, Clip, Project, RecId, Track};
        let mut p = Project::new();
        let mut t = Track::new_audio("Vocal", 0);
        let mut clip = Clip::new("Hook", 3840);
        clip.audio = Some(AudioClip::of(RecId(5), 4410, 88_200, 3840, 120.0));
        t.slots[0] = Some(clip);
        p.tracks.push(t);
        p.give_track_ids();
        let part = |rec: u128, frames: usize| {
            to_text(&Saved {
                rate: 44_100,
                tracks: Vec::new(),
                takes: vec![TakeFile {
                    prov: None,
                    id: 0,
                    rec: RecordingId(rec),
                    track: 0,
                    group: 0,
                    pass: 0,
                    bpm: 120.0,
                    anchor: 0.0,
                    frames,
                    channels: 1,
                    file: "a.wav".into(),
                    path: None,
                    audio: Vec::new(),
                    varied: false,
                    stretched: None,
                }],
            })
        };
        let open = |text: Option<&str>, rate| {
            let mut q = p.clone();
            audio_clips(&mut q, text, rate).map(|()| q)
        };
        let q = open(Some(&part(5, 88_200)), 44_100).unwrap();
        assert_eq!(q, p);
        let missing = "its audio clip \"Hook\" names a recording the project hasn't got";
        assert_eq!(
            open(Some(&part(6, 88_200)), 44_100).err().as_deref(),
            Some(missing)
        );
        assert_eq!(open(None, 44_100).err().as_deref(), Some(missing));
        assert_eq!(
            open(Some(&part(5, 88_199)), 44_100).err().as_deref(),
            Some("its audio clip \"Hook\" ends past the end of its recording")
        );
        // Recordings made at 44.1 kHz opened at 48: the clip's frames scale.
        let q = open(Some(&part(5, 88_200)), 48_000).unwrap();
        let a = q.tracks[0].slots[0]
            .as_ref()
            .unwrap()
            .audio
            .as_ref()
            .unwrap();
        assert_eq!((a.regions[0].src, a.last_frame), (4800, 96_000));
    }

    /// Phase 1a: the audio tracks part names its tracks by id, each an
    /// audio track of the project; every audio track gets an engine
    /// track; a part an older mpfree saved, before audio tracks were
    /// tracks, is refused and changes nothing.
    #[test]
    fn audio_tracks_find_their_tracks_by_id_and_an_older_part_is_refused() {
        use mpfree_audiotracks::save::{to_text, Saved, TrackFile, FORMAT, FORMAT_1, OLDER};
        use mpfree_seq::{Project, Track};
        let mut p = Project::new();
        for i in 0..8 {
            p.tracks.push(Track::new(&format!("Track {}", i + 1), i));
        }
        p.tracks.push(Track::new_audio("Vocal", 0));
        p.tracks.push(Track::new_audio("Guitar", 0));
        p.give_track_ids();
        let track = |index, id| TrackFile {
            index,
            id,
            input: mpfree_audiotracks::Input::Left,
            monitor: mpfree_audiotracks::Monitor::Auto,
            from: String::new(),
            regions: Vec::new(),
        };
        // Vocal plays engine track 5, Guitar engine track 0.
        let part = Saved {
            rate: 44_100,
            tracks: vec![track(0, p.tracks[9].id.0), track(5, p.tracks[8].id.0)],
            takes: Vec::new(),
        };
        let text = to_text(&part);
        let slots = audio_slots(&p, Some(&text)).unwrap();
        assert_eq!(slots.slot_of(p.tracks[8].id), Some(5));
        assert_eq!(slots.slot_of(p.tracks[9].id), Some(0));
        // A part naming a track the project hasn't got, or a note track,
        // is refused.
        let mut bad = part.clone();
        bad.tracks[0].id = 99;
        let e = audio_slots(&p, Some(&to_text(&bad))).unwrap_err();
        assert!(e.contains("names audio 1 for a track it hasn't got"), "{e}");
        bad.tracks[0].id = p.tracks[0].id.0;
        assert!(audio_slots(&p, Some(&to_text(&bad))).is_err());
        // No part: each audio track gets a free engine track, in order.
        let free = audio_slots(&p, None).unwrap();
        assert_eq!(free.slot_of(p.tracks[8].id), Some(0));
        assert_eq!(free.slot_of(p.tracks[9].id), Some(1));
        // A part an older mpfree saved: refused, saying why.
        let older = text.replace(FORMAT, FORMAT_1);
        let e = audio_slots(&p, Some(&older)).unwrap_err();
        assert_eq!(e, format!("its audio tracks were {OLDER}"));
        // More audio tracks than engine tracks.
        let mut many = p.clone();
        for k in 0..mpfree_audiotracks::MAX_TRACKS {
            let mut t = Track::new_audio(&format!("Audio {k}"), 0);
            many.give_track_id(&mut t);
            many.tracks.push(t);
        }
        let e = audio_slots(&many, None).unwrap_err();
        assert!(e.contains("more audio tracks than the 8"), "{e}");
    }

    /// Phase 1a: a project with an audio track says it needs audio
    /// tracks, so an older build doesn't open it as an empty note track;
    /// with a synth in a free place too, the line names both, and this
    /// build opens it. A linked song list (Arrange 4b) says it needs one.
    #[test]
    fn a_project_with_an_audio_track_says_it_needs_audio_tracks() {
        let needs = |c: &Collected| {
            let snap = snapshot(c, Vec::new());
            let line = snap
                .meta
                .extra
                .iter()
                .find(|(k, _)| k == NEEDS_KEY)
                .map(|(_, v)| v.clone());
            (snap, line)
        };
        let mut c = collected(String::new(), InstrumentList::new().text());
        assert_eq!(needs(&c).1, None, "a plain project needs nothing");
        let mut t = mpfree_seq::Track::new_audio("Audio 1", 0);
        c.clips.give_track_id(&mut t);
        c.clips.tracks.push(t);
        let (snap, line) = needs(&c);
        assert_eq!(line.as_deref(), Some(AUDIO_TRACKS));
        assert_eq!(check(&snap), Ok(FORMAT));
        c.instruments = format!("{INSTRUMENTS_FORMAT}\nfree 1 mpfree.fm\n");
        let (snap, line) = needs(&c);
        assert_eq!(line.as_deref(), Some("synths-without-tracks audio-tracks"));
        assert_eq!(check(&snap), Ok(FORMAT));
        // Arrange 4b: a linked song list, or a marker with its section's
        // passes, says so too.
        let mut c = collected(String::new(), InstrumentList::new().text());
        c.clips.arrangement.list.linked = true;
        assert_eq!(needs(&c).1.as_deref(), Some(LINKED_SONG_LIST));
        c.clips.arrangement.list.linked = false;
        c.clips.arrangement.markers = vec![mpfree_seq::Marker {
            passes: 2,
            ..mpfree_seq::Marker::new(0, "Verse")
        }];
        let (snap, line) = needs(&c);
        assert_eq!(line.as_deref(), Some(LINKED_SONG_LIST));
        assert_eq!(check(&snap), Ok(FORMAT));
        // Arrange 5.2: a scene whose empty cell keeps a track playing.
        let mut c = collected(String::new(), InstrumentList::new().text());
        c.clips.scene_mut(3).unwrap().set_keep(0, true).unwrap();
        let (snap, line) = needs(&c);
        assert_eq!(line.as_deref(), Some(SCENE_KEEP));
        assert_eq!(check(&snap), Ok(FORMAT));
        // Arrange 5.2b: a scene that sets the tempo, with one that keeps.
        c.clips.scene_mut(5).unwrap().set_bpm(Some(140.0)).unwrap();
        let (snap, line) = needs(&c);
        assert_eq!(line.as_deref(), Some("scene-keep scene-tempo"));
        assert_eq!(check(&snap), Ok(FORMAT));
    }

    /// Patches (live shows C1): saved as their own part with a needs
    /// line, so an older build refuses the project rather than drop them,
    /// and opened back with a rig for the audio loop. A project without
    /// patches has neither, and opens with none (not the last project's).
    #[test]
    fn a_projects_patches_save_with_a_needs_line_and_open_back() {
        use mpfree_patch::{Layout, Patches};
        let none = &crate::plugins::Plugins::none();
        let c = collected(String::new(), InstrumentList::new().text());
        let plain = snapshot(&c, Vec::new());
        assert!(plain.part(PATCHES).is_none());
        let o = opening(&plain, 44_100, "x", none).unwrap();
        assert!(o.patch_list.list.is_empty());
        assert!(o.patches.as_ref().is_some_and(|p| p.rig.is_empty()));
        let mut split = Layout::BassAndKeys.patch("Split", "track 2");
        split.zones[1].plays = "instrument 6".into();
        let patches = Patches {
            list: vec![Layout::Whole.patch("Piano", "track 1"), split],
        };
        let snap = snapshot(&c, vec![(PATCHES.to_string(), patches.to_text())]);
        let needs = snap
            .meta
            .extra
            .iter()
            .find(|(k, _)| k == NEEDS_KEY)
            .map(|(_, v)| v.as_str());
        assert_eq!(needs, Some(PATCHES_NEED));
        assert_eq!(check(&snap), Ok(FORMAT));
        let o = opening(&snap, 44_100, "x", none).unwrap();
        assert_eq!(o.patch_list, patches);
        let rig = o.patches.as_ref().unwrap();
        assert_eq!(rig.rig.len(), 2);
        assert_eq!(rig.synths, [Some(6), None, None, None]);
    }

    /// Phase 2: a project with an audio clip says it needs audio clips on
    /// project.txt's needs line. Phase 1's gate (its features: synths
    /// without tracks and audio tracks) refuses it in plain words before
    /// reading any part, so the project open in that build stays as it
    /// was (`opening` is the gate, and the app swaps only on its Ok); this
    /// build opens it.
    #[test]
    fn a_project_with_an_audio_clip_needs_audio_clips_and_phase_1_refuses_it() {
        let mut c = collected(String::new(), InstrumentList::new().text());
        let mut t = mpfree_seq::Track::new_audio("Audio 1", 0);
        c.clips.give_track_id(&mut t);
        let mut clip = mpfree_seq::Clip::new("Hook", 3840);
        clip.audio = Some(mpfree_seq::AudioClip::of(
            mpfree_seq::RecId(5),
            0,
            88_200,
            3840,
            120.0,
        ));
        t.slots[0] = Some(clip);
        c.clips.tracks.push(t);
        c.clips.check().unwrap();
        let snap = snapshot(&c, Vec::new());
        let line = snap.meta.extra.iter().find(|(k, _)| k == NEEDS_KEY);
        assert_eq!(
            line.map(|(_, v)| v.as_str()),
            Some("audio-tracks audio-clips")
        );
        assert_eq!(check(&snap), Ok(FORMAT));
        let phase_1 = [SYNTHS_WITHOUT_TRACKS, AUDIO_TRACKS];
        assert_eq!(
            check_against(&snap, &phase_1),
            Err(
                "it needs audio-clips, which this MPFree hasn't got. Update MPFree to open it"
                    .to_string()
            )
        );
        // Deleted from its cell while a block still plays it (step 2d),
        // the song keeps it, and the line still names audio clips.
        c.clips.give_clip_ids();
        let t = c.clips.tracks.len() - 1;
        let clip = c.clips.tracks[t].slots[0].take().unwrap();
        let id = clip.id;
        c.clips.arrangement.clips.keep(clip).unwrap();
        c.clips
            .arrangement
            .place(mpfree_seq::Placement::new(t, id, 0, 3840))
            .unwrap();
        c.clips.check().unwrap();
        let snap = snapshot(&c, Vec::new());
        let line = snap.meta.extra.iter().find(|(k, _)| k == NEEDS_KEY);
        assert_eq!(
            line.map(|(_, v)| v.as_str()),
            Some("audio-tracks audio-clips")
        );
        // Without the clip, the line names audio tracks alone.
        c.clips.arrangement.remove(0);
        assert!(c.clips.arrangement.clips.is_empty());
        let snap = snapshot(&c, Vec::new());
        assert_eq!(check_against(&snap, &phase_1), Ok(FORMAT));
    }

    /// Phase 4b: a project with a loop cell on an audio track says it
    /// needs audio loops, and a build from before phase 4 refuses it in
    /// plain words; this build opens it.
    #[test]
    fn a_project_with_a_loop_cell_needs_audio_loops_and_phase_2_refuses_it() {
        let mut c = collected(String::new(), InstrumentList::new().text());
        let mut t = mpfree_seq::Track::new_audio("Audio 1", 0);
        c.clips.give_track_id(&mut t);
        t.slots[0] = Some(mpfree_seq::Clip::new_audio_loop(
            mpfree_seq::LoopId(0x5eed),
            "Loop",
            3840,
        ));
        c.clips.tracks.push(t);
        c.clips.give_clip_ids();
        c.clips.check().unwrap();
        let snap = snapshot(&c, Vec::new());
        let line = snap.meta.extra.iter().find(|(k, _)| k == NEEDS_KEY);
        assert_eq!(
            line.map(|(_, v)| v.as_str()),
            Some("audio-tracks audio-loops")
        );
        assert_eq!(check(&snap), Ok(FORMAT));
        let phase_2 = [
            SYNTHS_WITHOUT_TRACKS,
            AUDIO_TRACKS,
            AUDIO_CLIPS,
            LINKED_SONG_LIST,
        ];
        assert_eq!(
            check_against(&snap, &phase_2),
            Err(
                "it needs audio-loops, which this MPFree hasn't got. Update MPFree to open it"
                    .to_string()
            )
        );
    }

    /// Phase 5: an audio clip's region following the tempo, or a song
    /// region's (the audio tracks' part), makes the project need
    /// `audio-tempo`, and a build from before phase 5 refuses it in plain
    /// words; audio at its recorded rate needs nothing new.
    #[test]
    fn audio_following_the_tempo_needs_audio_tempo_and_phase_4_refuses_it() {
        use mpfree_audiotracks::save::{to_text, Saved, TakeFile, TrackFile};
        let needs = |c: &Collected, extra: Vec<(String, String)>| {
            let snap = snapshot(c, extra);
            let line = snap.meta.extra.iter().find(|(k, _)| k == NEEDS_KEY);
            (line.map(|(_, v)| v.clone()), snap)
        };
        let mut c = collected(String::new(), InstrumentList::new().text());
        let mut t = mpfree_seq::Track::new_audio("Audio 1", 0);
        c.clips.give_track_id(&mut t);
        let mut clip = mpfree_seq::Clip::new("Hook", 3840);
        clip.audio = Some(mpfree_seq::AudioClip::of(
            mpfree_seq::RecId(5),
            0,
            88_200,
            3840,
            120.0,
        ));
        t.slots[0] = Some(clip);
        c.clips.tracks.push(t);
        c.clips.check().unwrap();
        assert_eq!(
            needs(&c, Vec::new()).0.as_deref(),
            Some("audio-tracks audio-clips")
        );
        let t = c.clips.tracks.len() - 1;
        let a = c.clips.tracks[t].slots[0].as_mut().unwrap();
        a.audio
            .as_mut()
            .unwrap()
            .set_follow(mpfree_seq::FollowTempo::Repitch, false);
        let (line, snap) = needs(&c, Vec::new());
        assert_eq!(
            line.as_deref(),
            Some("audio-tracks audio-clips audio-tempo")
        );
        assert_eq!(check(&snap), Ok(FORMAT));
        let phase_4: Vec<&str> = KNOWN_NEEDS
            .iter()
            .copied()
            .filter(|&n| n != AUDIO_TEMPO)
            .collect();
        assert_eq!(
            check_against(&snap, &phase_4),
            Err(
                "it needs audio-tempo, which this MPFree hasn't got. Update MPFree to open it"
                    .to_string()
            )
        );
        // A song region following the tempo, in the audio tracks' part.
        let c = collected(String::new(), InstrumentList::new().text());
        let mut region = mpfree_audiotracks::Region::of(0, 3840, 0, (0, 0.0), 120.0);
        let mut saved = Saved {
            rate: 44_100,
            tracks: vec![TrackFile {
                index: 0,
                id: 1,
                input: mpfree_audiotracks::Input::Left,
                monitor: mpfree_audiotracks::Monitor::Auto,
                from: String::new(),
                regions: vec![region],
            }],
            takes: vec![TakeFile {
                prov: None,
                path: None,
                id: 0,
                rec: mpfree_audiotracks::RecordingId(9),
                track: 0,
                group: 0,
                pass: 0,
                bpm: 120.0,
                anchor: 0.0,
                frames: 88_200,
                channels: 1,
                file: "take_9.wav".to_string(),
                audio: Vec::new(),
                varied: false,
                stretched: None,
            }],
        };
        let part = |s: &Saved| vec![(AUDIOTRACKS.to_string(), to_text(s))];
        assert_eq!(needs(&c, part(&saved)).0, None, "at its recorded rate");
        region.follow = mpfree_audiotracks::FollowTempo::Repitch;
        saved.tracks[0].regions[0] = region;
        assert_eq!(needs(&c, part(&saved)).0.as_deref(), Some("audio-tempo"));

        // A take a render made, saying where it came from (phase 6.0.1):
        // a build from before would drop that at its next save.
        use mpfree_audiotracks::render::{Provenance, Purpose, RenderDesc};
        region.follow = mpfree_audiotracks::FollowTempo::Off;
        saved.tracks[0].regions[0] = region;
        let rec = mpfree_audiotracks::RecordingId(9);
        let made = RenderDesc::frames(rec, 88_200, 0, 88_200, Purpose::Recording);
        saved.takes[0].prov = Some(Provenance::of(&made, 1_764_100_000));
        let (line, snap) = needs(&c, part(&saved));
        assert_eq!(line.as_deref(), Some("audio-provenance"));
        assert_eq!(check(&snap), Ok(FORMAT));
        let before: Vec<&str> = KNOWN_NEEDS
            .iter()
            .copied()
            .filter(|&n| n != AUDIO_PROVENANCE)
            .collect();
        assert_eq!(
            check_against(&snap, &before),
            Err(
                "it needs audio-provenance, which this MPFree hasn't got. Update MPFree to open it"
                    .to_string()
            )
        );

        // A region played backwards (phase 6.1): a build from before would
        // play it forwards from the wrong frames.
        saved.takes[0].prov = None;
        let map = mpfree_transport::time::TempoMap::constant(120.0).unwrap();
        region.reverse_it(&map, 44_100);
        saved.tracks[0].regions[0] = region;
        let (line, snap) = needs(&c, part(&saved));
        assert_eq!(line.as_deref(), Some("audio-reverse"));
        let before: Vec<&str> = KNOWN_NEEDS
            .iter()
            .copied()
            .filter(|&n| n != AUDIO_REVERSE)
            .collect();
        assert_eq!(
            check_against(&snap, &before),
            Err(
                "it needs audio-reverse, which this MPFree hasn't got. Update MPFree to open it"
                    .to_string()
            )
        );
        // And an audio clip's region played backwards.
        let mut c = collected(String::new(), InstrumentList::new().text());
        let mut t = mpfree_seq::Track::new_audio("Audio 1", 0);
        c.clips.give_track_id(&mut t);
        let mut clip = mpfree_seq::Clip::new("Hook", 3840);
        let mut audio = mpfree_seq::AudioClip::of(mpfree_seq::RecId(5), 0, 88_200, 3840, 120.0);
        audio.regions[0].reverse_about(88_200);
        audio.last_frame = 0;
        clip.audio = Some(audio);
        t.slots[0] = Some(clip);
        c.clips.tracks.push(t);
        c.clips.check().unwrap();
        assert_eq!(
            needs(&c, Vec::new()).0.as_deref(),
            Some("audio-tracks audio-clips audio-reverse")
        );
    }

    /// Sampler step 16: a learned control that names a kit's pad or a
    /// synth by its number in the list (`kit9.pad5.2`, `i9.12`) makes the
    /// project need `learn-by-instrument`, since an older build can't read
    /// those lines; one by track, or kept for every project, doesn't.
    #[test]
    fn a_control_learned_by_instrument_says_the_project_needs_it() {
        let line = |target: &str| {
            format!("learn = any | ch 1 | cc 74 | {target} | 0.0000 1.0000 | absolute | jump\n")
        };
        let midi = |lines: &str| (MIDI.to_string(), format!("mpfree-midi 1\n{lines}"));
        let needs = |extra: Vec<(String, String)>| {
            let c = collected(String::new(), InstrumentList::new().text());
            let snap = snapshot(&c, extra);
            let line = snap
                .meta
                .extra
                .iter()
                .find(|(k, _)| k == NEEDS_KEY)
                .map(|(_, v)| v.clone());
            (snap, line)
        };
        assert_eq!(needs(vec![midi(&line("t3.pad5.2"))]).1, None);
        assert_eq!(needs(vec![midi(&line("t3.inst.12"))]).1, None);
        let rig = line("i9.12").replace("learn =", "learn-rig =");
        assert_eq!(needs(vec![midi(&rig)]).1, None, "only the project's own");
        for target in ["kit9.pad5.2", "i9.12"] {
            let (snap, line) = needs(vec![midi(&line(target))]);
            assert_eq!(line.as_deref(), Some(LEARN_BY_INSTRUMENT), "{target}");
            assert_eq!(check(&snap), Ok(FORMAT));
        }
        assert!(mpfree_midi::learn::Saved::parse(
            "any | ch 1 | cc 74 | kit9.pad5.2 | 0.0000 1.0000 | absolute | jump"
        )
        .is_some());
    }

    /// Sampler step 16, part b: a project saved before it has its learned
    /// pad settings and synth knobs by track. As it opens, each names what
    /// its track plays then, by its number in the list: the track's kit
    /// (kit 1 for a track the part doesn't name), the track's own
    /// instrument, the one it plays by a send, else the shared synth. A
    /// pad on a track that plays the synth, a strip's control and a
    /// control kept for every project stay as they are.
    #[test]
    fn learned_controls_by_track_move_up_to_what_the_track_plays() {
        use crate::instruments::free;
        let mut list = InstrumentList::new();
        list.follow_kits(3);
        list.follow(1 << 2);
        list.follow_free(1);
        let n = |id: Option<InstrumentId>| id.unwrap().number();
        let (kit_1, kit_3) = (n(list.of_kit(0)), n(list.of_kit(2)));
        let (own_3, free_1) = (n(list.own_of(2)), n(list.free_of(0)));
        // Track 2 plays kit 3, track 4 the synth; track 5 plays free place
        // 1's synth by a send, track 6 track 3's own.
        let track_kits = [(1, Some(2)), (3, None)];
        let sends = [(4, free(0)), (5, 2)];
        let line = |key: &str, target: &str| {
            format!("{key} = any | ch 1 | cc 74 | {target} | 0.0000 1.0000 | absolute | jump")
        };
        let targets = [
            ("t0.pad4.2", format!("kit{kit_1}.pad4.2")),
            ("t1.pad4.2", format!("kit{kit_3}.pad4.2")),
            ("t3.pad4.2", "t3.pad4.2".to_string()),
            ("t2.inst.12", format!("i{own_3}.12")),
            ("t4.inst.12", format!("i{free_1}.12")),
            ("t5.inst.12", format!("i{own_3}.12")),
            ("t0.inst.12", "i1.12".to_string()),
            ("t0.mix.0", "t0.mix.0".to_string()),
        ];
        let mut text = String::from("mpfree-midi 1\nfollow.start-stop = off\n");
        for (old, _) in &targets {
            text.push_str(&line("learn", old));
            text.push('\n');
        }
        let rig = line("learn-rig", "t0.pad4.2");
        text.push_str(&rig);
        text.push('\n');
        let (moved, count) = learns_moved_up(&text, &track_kits, &sends, &list);
        assert_eq!(count, 6, "{moved}");
        let lines: Vec<&str> = moved.lines().collect();
        assert_eq!(lines[..2], ["mpfree-midi 1", "follow.start-stop = off"]);
        for (i, (old, new)) in targets.iter().enumerate() {
            assert_eq!(lines[2 + i], line("learn", new), "{old}");
        }
        assert_eq!(lines[2 + targets.len()], rig, "kept for every project");
        assert!(learns_by_instrument(&moved));
        // Opening it again moves nothing more.
        assert_eq!(
            learns_moved_up(&moved, &track_kits, &sends, &list),
            (moved.clone(), 0)
        );
    }

    /// A project with a free loop (Sync: Free) says it needs free loops,
    /// so an older build doesn't open its free loops as song loops; with
    /// song loops only, it needs nothing. This build opens it.
    #[test]
    fn a_project_with_a_free_loop_says_it_needs_free_loops() {
        use mpfree_looper::save::{to_text, ClockFile, LayerFile, LoopFile, Saved};
        use mpfree_looper::Clock;
        let c = collected(String::new(), InstrumentList::new().text());
        let part = |clock: Clock| {
            let file = LoopFile {
                frames: 2,
                ticks: 96,
                origin: 0,
                level: 1.0,
                muted: false,
                bars: None,
                after: mpfree_looper::After::Play,
                tempo: mpfree_looper::LoopTempo::default(),
                starts: mpfree_looper::Starts::Bar,
                fade_old: 1.0,
                speed: 0,
                rate: 0,
                id: 0,
                clock,
                layers: vec![LayerFile {
                    level: 1.0,
                    pan: 0.0,
                    muted: false,
                    solo: false,
                    faded: 1.0,
                    file: "loop-1.wav".into(),
                    audio: Vec::new(),
                    raw: None,
                }],
                raw: None,
            };
            let saved = Saved {
                rate: 44_100,
                selected: 0,
                loops: vec![(0, file)],
                free_clock: (clock == Clock::Free).then_some(ClockFile {
                    bpm: 97.5,
                    meter: mpfree_transport::Meter::new(4, 4).unwrap(),
                    top: 0,
                }),
                kept: Vec::new(),
            };
            snapshot(&c, vec![(LOOPER.to_string(), to_text(&saved))])
        };
        let needs = |snap: &Snapshot| {
            snap.meta
                .extra
                .iter()
                .find(|(k, _)| k == NEEDS_KEY)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(needs(&part(Clock::Song)), None, "song loops need nothing");
        let free = part(Clock::Free);
        assert_eq!(needs(&free).as_deref(), Some(FREE_LOOPS));
        assert_eq!(check(&free), Ok(FORMAT));
    }

    /// Loops kept as the looper holds them (`mpfree-looper 2`, audio tracks
    /// phase 4c.2): the project needs `loop-recordings`, which a build from
    /// before it refuses with the reason; this build opens it.
    #[test]
    fn a_project_with_loops_as_recordings_needs_loop_recordings() {
        use mpfree_looper::save::{to_text, LayerFile, LoopFile, RawLayer, RawShape, Saved};
        let c = collected(String::new(), InstrumentList::new().text());
        let file = LoopFile {
            frames: 2,
            ticks: 96,
            origin: 0,
            level: 1.0,
            muted: false,
            bars: None,
            after: mpfree_looper::After::Play,
            tempo: mpfree_looper::LoopTempo::default(),
            starts: mpfree_looper::Starts::Bar,
            fade_old: 1.0,
            speed: 0,
            rate: 0,
            id: 0,
            clock: mpfree_looper::Clock::Song,
            layers: vec![LayerFile {
                level: 1.0,
                pan: 0.0,
                muted: false,
                solo: false,
                faded: 1.0,
                file: "loop_1.wav".into(),
                audio: Vec::new(),
                raw: Some(RawLayer {
                    size: 2,
                    valid: (0, 2),
                    pieces: vec![(0, 2, false)],
                    replace: None,
                    rec: 7,
                    from: Vec::new(),
                }),
            }],
            raw: Some(RawShape {
                seam: 0,
                region: None,
                captured: (0, 0),
                cut: 2,
            }),
        };
        let saved = Saved {
            rate: 44_100,
            selected: 0,
            loops: vec![(0, file)],
            free_clock: None,
            kept: Vec::new(),
        };
        let snap = snapshot(&c, vec![(LOOPER.to_string(), to_text(&saved))]);
        let needs = snap.meta.extra.iter().find(|(k, _)| k == NEEDS_KEY);
        assert_eq!(needs.map(|(_, v)| v.as_str()), Some(LOOP_RECORDINGS));
        assert_eq!(check(&snap), Ok(FORMAT));
        // A build without it: refused, with the reason.
        let mut old = snap.clone();
        for (k, v) in &mut old.meta.extra {
            if k == NEEDS_KEY {
                *v = "loop-recordings-2".into();
            }
        }
        assert!(check(&old).unwrap_err().contains("loop-recordings-2"));
    }

    /// Phase 0's gate (docs/dev/design/project-safety.md): a project that
    /// needs something this build hasn't got, or has a part this build
    /// can't read (clips saved as `mpfree-clips 9` here, as an
    /// `mpfree-clips 2` project is to a build from before it), doesn't
    /// open, and says why in plain words. A part it hasn't got is New's.
    #[test]
    fn a_project_this_build_cant_read_whole_doesnt_open_and_says_why() {
        let none = &crate::plugins::Plugins::none();
        let good = snapshot(
            &collected(String::new(), InstrumentList::new().text()),
            Vec::new(),
        );
        assert_eq!(check(&good), Ok(FORMAT));
        assert!(opening(&good, 44_100, "x", none).is_ok());

        let mut needs = good.clone();
        needs.meta.extra.push((
            NEEDS_KEY.to_string(),
            "loop-points stretch loop-points".to_string(),
        ));
        assert_eq!(
            opening(&needs, 44_100, "x", none).err().as_deref(),
            Some("it needs loop-points, stretch, which this MPFree hasn't got. Update MPFree to open it")
        );

        let with_part = |name: &str, text: &str| {
            let mut snap = good.clone();
            snap.parts.retain(|(n, _)| n != name);
            snap.parts.push((name.to_string(), text.to_string()));
            opening(&snap, 44_100, "x", none).err().unwrap_or_default()
        };
        for (name, text, why) in [
            (CLIPS, "mpfree-clips 9\n", "its clips can't be read ("),
            (MIXER, "mpfree-mixer 9\n", "its mixer can't be read ("),
            (SYNTH, "mpfree-synth 2\n", "its synth can't be read ("),
            (SAMPLER, "mpfree-sampler 2\n", "its kits can't be read ("),
            (LOOPER, "mpfree-looper 3\n", "its loops can't be read ("),
            (
                AUDIOTRACKS,
                "mpfree-audiotracks 9\n",
                "its audio tracks can't be read (",
            ),
            (ARP, "mpfree-arp 2\n", "its arps can't be read ("),
            (
                PATCHES,
                "mpfree-patches 1\npatch = Lead\nzone = track 1\nkeys = 60 40\n",
                "its patches can't be read (",
            ),
            (
                INSTRUMENTS,
                "mpfree-instruments 9\n",
                "its tracks' instruments can't be read (",
            ),
        ] {
            let said = with_part(name, text);
            assert!(said.starts_with(why), "{name}: {said}");
        }

        // Saved before the clips, mixer, modulation and synth parts: New's.
        let mut old = good.clone();
        old.parts
            .retain(|(n, _)| ![CLIPS, MIXER, MOD, SYNTH].contains(&n.as_str()));
        assert!(!is_complete(&old) && is_complete(&good));
        let d = test_defaults();
        let filled = completed(&old, &d);
        assert!(is_complete(&filled));
        assert_eq!(filled.part(MIXER), Some(d.mixer.as_str()));
        assert_eq!(filled.part(SYNTH), Some(d.synth.as_str()));
        assert_eq!(completed(&good, &d).parts, good.parts, "nothing to add");
        let o = opening(&filled, 44_100, "x", none).unwrap();
        assert!(o.time.is_some() && o.mix.is_some() && o.synth.is_some());
        // No loops or audio tracks part: none, not the last project's.
        assert!(o.clear_loops && o.clear_audio);
    }

    /// The instruments part with FM on track 2 and Poly on track 4, each
    /// at its start sound.
    fn fm_on_2_and_poly_on_4() -> String {
        use crate::instruments::{make, Instruments};
        use crate::synth::Engine;
        let (rate, plugins) = (44_100, crate::plugins::Plugins::none());
        let synth = crate::synth::Synth::new(rate);
        let mut inst = Instruments::new(rate, PERIOD);
        for (track, engine) in [(1, Engine::Fm), (3, Engine::Poly)] {
            let (id, extras, values) = synth.sound_of(engine);
            let made = make(&plugins, id, &extras, &values, rate, PERIOD).unwrap();
            let pads = synth.pads_for(engine);
            assert!(inst.put(track, made, pads, &synth.tuning_now()).is_ok());
        }
        instruments_text(&inst)
    }

    /// Step 4: a track that plays another track's own instrument is saved
    /// in the track kits part by that instrument's id, beside its kit, and
    /// comes back as a send. A send to an instrument that wasn't made
    /// plays the kit, said.
    #[test]
    fn a_track_that_plays_another_tracks_instrument_is_kept_and_comes_back() {
        use crate::instruments::{make, Instruments};
        use crate::synth::Engine;
        let (rate, plugins) = (44_100, crate::plugins::Plugins::none());
        let synth = crate::synth::Synth::new(rate);
        let mut inst = Instruments::new(rate, PERIOD);
        let (id, extras, values) = synth.sound_of(Engine::Fm);
        let made = make(&plugins, id, &extras, &values, rate, PERIOD).unwrap();
        let pads = synth.pads_for(Engine::Fm);
        assert!(inst.put(1, made, pads, &synth.tuning_now()).is_ok());
        inst.set_send(5, Some(1)).unwrap();
        let mut list = InstrumentList::new();
        list.follow(inst.held_tracks());
        // Four kits, instruments 3 to 6 after track 2's.
        list.follow_kits(4);
        let mut kits = crate::sampler::TrackKits::new(4);
        kits.set(5, 2);
        let text = track_kits_text(&kits, &inst, &list, 6);
        assert_eq!(
            text,
            format!("{TRACK_KITS_FORMAT}\ntrack 6 instrument 5\ntrack 6 instrument 2\n")
        );
        // With 5 tracks there is no track 6 (Add a part's New track while
        // it tries): its send isn't saved.
        assert_eq!(
            track_kits_text(&kits, &inst, &list, 5),
            format!("{TRACK_KITS_FORMAT}\ntrack 6 instrument 5\n")
        );
        let mut c = collected(text.clone(), list.text());
        c.instruments = instruments_text(&inst);
        let o = opening(&snapshot(&c, Vec::new()), rate, "x", &plugins).unwrap();
        assert_eq!(o.track_kits, [(5, Some(2))], "its kit stays under it");
        assert_eq!(o.sends, [(5, 1)]);
        assert!(instrument_notes(&o).is_empty(), "{:?}", o.notes);
        // The instrument's sound missing: its id goes, and the send with it.
        let c = collected(text, list.text());
        let o = opening(&snapshot(&c, Vec::new()), rate, "x", &plugins).unwrap();
        assert!(o.sends.is_empty());
        assert!(
            o.notes.iter().any(|n| n
                == "project: track 6 plays its kit (its instrument 2 isn't in the project's list)"),
            "{:?}",
            o.notes
        );
    }

    /// Step 6: an instrument no track has (a synth picked for the pads,
    /// in a free place) is saved in the instruments part as "free N" and
    /// in the list by its id, and a track that plays it by that id; all of
    /// it comes back the same.
    #[test]
    fn a_free_places_instrument_and_a_track_that_plays_it_come_back() {
        use crate::instruments::{free, make, Instruments};
        use crate::synth::Engine;
        let (rate, plugins) = (44_100, crate::plugins::Plugins::none());
        let synth = crate::synth::Synth::new(rate);
        let mut inst = Instruments::new(rate, PERIOD);
        let (id, extras, values) = synth.sound_of(Engine::Fm);
        let made = make(&plugins, id, &extras, &values, rate, PERIOD).unwrap();
        let pads = synth.pads_for(Engine::Fm);
        assert!(inst.put(free(2), made, pads, &synth.tuning_now()).is_ok());
        inst.set_send(5, Some(free(2))).unwrap();
        let mut list = InstrumentList::new();
        list.follow(inst.held_tracks());
        list.follow_free(inst.held_free());
        let kits = crate::sampler::TrackKits::new(4);
        let text = track_kits_text(&kits, &inst, &list, 6);
        assert!(text.ends_with("\ntrack 6 instrument 2\n"), "{text}");
        let mut c = collected(text, list.text());
        c.instruments = instruments_text(&inst);
        assert!(
            c.instruments.contains("\nfree 3 mpfree.fm\n"),
            "{}",
            c.instruments
        );
        let snap = snapshot(&c, Vec::new());
        // An older build must not open it (its `free` block's settings
        // would go to the last track's instrument): the project says it
        // needs synths without tracks, which this build has.
        assert!(snap
            .meta
            .extra
            .contains(&(NEEDS_KEY.to_string(), SYNTHS_WITHOUT_TRACKS.to_string())));
        let o = opening(&snap, rate, "x", &plugins).expect("it opens");
        assert!(instrument_notes(&o).is_empty(), "{:?}", o.notes);
        assert_eq!(o.instrument_list, list);
        let back: Vec<usize> = o.instruments.iter().flatten().map(|l| l.track).collect();
        assert_eq!(back, [free(2)]);
        assert_eq!(o.sends, [(5, free(2))]);
    }

    /// Step 2b: the tracks' own instruments join the list, each by its
    /// id. Saved, the list names each one's track, and opened again every
    /// one keeps its id, saying nothing.
    #[test]
    fn the_tracks_own_instruments_get_ids_that_come_back() {
        let none = &crate::plugins::Plugins::none();
        let mut list = InstrumentList::new();
        list.follow(1 << 1 | 1 << 3);
        let mut c = collected(String::new(), list.text());
        c.instruments = fm_on_2_and_poly_on_4();
        let snap = snapshot(&c, Vec::new());
        assert_eq!(
            snap.part(INSTRUMENT_LIST),
            Some(
                "mpfree-instrument-list 2\nnext 4\ninstrument 1 shared-synth\n\
                 instrument 2 own track 2\ninstrument 3 own track 4\n"
            )
        );
        let o = opening(&snap, 44_100, "it", none).unwrap();
        assert_eq!(o.instruments.iter().flatten().count(), 2);
        assert_eq!(o.instrument_list, list);
        assert!(instrument_notes(&o).is_empty(), "{:?}", o.notes);
    }

    /// A newer project whose list and instruments part disagree: a track's
    /// instrument with no id gets the next one, an id whose track has no
    /// instrument is gone, and each is said. A track pointed at another
    /// track's own instrument plays it (step 4), and one pointed at its own
    /// plays that, said.
    #[test]
    fn a_list_that_disagrees_with_the_instruments_part_is_put_right_and_said() {
        let none = &crate::plugins::Plugins::none();
        let mut c = collected(
            format!("{TRACK_KITS_FORMAT}\ntrack 7 instrument 5\ntrack 2 instrument 5\n"),
            "mpfree-instrument-list 2\nnext 9\ninstrument 1 shared-synth\n\
             instrument 5 own track 2\ninstrument 6 own track 6\n"
                .to_string(),
        );
        c.instruments = fm_on_2_and_poly_on_4();
        let o = opening(&snapshot(&c, Vec::new()), 44_100, "x", none).unwrap();
        let id = InstrumentId::from_number;
        let list = &o.instrument_list;
        assert_eq!(
            (list.own_of(1), list.own_of(3), list.own_of(5)),
            (id(5), id(9), None)
        );
        assert!(o.track_kits.is_empty());
        assert_eq!(o.sends, [(6, 1)], "track 7 plays track 2's");
        assert_eq!(
            instrument_notes(&o),
            [
                "project: instrument 6 (track 6's own) isn't there, so it is gone from the list",
                "project: track 4's own instrument had no id in the list; it is instrument 9 now",
                "project: track 2 plays its own instrument 5 (it said it plays it from another track)",
            ]
        );
    }

    /// Step 2c: tracks get lasting ids as a project opens. One saved
    /// before tracks had ids gets 1, 2, 3 ... saying nothing; one that
    /// says the next id but has a track without an id, or two sharing one,
    /// gets new ones for those, said. The time engine keeps them.
    #[test]
    fn tracks_get_lasting_ids_as_a_project_opens() {
        use mpfree_seq::{Track, TrackId};
        let none = &crate::plugins::Plugins::none();
        let mut c = collected(String::new(), InstrumentList::new().text());
        for i in 0..3 {
            c.clips
                .tracks
                .push(Track::new(&format!("Track {}", i + 1), i));
        }
        let o = opening(&snapshot(&c, Vec::new()), 44_100, "old", none).unwrap();
        let ids = |o: &Opening| -> Vec<TrackId> {
            let t = o.time.as_ref().expect("the clips open");
            t.project().tracks.iter().map(|t| t.id).collect()
        };
        assert_eq!(ids(&o), [TrackId(1), TrackId(2), TrackId(3)]);
        assert!(
            !o.notes.iter().any(|n| n.contains("lasting id")),
            "{:?}",
            o.notes
        );

        c.clips.next_track = 9;
        c.clips.tracks[0].id = TrackId(7);
        c.clips.tracks[1].id = TrackId(7);
        let o = opening(&snapshot(&c, Vec::new()), 44_100, "damaged", none).unwrap();
        assert_eq!(ids(&o), [TrackId(7), TrackId(9), TrackId(10)]);
        assert!(
            o.notes.iter().any(|n| n
                == "project: 2 of its tracks had no lasting id, or shared one; they have new ones"),
            "{:?}",
            o.notes
        );
    }

    /// Phase 4e.5: loops play on audio tracks, so a project saved with a
    /// Loop track is refused when opened, saying why; one with none opens.
    #[test]
    fn a_project_with_a_loop_track_is_refused() {
        use mpfree_seq::Track;
        let none = &crate::plugins::Plugins::none();
        let mut c = collected(String::new(), InstrumentList::new().text());
        c.clips.tracks.push(Track::new("Track 1", 0));
        assert!(opening(&snapshot(&c, Vec::new()), 44_100, "fine", none).is_ok());
        c.clips.tracks.push(Track::new("Loops A", 1));
        let mut old = snapshot(&c, Vec::new());
        for (name, text) in old.parts.iter_mut() {
            if name == CLIPS {
                *text = text.replace("track Loops A\n", "track Loops A\nloops pads\n");
                assert!(text.contains("loops pads"), "{text}");
            }
        }
        let why = opening(&old, 44_100, "old", none).expect_err("refused");
        assert_eq!(why, LOOP_TRACKS_REFUSED);
    }

    /// Arrange 1.1: clips get lasting ids as a project opens, and keep
    /// them through a save. One saved before clips had ids gets 1, 2, 3
    /// ... in track and row order, saying nothing; one that says the next
    /// id but has a clip without one, or two sharing one, gets new ones
    /// for those, said.
    #[test]
    fn clips_get_lasting_ids_as_a_project_opens() {
        use mpfree_seq::{Clip, ClipId, Track};
        let none = &crate::plugins::Plugins::none();
        let mut c = collected(String::new(), InstrumentList::new().text());
        for i in 0..2 {
            c.clips
                .tracks
                .push(Track::new(&format!("Track {}", i + 1), i));
        }
        c.clips.tracks[1].slots[0] = Some(Clip::new("bass", 3840));
        c.clips.tracks[0].slots[4] = Some(Clip::new("fill", 3840));
        c.clips.tracks[0].slots[1] = Some(Clip::new("beat", 3840));
        let ids = |o: &Opening| -> Vec<(String, ClipId)> {
            let t = o.time.as_ref().expect("the clips open");
            t.project()
                .cell_clips()
                .map(|(_, _, c)| (c.name.clone(), c.id))
                .collect()
        };
        let o = opening(&snapshot(&c, Vec::new()), 44_100, "old", none).unwrap();
        let named = |v: [(&str, u32); 3]| -> Vec<(String, ClipId)> {
            v.iter().map(|(n, i)| (n.to_string(), ClipId(*i))).collect()
        };
        assert_eq!(ids(&o), named([("beat", 1), ("fill", 2), ("bass", 3)]));
        assert!(
            !o.notes.iter().any(|n| n.contains("lasting id")),
            "{:?}",
            o.notes
        );
        // Saved with them, they come back as they were.
        let opened = o.time.as_ref().unwrap().project().clone();
        let as_made = std::mem::replace(&mut c.clips, opened);
        let back = opening(&snapshot(&c, Vec::new()), 44_100, "saved", none).unwrap();
        assert_eq!(ids(&back), named([("beat", 1), ("fill", 2), ("bass", 3)]));
        assert_eq!(back.time.as_ref().unwrap().project().next_clip, 4);
        c.clips = as_made;

        c.clips.next_clip = 9;
        c.clips.tracks[0].slots[1].as_mut().unwrap().id = ClipId(7);
        c.clips.tracks[0].slots[4].as_mut().unwrap().id = ClipId(7);
        let o = opening(&snapshot(&c, Vec::new()), 44_100, "damaged", none).unwrap();
        assert_eq!(ids(&o), named([("beat", 7), ("fill", 9), ("bass", 10)]));
        assert!(
            o.notes.iter().any(|n| n
                == "project: 2 of its clips had no lasting id, or shared one; they have new ones"),
            "{:?}",
            o.notes
        );
    }

    /// Looper redesign step 4c: a tempo a free first loop set is any
    /// number, and the loop is its length only at that tempo. A project
    /// keeps it exactly through its text and opens the song at it.
    #[test]
    fn a_tempo_from_a_loop_comes_back_exactly() {
        let bar = 4 * mpfree_transport::time::PPQ as i64;
        let from_loop = mpfree_looper::read_bars(123_457, 44_100, bar, None, None)
            .unwrap()
            .bpm;
        for tempo in [117.3456, from_loop] {
            let c = Collected {
                tempo,
                swing: mpfree_transport::time::Swing::new(240, 50).unwrap(),
                clips: mpfree_seq::Project::default(),
                mixer: format!("{MIXER_FORMAT}\n"),
                modu: String::new(),
                synth: format!("{SYNTH_FORMAT}\n"),
                arp: format!("{}\n", crate::app::ARP_HEADER),
                perform: String::new(),
                xy: String::new(),
                instruments: format!("{INSTRUMENTS_FORMAT}\n"),
                track_kits: String::new(),
                instrument_list: InstrumentList::new().text(),
                pads: String::new(),
                tunings: String::new(),
                loops: None,
                audio: None,
            };
            let snap = snapshot(&c, Vec::new());
            let text = snap.meta.to_text();
            let back = Snapshot {
                meta: mpfree_library::Meta::parse(&text).unwrap(),
                parts: snap.parts.clone(),
            };
            let o = opening(&back, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
            assert_eq!(o.tempo, Some(tempo), "{text}");
            let time = o.time.expect("the clips");
            assert_eq!(time.info().bpm, tempo);
        }
    }

    /// The Perform set goes in its own part and comes back on open; a
    /// project saved before the part has none, and opens with a new
    /// project's set.
    #[test]
    fn the_perform_set_is_kept_and_comes_back() {
        use crate::perform_pads::{PadAction, PerformSet};
        let mut set = PerformSet::default();
        set.pages[2].pads[0] = PadAction::Scene(3);
        let c = Collected {
            tempo: 120.0,
            swing: mpfree_transport::time::Swing::new(240, 50).unwrap(),
            clips: mpfree_seq::Project::default(),
            mixer: format!("{MIXER_FORMAT}\n"),
            modu: String::new(),
            synth: format!("{SYNTH_FORMAT}\n"),
            arp: format!("{}\n", crate::app::ARP_HEADER),
            perform: set.text(),
            xy: String::new(),
            instruments: format!("{INSTRUMENTS_FORMAT}\n"),
            track_kits: String::new(),
            instrument_list: InstrumentList::new().text(),
            pads: String::new(),
            tunings: String::new(),
            loops: None,
            audio: None,
        };
        let mut snap = snapshot(&c, Vec::new());
        let o = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
        let (back, skipped) = PerformSet::parse(o.perform.as_deref().unwrap());
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(back, set);
        snap.parts.retain(|(name, _)| name != PERFORM);
        let o = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
        assert_eq!(o.perform, None);
    }

    /// What the pads play is saved as the pads part and comes back; a
    /// project without it (New, or saved before it) follows the track.
    #[test]
    fn what_the_pads_play_is_kept_and_comes_back() {
        let mut c = collected(String::new(), InstrumentList::new().text());
        c.pads = crate::app::PadMap {
            base: crate::app::PadFocus::SYNTH,
            ..Default::default()
        }
        .text();
        let mut snap = snapshot(&c, Vec::new());
        assert_eq!(snap.part(PADS), Some("mpfree-pads 2\nplay instrument 1\n"));
        let o = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
        assert_eq!(o.pads.as_deref(), Some(c.pads.as_str()));
        snap.parts.retain(|(name, _)| name != PADS);
        let o = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
        assert_eq!(o.pads, None);
        let o = opening(
            &new_snapshot(&test_defaults()),
            44_100,
            "a new project",
            &crate::plugins::Plugins::none(),
        )
        .unwrap();
        assert_eq!(o.pads, None, "a new project follows the track");
    }

    /// A project saved before Drums was track 1's strip plays its clips'
    /// strip moves as it did (the sequencer thread's review of #624): an
    /// old clip on track 2 with a `t:fx1.2` lane still turns mixer track 1's
    /// (Synth's) insert 1; its strip lock now reaches track 2's own strip,
    /// and its effect lock, which turned Synth's effect, is dropped. All
    /// counted on the open's line. Track 1's, and a project saved since,
    /// are left as they are.
    #[test]
    fn an_old_projects_strip_moves_on_track_2_keep_their_strip() {
        use mpfree_seq::mpfree_moves::{Map, Point, Target};
        use mpfree_seq::mpfree_param::{track_strip, OnTrack, Owner, ParamAddr, RelAddr, Strip};
        use mpfree_seq::{Clip, Lock, Track};
        let fx = RelAddr::new(OnTrack::Insert(1), 2);
        let vol = RelAddr::new(OnTrack::Strip, 0);
        let mut clips = mpfree_seq::Project::default();
        for t in 0..3u16 {
            let mut track = Track::new(&format!("Track {}", t + 1), t);
            let mut clip = Clip::new("c", 3840);
            let lane = Target::Track(fx);
            let map = Map::linear(0.0, 1.0);
            let points = [Point::step(0, 0.25), Point::step(1920, 0.75)];
            clip.moves.reserve(lane, map, points.len()).unwrap();
            clip.moves.restore(lane, map, 0, 3840, &points).unwrap();
            clip.add_lock(Lock::new(0, None, vol, 0.5)).unwrap();
            clip.add_lock(Lock::new(960, None, fx, 0.5)).unwrap();
            track.slots[0] = Some(clip);
            clips.tracks.push(track);
        }
        let open = |mixer: String| {
            let c = Collected {
                tempo: 120.0,
                swing: mpfree_transport::time::Swing::new(240, 50).unwrap(),
                clips: clips.clone(),
                mixer,
                modu: String::new(),
                synth: format!("{SYNTH_FORMAT}\n"),
                arp: format!("{}\n", crate::app::ARP_HEADER),
                perform: String::new(),
                xy: String::new(),
                instruments: format!("{INSTRUMENTS_FORMAT}\n"),
                track_kits: String::new(),
                instrument_list: InstrumentList::new().text(),
                pads: String::new(),
                tunings: String::new(),
                loops: None,
                audio: None,
            };
            let o = opening(
                &snapshot(&c, Vec::new()),
                44_100,
                "a test",
                &crate::plugins::Plugins::none(),
            )
            .unwrap();
            let Some(time) = o.time else {
                panic!("the clips: {:?}", o.notes);
            };
            (time.project().clone(), o.notes)
        };
        let clip = |p: &mpfree_seq::Project, t: usize| p.tracks[t].slots[0].clone().unwrap();

        let (p, notes) = open(format!("{MIXER_FORMAT}\npadmutes 0\n"));
        let synth_fx = ParamAddr::new(Owner::Insert(Strip::Track(1), 1), 2);
        let two = clip(&p, 1);
        assert_eq!(two.moves.lanes().len(), 1);
        let lane = two.moves.lanes()[0].target;
        assert_eq!(lane, Target::Fixed(synth_fx));
        assert_eq!(
            lane.on(1),
            synth_fx,
            "track 2's lane still turns Synth's insert 1"
        );
        assert_eq!(two.moves.lanes()[0].points.len(), 2);
        assert_eq!(two.locks, vec![Lock::new(0, None, vol, 0.5)]);
        assert_eq!(two.locks[0].addr.on(1).owner, Owner::Strip(track_strip(1)));
        // Track 3's lane keeps Loop's insert; track 1's are as they were.
        assert_eq!(
            clip(&p, 2).moves.lanes()[0].target,
            Target::Fixed(ParamAddr::new(Owner::Insert(Strip::Track(2), 1), 2))
        );
        // As it was, but for the lasting id it got as it opened.
        assert_eq!(
            clip(&p, 0).copied(),
            clips.tracks[0].slots[0].clone().unwrap()
        );
        let line = notes
            .iter()
            .find(|n| n.starts_with("project: saved before Drums was track 1's strip"))
            .unwrap_or_else(|| panic!("{notes:?}"));
        assert!(
            line.contains("2 lanes on tracks 2 and up keep the strip they moved"),
            "{line}"
        );
        assert!(
            line.contains("2 strip locks on tracks 2 and up now reach their track's own strip"),
            "{line}"
        );
        assert!(
            line.contains("2 effect locks on tracks 2 and up dropped"),
            "{line}"
        );

        // Saved since: as written.
        let (p, notes) = open(format!("{MIXER_FORMAT}\npadmutes 0\ntrack1 t0\n"));
        assert_eq!(
            clip(&p, 1).copied(),
            clips.tracks[1].slots[0].clone().unwrap()
        );
        assert!(
            !notes.iter().any(|n| n.contains("saved before Drums")),
            "{notes:?}"
        );
    }

    /// The mixer's load knows whether track 1 has its own instrument, for
    /// a project saved before Drums was track 1's strip
    /// (`MixHost::tend_open`), and reads the `track1` line of one since.
    #[test]
    fn the_mixer_knows_where_track_1_played() {
        let open = |mixer: &str, track: usize| {
            let c = Collected {
                tempo: 120.0,
                swing: mpfree_transport::time::Swing::new(240, 50).unwrap(),
                clips: mpfree_seq::Project::default(),
                mixer: mixer.to_string(),
                modu: String::new(),
                synth: format!("{SYNTH_FORMAT}\n"),
                arp: format!("{}\n", crate::app::ARP_HEADER),
                perform: String::new(),
                xy: String::new(),
                instruments: format!("{INSTRUMENTS_FORMAT}\ntrack {track} mpfree.poly\n"),
                track_kits: String::new(),
                instrument_list: InstrumentList::new().text(),
                pads: String::new(),
                tunings: String::new(),
                loops: None,
                audio: None,
            };
            let snap = snapshot(&c, Vec::new());
            let o = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
            assert_eq!(o.instruments.iter().flatten().count(), 1, "{:?}", o.notes);
            let m = o.mix.expect("the mixer");
            (m.track1_own, m.track1)
        };
        let before = format!("{MIXER_FORMAT}\npadmutes 0\n");
        assert_eq!(open(&before, 1), (true, None));
        assert_eq!(open(&before, 2), (false, None));
        let since = format!("{MIXER_FORMAT}\npadmutes 0\ntrack1 t4\n");
        assert_eq!(
            open(&since, 2),
            (false, Some(StripId::Track(crate::mixing::TRACKS)))
        );
    }

    /// A project saved before the instruments part, or with no track's
    /// own instrument, has none: every track plays the kit.
    #[test]
    fn no_instruments_part_means_every_track_plays_the_kit() {
        let c = Collected {
            tempo: 120.0,
            swing: mpfree_transport::time::Swing::new(240, 50).unwrap(),
            clips: mpfree_seq::Project::default(),
            mixer: format!("{MIXER_FORMAT}\n"),
            modu: String::new(),
            synth: format!("{SYNTH_FORMAT}\n"),
            arp: format!("{}\n", crate::app::ARP_HEADER),
            perform: String::new(),
            xy: String::new(),
            instruments: format!("{INSTRUMENTS_FORMAT}\n"),
            track_kits: String::new(),
            instrument_list: InstrumentList::new().text(),
            pads: String::new(),
            tunings: String::new(),
            loops: None,
            audio: None,
        };
        let snap = snapshot(&c, Vec::new());
        assert!(snap.part(INSTRUMENTS).is_none(), "not written while empty");
        let o = opening(&snap, 44_100, "a test", &crate::plugins::Plugins::none()).unwrap();
        assert!(o.instruments.is_empty());
    }

    #[test]
    fn audio_takes_keep_the_names_the_tracks_gave_and_a_missing_one_is_said() {
        use mpfree_audiotracks::save::{wav, Saved, TakeFile, TrackFile};
        use mpfree_audiotracks::{Input, Monitor, RecordingId, Region};
        let dir = std::env::temp_dir().join(format!("mpfree-audio-takes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rec = |id: u16| RecordingId(0x100 + u128::from(id));
        let take = |id: u16, channels: usize, frames: usize, file: &str, path: Option<_>| {
            let audio = if path.is_some() {
                Vec::new()
            } else {
                (0..frames * channels).map(|k| k as f32 / 800.0).collect()
            };
            TakeFile {
                prov: None,
                id,
                rec: rec(id),
                track: 0,
                group: 1,
                pass: id,
                bpm: 120.0,
                anchor: 0.0,
                frames,
                channels,
                file: file.to_string(),
                path,
                audio,
                varied: false,
                stretched: None,
            }
        };
        let region = |start, end, take| Region {
            start,
            end,
            take,
            src: 0,
            phase: 0.0,
            gain: 1.0,
            fade_in: 0,
            fade_out: 0,
            into: 0,
            left: 0,
            bpm: 0.0,
            follow: Default::default(),
            keep_pitch: false,
            slip: 0.0,
            reverse: false,
        };
        // Take 0 was recorded to its file, which holds all of it: copied
        // whole. Take 1 has no file: written from its samples, named for
        // its id. Take 2 shares take 0's file (a project opened that kept
        // one file for both): one copy.
        let a: Vec<f32> = (0..400).map(|k| k as f32 / 400.0).collect();
        let vocal = mpfree_audiotracks::files::file_name("Vocal", rec(0));
        let recorded = dir.join(&vocal);
        std::fs::write(&recorded, wav(&a, 1, 44_100)).unwrap();
        let saved = Saved {
            rate: 44_100,
            tracks: vec![TrackFile {
                index: 0,
                id: 3,
                input: Input::Stereo,
                monitor: Monitor::In,
                from: String::new(),
                regions: vec![region(0, 960, 0), region(960, 1920, 1)],
            }],
            takes: vec![
                take(0, 1, 400, &vocal, Some(recorded.clone())),
                take(1, 2, 400, "", None),
                take(2, 1, 400, &vocal, Some(recorded.clone())),
            ],
        };
        let (text, files) = audio_part(saved);
        let named = format!("take_{}.wav", rec(1));
        assert_eq!(files.len(), 2, "{files:?}");
        assert_eq!(
            files[0],
            TakeAudio::Copy {
                file: vocal.clone(),
                from: recorded.clone()
            }
        );
        let TakeAudio::Write {
            file,
            audio,
            channels,
        } = &files[1]
        else {
            panic!("{:?}", files[1]);
        };
        assert_eq!((file, audio.len(), *channels), (&named, 800, 2));
        assert!(text.contains(&vocal) && text.contains(&named), "{text}");
        // The library knows them as takes, by name and in the part, so it
        // can move them to the Trash once no kept save names them.
        let in_part: Vec<&str> = mpfree_library::project::take_files(&text).collect();
        assert_eq!(in_part, [vocal.as_str(), named.as_str(), vocal.as_str()]);
        assert!(in_part
            .iter()
            .all(|f| mpfree_library::project::is_take_file(f)));
        // The project's samples/ as a save leaves it.
        std::fs::write(dir.join(&named), wav(audio, 2, 44_100)).unwrap();
        let find = |f: &str| {
            let p = dir.join(f);
            if p.exists() {
                Ok(p)
            } else {
                Err("not there".to_string())
            }
        };
        let (back, notes, left) = audio_open(&text, 44_100, false, find).unwrap();
        assert!(notes.is_empty() && left.is_empty(), "{notes:?}");
        assert_eq!(back.takes.len(), 3);
        assert_eq!(back.takes[0].audio, a);
        assert_eq!(back.takes[2].audio, a);
        assert_eq!(back.takes[1].channels, 2);
        assert_eq!(back.takes[1].audio.len(), 800);
        // Each keeps where its file is, for the next save to copy.
        assert_eq!(back.takes[0].path, Some(recorded.clone()));
        assert_eq!(back.takes[1].path, Some(dir.join(&named)));
        assert_eq!(back.tracks[0].input, Input::Stereo);
        assert_eq!(back.tracks[0].regions.len(), 2);
        let recs: Vec<u128> = back.takes.iter().map(|k| k.rec.0).collect();
        assert_eq!(recs, vec![0x100, 0x101, 0x102]);
        // Take 1's file gone: it is left out with its region, and said;
        // another rate is said too (not left out: the takes are there,
        // converted to the rate they play at).
        let (back, notes, left) = audio_open(&text, 48_000, false, |f| {
            if f == named {
                Err("gone".into())
            } else {
                find(f)
            }
        })
        .unwrap();
        assert_eq!(back.takes.len(), 2);
        assert_eq!(back.tracks[0].regions, vec![region(0, 960, 0)]);
        assert!(
            notes[0].contains("recorded at 44100 Hz") && notes[0].contains("converted to 48000 Hz"),
            "{notes:?}"
        );
        assert_eq!(back.rate, 48_000);
        // 400 frames at 44.1 kHz are 435 at 48 kHz.
        assert!(back.takes.iter().all(|k| k.frames == 435
            && k.audio.len() == 435
            && k.path.is_none()
            && k.file.is_empty()
            && k.rec == RecordingId::NONE));
        assert!(
            notes[1].starts_with("project: a take of audio 1 wasn't opened"),
            "{notes:?}"
        );
        assert_eq!(left, vec!["a take of audio 1".to_string()]);
        // A file that isn't the take's sound (another length) is refused.
        let short = dir.join("short.wav");
        std::fs::write(&short, wav(&a[..100], 1, 44_100)).unwrap();
        let (back, notes, _) = audio_open(&text, 44_100, false, |f| {
            if f == vocal {
                Ok(short.clone())
            } else {
                find(f)
            }
        })
        .unwrap();
        assert_eq!(back.takes.len(), 1);
        assert!(notes.iter().all(|n| n.contains("not this take's sound")));
        // Takes playing from their files: no sound is read, each file is
        // checked by its header, and one of another length is refused.
        let (back, notes, left) = audio_open(&text, 44_100, true, find).unwrap();
        assert!(notes.is_empty() && left.is_empty(), "{notes:?}");
        assert_eq!(back.takes.len(), 3);
        assert!(back
            .takes
            .iter()
            .all(|k| k.audio.is_empty() && k.path.is_some()));
        let (back, notes, _) = audio_open(&text, 44_100, true, |f| {
            if f == vocal {
                Ok(short.clone())
            } else {
                find(f)
            }
        })
        .unwrap();
        assert_eq!(back.takes.len(), 1);
        assert!(notes.iter().all(|n| n.contains("frames")), "{notes:?}");
        // At another rate their sound is read and converted, with no file
        // holding it: the host writes each to a file of its own.
        let (back, notes, left) = audio_open(&text, 48_000, true, find).unwrap();
        assert_eq!((notes.len(), left.len()), (1, 0), "{notes:?}");
        assert_eq!(back.takes.len(), 3);
        assert!(back
            .takes
            .iter()
            .all(|k| k.frames == 435 && k.audio.len() == 435 * k.channels && k.path.is_none()));
        assert!(audio_open("nope", 44_100, false, find).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_synth_part_reads_back() {
        let synth = crate::synth::Synth::new(44_100);
        let mut opts = mpfree_store::Settings::default();
        opts.set_str("engine", "fm");
        let sounds = synth.sounds();
        let text = synth_text(&opts, &sounds);
        let (o, s) = synth_parse(&text).unwrap();
        assert_eq!(o.get_str("engine"), Some("fm"));
        assert_eq!(s, sounds);
        let mut other = crate::synth::Synth::new(44_100);
        assert!(other.set_sounds(&s).is_empty());
        assert_eq!(other.sounds(), sounds);
        assert!(synth_parse("nope").is_err());
    }

    /// A project from before the Wavetable synth went into Poly: where the
    /// pads played it, its sound comes back as Poly's (and the pads play
    /// Poly); otherwise Poly keeps its own.
    #[test]
    fn the_pads_wavetable_sound_comes_back_on_poly() {
        use mpfree_synth::wavetable::params as wp;
        let synth = crate::synth::Synth::new(44_100);
        let mut wt = mpfree_synth::Wavetable::new(44_100);
        wt.set_param(wp::POSITION, 55.0);
        let wt_text =
            mpfree_node::preset::Preset::capture(&wt, "Old Pad", &[]).to_text(wt.params());
        let mut opts = mpfree_store::Settings::default();
        opts.set_str("engine", "Wavetable");
        let sounds = synth.sounds();
        let text = format!("{}[sound Wavetable]\n{wt_text}", synth_text(&opts, &sounds));
        let (o, s) = synth_parse(&text).unwrap();
        let poly: Vec<&String> = s
            .iter()
            .filter(|(e, _)| *e == Engine::Poly)
            .map(|(_, t)| t)
            .collect();
        assert_eq!(poly, [&wt_text], "the Wavetable sound is Poly's");
        let mut other = crate::synth::Synth::new(44_100);
        assert!(other.set_sounds(&s).is_empty());
        let mut want = crate::synth::Synth::new(44_100);
        let _ = want.set_sounds(&[(
            Engine::Poly,
            crate::synth::poly_text(&wt_text).unwrap().into_owned(),
        )]);
        assert_eq!(other.sounds(), want.sounds());
        assert_eq!(o.get_str("engine"), Some("Wavetable"));
        // Played elsewhere, Poly keeps its own.
        opts.set_str("engine", "fm");
        let text = format!("{}[sound Wavetable]\n{wt_text}", synth_text(&opts, &sounds));
        let (_, s) = synth_parse(&text).unwrap();
        assert_eq!(s, sounds);
    }
}
