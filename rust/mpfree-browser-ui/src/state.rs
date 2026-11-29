//! The browser's logic: where it is, what it lists, what is selected, what
//! a tap, the dial or a button does. No drawing here: [`Browser::screen`]
//! gives the widget what to show, and the widget's touches come back as
//! [`Input`]s. Every file operation goes to the library's worker thread
//! (or runs at once, for previews and tests), so nothing here blocks.

use mpfree_library::audio::duration;
use mpfree_library::worker::Lane;
use mpfree_library::{
    valid_name, AudioFormat, AudioInfo, Done, Entry, Job, Kind, Library, Loc, Meta, NewSample,
    Outcome, Place, PresetSave, Snapshot, TrashItem, Version, Worker,
};
use std::path::PathBuf;

use crate::export::{ExportChoice, ExportInput, ExportPanel, ExportPhase, ExportSetup};
use crate::plugins::{PluginInput, PluginsScreen};
use crate::sets::{SetInput, SetsScreen};
use mpfree_library::{Found, Set};

#[path = "set_place.rs"]
mod set_place;
pub use set_place::SET_NAME_MAX;
use set_place::{SetKey, SetsPlace};

/// The rows of the places column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Place(Place),
    Recent,
    Favourites,
    /// The kits made from the owner's own backup (kits.bin): read only.
    Factory,
    /// MPC plugins: the Open MPC catalog, the ones installed and the zips
    /// on the stick (`crate::plugins`; the app fills it).
    Plugins,
}

/// The SD card place's state, which the app gives ([`Browser::set_card`]):
/// the card opens read only when the place is first shown
/// ([`BrowseAction::OpenCard`]) and closes with the browser.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CardState {
    /// Not asked for since the browser opened.
    #[default]
    Closed,
    /// Asked for: the MPC is opening it (a few seconds, a minute at most).
    Opening,
    /// Open, read only. `about` is what it is ("exFAT, 63.9 GB"); `dirty`,
    /// that it wasn't safely removed last time; `unclean`, why it is read
    /// only on a stick that saves to cards, when Check card and Repair the
    /// card can mend it (the SD card plan's screen 8a).
    Open {
        about: String,
        dirty: bool,
        unclean: Option<Unclean>,
    },
    /// Not opened, and why, in the musician's words.
    NotOpened(String),
    /// Eject card was pressed (the SD card plan's B2c): it is being
    /// closed, for taking out.
    Ejecting,
    /// Ejected: it can be taken out. It stays so (never opened again by
    /// showing the place) until Use the card again. `takes`: a take that
    /// was recording on it carried on on the stick, its first part left on
    /// the card, to be joined when the same card is back.
    Ejected { takes: bool },
    /// Check card was pressed (screen 8a): the card is closed and read
    /// through by the MPC's check, which changes nothing, then opened
    /// again ([`Browser::card_checked`] says what it found).
    Checking,
    /// Repair the card was chosen (screen 8c): the MPC's repair runs, then
    /// the card opens for saving, or read only ([`Browser::card_repaired`]).
    Repairing,
}

/// Why an SD card is open read only when Check card can help (the SD card
/// plan's screen 8a): the MPC saves to a card only once it checks clean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unclean {
    /// It wasn't put away cleanly last time (its "in use" mark is set: the
    /// power went, it came out while open, or Akai's system had it), or it
    /// says a disk error was seen.
    Marked,
    /// Its check found problems.
    Problems,
    /// The MPC couldn't read or write part of it while it was open (the SD
    /// card plan's B4b, screen 8d).
    Errors,
}

/// What Check card found, for screen 8b's sheet ([`Browser::card_checked`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardCheck {
    /// Its folders and files: problems found (a repair would mend them).
    pub problems: bool,
    /// The check couldn't finish: no sheet, and no Repair.
    pub unfinished: bool,
    /// The files it counted, when it said.
    pub files: Option<u64>,
    /// Its "not put away cleanly" mark is set.
    pub marked: bool,
    /// It says a disk error was seen.
    pub diskerror: bool,
    /// The sheet's wheel pick: Repair… (the right-hand button, as drawn).
    pub on_repair: bool,
}

impl CardCheck {
    /// Nothing to mend: the card opens for saving again.
    pub fn clean(&self) -> bool {
        !self.problems && !self.unfinished && !self.marked && !self.diskerror
    }
}

/// The places column, top to bottom. A gap is drawn before Recent and
/// before Trash.
pub const SOURCES: [Source; 13] = [
    Source::Place(Place::Projects),
    Source::Place(Place::Sets),
    Source::Place(Place::Samples),
    Source::Place(Place::Kits),
    Source::Place(Place::Instruments),
    Source::Place(Place::Patterns),
    Source::Place(Place::Recordings),
    Source::Plugins,
    Source::Recent,
    Source::Favourites,
    Source::Factory,
    Source::Place(Place::Card),
    Source::Place(Place::Trash),
];

/// Where the full browser opens: Samples.
pub const SAMPLES: usize = 2;

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Place(p) => p.label(),
            Source::Recent => "Recent",
            Source::Favourites => "Favourites",
            Source::Factory => "Factory",
            Source::Plugins => "Plugins",
        }
    }
}

/// A focused picker: the browser narrowed to one kind of thing, opened
/// from where that thing is used (Jay, 2026-11-11 23:16Z: BROWSE stays the
/// full file manager, and pickers open from the Synth page, the Sample page
/// or a pad, and Open project). Only Load (or Open), Audition, Favourite
/// and Cancel are offered; nothing is renamed, moved or deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// One engine's presets (its folder under Instruments, `"FM"`).
    /// Moving the selection tries each preset on the track
    /// ([`BrowseAction::TryPreset`]); Cancel puts the old sound back.
    Preset { engine: String },
    /// Sounds for the pad the picker was opened for: Load hands the file
    /// over with [`BrowseAction::LoadSample`].
    Sample,
    /// Projects. Opening one replaces the work in progress, so it asks
    /// first when that has changed since it was last saved.
    Project,
    /// The XY pad's layouts saved from another song (the XY pad's list's
    /// From the browser, layout spec 4o): Load hands the file over with
    /// [`BrowseAction::LoadPreset`], its `engine` [`XY_FOLDER`].
    XyLayout,
}

/// The XY layouts picker's line before any was saved.
pub const NO_XY_LAYOUTS: &str =
    "No XY layouts saved yet: Save to browser in Setup keeps one for other songs";

/// The folder under Instruments that Setup's Save to browser keeps the XY
/// pad's layouts in, one `.preset` file each, as an engine's presets are
/// kept (the app writes and reads the text).
pub const XY_FOLDER: &str = "XY pad";

/// Whether `loc` is in the XY pad's folder under Instruments.
pub fn in_xy_folder(loc: &Loc) -> bool {
    loc.place == Place::Instruments && loc.names().first().is_some_and(|n| n == XY_FOLDER)
}

impl Pick {
    /// The places it offers, top to bottom (indices into [`SOURCES`]). A
    /// preset picker has the engine's own presets first (Factory), then the
    /// musician's (Yours: the engine's folder under Instruments).
    pub fn sources(&self) -> Vec<usize> {
        let places: &[Place] = match self {
            Pick::Preset { .. } => {
                let at = |s: Source| SOURCES.iter().position(|x| *x == s).expect("a place");
                return vec![
                    at(Source::Factory),
                    at(Source::Place(Place::Instruments)),
                    at(Source::Recent),
                    at(Source::Favourites),
                ];
            }
            Pick::Sample => &[Place::Samples, Place::Recordings, Place::Card],
            Pick::Project => &[Place::Projects],
            Pick::XyLayout => &[Place::Instruments],
        };
        SOURCES
            .iter()
            .enumerate()
            .filter(|(_, s)| match s {
                Source::Place(p) => places.contains(p),
                Source::Recent | Source::Favourites => true,
                Source::Factory | Source::Plugins => false,
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The folder it opens on and never goes above.
    pub fn root(&self) -> Loc {
        match self {
            Pick::Preset { engine } => Loc::top(Place::Instruments)
                .join(engine)
                .unwrap_or_else(|_| Loc::top(Place::Instruments)),
            Pick::Sample => Loc::top(Place::Samples),
            Pick::Project => Loc::top(Place::Projects),
            Pick::XyLayout => Loc::top(Place::Instruments)
                .join(XY_FOLDER)
                .unwrap_or_else(|_| Loc::top(Place::Instruments)),
        }
    }

    /// The title over its places.
    pub fn title(&self) -> String {
        match self {
            Pick::Preset { engine } if !engine.is_empty() => format!("{engine} presets"),
            Pick::Preset { .. } => "Presets".into(),
            Pick::Sample => "Load a sound".into(),
            Pick::Project => "Open a project".into(),
            Pick::XyLayout => "XY layouts".into(),
        }
    }

    /// Whether a row belongs in it.
    fn shows(&self, r: &Row) -> bool {
        if let (Pick::Preset { .. }, None, Some(_)) = (self, &r.loc, r.factory) {
            // One of the engine's own presets (the Factory place).
            return r.kind == Kind::Preset;
        }
        let Some(loc) = &r.loc else { return false };
        match self {
            Pick::Preset { engine } => {
                matches!(r.kind, Kind::Folder | Kind::Preset)
                    && loc.place == Place::Instruments
                    && (engine.is_empty() || preset_engine(loc) == *engine)
                    // The XY pad's layouts are not a synth's.
                    && !in_xy_folder(loc)
            }
            Pick::Sample => {
                matches!(r.kind, Kind::Folder | Kind::Audio(_))
                    && matches!(loc.place, Place::Samples | Place::Recordings | Place::Card)
            }
            Pick::Project => r.kind == Kind::Project,
            Pick::XyLayout => matches!(r.kind, Kind::Folder | Kind::Preset) && in_xy_folder(loc),
        }
    }

    fn allows(&self, b: Button) -> bool {
        matches!(
            b,
            Button::Load | Button::Open | Button::Audition | Button::Favourite | Button::Cancel
        ) || (matches!(b, Button::SavePreset | Button::NewTrackSound)
            && matches!(self, Pick::Preset { .. }))
    }

    /// A place's name in it: a preset picker calls the engine's folder
    /// under Instruments "Yours".
    pub fn place_label(&self, s: Source) -> &'static str {
        match (self, s) {
            (Pick::Preset { .. }, Source::Place(Place::Instruments)) => "Yours",
            _ => s.label(),
        }
    }
}

/// The sound a preset picker opens over, from the app: the side list's
/// preset, or one of the musician's, and whether its knobs have turned
/// since it was loaded. Cancel puts it back as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresetNow {
    pub name: String,
    /// Its index among the engine's own presets, if it is one of them.
    pub factory: Option<usize>,
    pub changed: bool,
}

impl PresetNow {
    /// "Reed Bite", "Reed Bite (edited)".
    pub fn label(&self) -> String {
        if self.changed {
            format!("{} (edited)", self.name)
        } else {
            self.name.clone()
        }
    }
}

/// What the list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Audio,
    Projects,
    Kits,
}

pub const FILTERS: [Filter; 4] = [Filter::All, Filter::Audio, Filter::Projects, Filter::Kits];

impl Filter {
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Audio => "Audio",
            Filter::Projects => "Projects",
            Filter::Kits => "Kits",
        }
    }

    fn shows(self, k: Kind) -> bool {
        match self {
            Filter::All => true,
            Filter::Audio => matches!(k, Kind::Folder | Kind::Audio(_)),
            Filter::Projects => matches!(k, Kind::Folder | Kind::Project),
            Filter::Kits => matches!(k, Kind::Folder | Kind::Kit),
        }
    }
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub kind: Kind,
    /// Right-hand text: a length, a size, where it came from.
    pub detail: String,
    pub favourite: bool,
    /// Where it is (None for a factory kit).
    pub loc: Option<Loc>,
    /// For a row in the Trash.
    pub trash_id: Option<String>,
    /// For a factory kit: its index in kits.bin.
    pub factory: Option<usize>,
    /// For an earlier save of a project (`loc` is the project): its id.
    pub version: Option<String>,
    /// When it last changed, seconds since 1970 (UTC), 0 if unknown.
    pub modified: u64,
}

/// The buttons under the selected item, and the list's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Load,
    LoadToPad,
    Open,
    Audition,
    Favourite,
    Rename,
    Copy,
    Cut,
    Paste,
    NewFolder,
    Delete,
    Restore,
    EmptyTrash,
    /// Closes a picker without loading.
    Cancel,
    /// A project's earlier saves, to open one.
    Versions,
    /// Saves the work as the current project (the first time, as a new
    /// one named for the time): the same as SHIFT + BROWSE.
    Save,
    /// Saves the work under a name typed on the keyboard.
    SaveAs,
    /// Starts a new, empty project (asks first over unsaved work).
    NewProject,
    /// Opens the Export panel: the song to WAV files and a MIDI file.
    Export,
    /// Saves the kit the pads play as a kit folder here (Kits place).
    SaveKit,
    /// A preset picker's: names the sound the synth has now and saves it
    /// among the musician's presets for the engine (Yours).
    SavePreset,
    /// A kit: a new track (as + Track adds one, armed) that plays it, in
    /// an empty kit of its own.
    NewTrack,
    /// A preset picker's: a new track (as + Track adds one, armed) with
    /// its own synth playing the preset picked (New instrument track).
    NewTrackSound,
    /// A MIDI file: a phrase of your own for the arp from its first track
    /// with notes, on the Make a phrase sheet (the app's, step 3 of the
    /// phrases).
    MakePhrase,
    /// The SD card place's, while the card is open: close it for taking
    /// out ([`BrowseAction::EjectCard`]).
    EjectCard,
    /// The SD card place's, once ejected: open it again.
    UseCardAgain,
    /// The SD card place's, while the card is open read only for something
    /// a repair can mend (the SD card plan's screen 8a): the MPC reads the
    /// whole card and changes nothing ([`BrowseAction::CheckCard`]).
    CheckCard,
    /// A project on the SD card: a copy of it, whole, into the stick's
    /// Projects (the SD card plan's screen 5a).
    CopyToStick,
}

impl Button {
    pub fn label(self) -> &'static str {
        match self {
            Button::Load => "Load",
            Button::LoadToPad => "Load to pad",
            Button::Open => "Open",
            Button::Audition => "Audition",
            Button::Favourite => "Favourite",
            Button::Rename => "Rename",
            Button::Copy => "Copy",
            Button::Cut => "Cut",
            Button::Paste => "Paste",
            Button::NewFolder => "New folder",
            Button::Delete => "Delete",
            Button::Restore => "Put back",
            Button::EmptyTrash => "Empty Trash",
            Button::Cancel => "Cancel",
            Button::Versions => "Earlier saves",
            Button::Save => "Save",
            Button::SaveAs => "Save as",
            Button::NewProject => "New project",
            Button::Export => "Export",
            Button::SaveKit => "Save kit",
            Button::SavePreset => "Save preset",
            Button::NewTrack => "New track with this kit",
            Button::NewTrackSound => "New track",
            Button::MakePhrase => "Make a phrase",
            Button::EjectCard => "Eject card",
            Button::UseCardAgain => "Use the card again",
            Button::CheckCard => "Check card",
            Button::CopyToStick => "Copy to the stick",
        }
    }
}

/// A key of the on-screen keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Space,
    Backspace,
    Shift,
    Cancel,
    Done,
}

/// What the widget's touches meant.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Source(usize),
    /// A tap on a row: opens a folder; selects anything else, or opens or
    /// loads it if it was selected.
    Row(usize),
    /// A tap on a row's star: makes it a favourite, or not.
    Star(usize),
    /// The list dragged by this many rows (positive: further down).
    Scroll(i32),
    Back,
    Filter(Filter),
    Button(Button),
    Key(Key),
    ConfirmYes,
    ConfirmNo,
    /// The Search chip: type a name to look for in the whole library.
    Search,
    /// The order chip: by name or newest first.
    Sort,
    /// A touch on the Export panel.
    Export(ExportInput),
    /// A touch in the Plugins place.
    Plugins(PluginInput),
    /// A touch in the Sets place.
    Sets(SetInput),
    /// A finger on pad `pad` (0 to 15) of the pad map's bank shown,
    /// pressed (`down`) or lifted.
    MapPad {
        pad: usize,
        down: bool,
    },
    /// The pad map's arrows: the bank before (-1) or after (1).
    MapBank(i32),
    /// Save as's Save to: the SD card (true) or the USB stick picked.
    SaveTo(bool),
}

/// The order of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// Folders first, then natural name order (what the library gives).
    Name,
    /// Folders first, then the newest change first.
    Newest,
}

impl Sort {
    pub fn label(self) -> &'static str {
        match self {
            Sort::Name => "A to Z",
            Sort::Newest => "Newest",
        }
    }
}

/// Seconds since 1970 (UTC) now, for a name made from the time.
fn now_utc() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Where a preset for a new track comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum PresetFrom {
    /// One of the engine's own, by its place in the picker's Factory list.
    Factory(usize),
    /// One of the musician's, by its file.
    File(PathBuf),
}

/// What the app must do (the browser does everything else itself).
#[derive(Clone, Debug, PartialEq)]
pub enum BrowseAction {
    /// Give this sound to the sampler (it decodes the file).
    LoadSample {
        loc: Loc,
        path: PathBuf,
    },
    /// The same, then the next pad hit takes it (the sampler's
    /// hit-to-assign).
    LoadToPad {
        loc: Loc,
        path: PathBuf,
    },
    /// A kit from the library: `path` is its folder, holding `kit.txt`
    /// (`mpfree_library::kit`) and its sounds. The app puts it in place of
    /// the kit the pads play, or in an empty kit of its own for the armed
    /// track when other tracks play that kit.
    LoadKit {
        loc: Loc,
        path: PathBuf,
    },
    /// New track, in a preset picker (New instrument track, the instrument
    /// redesign's step 4c): the app adds a track, as "+ Track" does, and
    /// once it is there and armed gives it a synth of its own, `engine`
    /// (the picker's folder: `Poly`, `FM` ...), playing this preset
    /// (`name`, from `from`). The track the picker tried presets on has its
    /// sound back first ([`BrowseAction::RevertPreset`]).
    NewTrackWithPreset {
        engine: String,
        name: String,
        from: PresetFrom,
    },
    /// New track with this kit: the app adds a track, as + Track does,
    /// and once it is there and armed loads this kit (`path`, as for
    /// [`BrowseAction::LoadKit`]) into an empty kit for it alone.
    NewTrackWithKit {
        loc: Loc,
        path: PathBuf,
    },
    /// Save kit was pressed: call [`Browser::save_kit`] with the kit the
    /// pads play (its name, its `kit.txt` text and its sounds).
    SaveKitRequested,
    /// Something for the log only (a slow listing, with how long it took).
    Note(String),
    /// A MIDI file from the library or a stick: the app reads it in a
    /// thread of its own and puts its tracks on the armed track and the
    /// tracks after it as clips (`midi_file.rs`).
    LoadMidi {
        loc: Loc,
        path: PathBuf,
    },
    /// A MIDI file's Make a phrase: the app reads it in a thread of its
    /// own and opens the Make a phrase sheet on its first track with notes.
    MakePhrase {
        loc: Loc,
        path: PathBuf,
    },
    /// An instrument preset from the library, for the synth thread's
    /// `mpfree-instruments` to read. `engine` is the folder under
    /// Instruments it is in (`FM`, `Poly` ...), empty if none.
    LoadPreset {
        loc: Loc,
        path: PathBuf,
        engine: String,
    },
    /// The preset picker moved to this preset: put it on the track to be
    /// played, keeping what was there to go back to.
    TryPreset {
        loc: Loc,
        path: PathBuf,
        engine: String,
    },
    /// The preset picker was cancelled after trying presets: put back the
    /// sound the track had when it opened.
    RevertPreset,
    /// The preset picker moved to one of the engine's own presets (the
    /// Factory place), `index` as the Synth tab lists them: try it, as
    /// [`BrowseAction::TryPreset`].
    TryFactoryPreset {
        engine: String,
        index: usize,
    },
    /// Load on one of the engine's own presets: the side list's preset
    /// `index`, as a tap on it there loads it.
    LoadFactoryPreset {
        engine: String,
        index: usize,
    },
    /// Save preset was named: call [`Browser::save_preset`] with the
    /// synth's sound now as preset text for `engine`.
    SavePresetRequested {
        engine: String,
        name: String,
    },
    /// A preset was saved among the musician's (`name` without its
    /// `.preset`): the sound the synth has is that preset now.
    PresetSaved {
        loc: Loc,
        engine: String,
        name: String,
    },
    /// One of the XY pad's layouts was saved ([`Browser::save_xy_layout`]),
    /// `name` without its `.preset`.
    XyLayoutSaved {
        loc: Loc,
        name: String,
    },
    /// It wasn't: the line saying why.
    XyLayoutNotSaved(String),
    /// A picker closed (`loaded`: by loading or opening something, else
    /// by Cancel). The app hides the overlay.
    PickerClosed {
        loaded: bool,
    },
    /// A kit from kits.bin, by index; `to_pad` for Load to pad.
    LoadFactoryKit {
        index: usize,
        to_pad: bool,
    },
    /// Play this file once through the preview path, at the preview level.
    Audition {
        path: PathBuf,
    },
    StopAudition,
    /// A project was read: give each engine its part. `what_reads`: the
    /// musician chose Open what reads, so what the open leaves out goes
    /// in the list ([`Browser::left_out`]) rather than stopping it
    /// (docs/dev/design/project-safety.md).
    ProjectOpened {
        loc: Loc,
        snap: Snapshot,
        what_reads: bool,
    },
    /// A project was saved where it says.
    ProjectSaved {
        loc: Loc,
    },
    /// The unsaved work was autosaved, into autosave's project here.
    Autosaved {
        loc: Loc,
    },
    /// Save (or Save as, once given a name) was pressed: call
    /// [`Browser::save`] with the engines' parts now.
    SaveRequested,
    /// New project was pressed (and, over unsaved work, agreed to): the
    /// app puts every engine back to a fresh, empty project. The browser
    /// has already forgotten the project it had ([`Browser::new_project`]).
    NewProject,
    /// Recent and Favourites changed: save this text as the "browser"
    /// owner's file in the store ([`Browser::lists_text`]).
    SaveLists(String),
    /// [`Browser::open_last`]'s project couldn't be opened (why); the
    /// work in progress stays as it was.
    LastNotOpened(String),
    /// Export was pressed: call [`Browser::open_export`] with what the
    /// panel needs to know about the song.
    ExportAsked,
    /// Start was pressed on the Export panel: make the plan and start the
    /// pass; say how far it has got with [`Browser::export_running`] and
    /// how it ended with [`Browser::export_over`].
    ExportStart(ExportChoice),
    /// Cancel was pressed while the export runs.
    ExportCancel,
    /// The Plugins place's touches, dial and buttons, for the app, which
    /// answers with [`Browser::set_plugins`].
    Plugins(PluginInput),
    /// Play set on a set's card: open its first song and show the Show
    /// view in Perform (live shows B1).
    PlaySet {
        loc: Loc,
        set: Set,
    },
    /// Start soundcheck on the set (live shows B2b): every song, or only
    /// song `only` (and its change into the next), Muted or out loud. The
    /// app saves a song open with changes first, and answers with
    /// [`Browser::set_soundcheck`], [`Browser::soundchecked`] and
    /// [`Browser::soundcheck_over`].
    Soundcheck {
        loc: Loc,
        set: Set,
        only: Option<usize>,
        muted: bool,
    },
    /// Stop soundcheck: what it measured so far is kept.
    StopSoundcheck,
    /// Soundcheck goes on to the next song.
    SkipSoundcheckSong,
    /// The set's song asked for with [`Browser::open_set_song`] read whole
    /// and checked: the [`BrowseAction::ProjectOpened`] right after this is
    /// that song's. Open it without asking anything (nothing asks on
    /// stage); if it can't open whole, it fails.
    SetSongOpened {
        loc: Loc,
    },
    /// The set's song asked for with [`Browser::open_set_song`] couldn't
    /// open: why, in a few words. Nothing changed.
    SetSongFailed {
        song: String,
        why: String,
    },
    /// The recovery copy asked for with [`Browser::on_stage_copy_with`] is
    /// saved, here.
    OnStageCopied {
        loc: Loc,
    },
    /// The recovery copy couldn't be saved: why.
    OnStageFailed {
        why: String,
    },
    /// The set the Show view plays ([`Browser::set_playing`]) changed: a
    /// check landed, a song's changes on stage were marked, or the Set
    /// editor changed it. The set as it is now.
    SetChanged {
        loc: Loc,
        set: Set,
    },
    /// The SD card place was shown with the card not open (or a tap on it
    /// again after it couldn't be): open the card read only, and answer
    /// with [`Browser::set_card`] (and the library's
    /// [`Library::set_card`]). The app closes it when the browser closes.
    OpenCard,
    /// Eject card (the SD card plan's B2c): the app says what still uses
    /// the card, moves recording to the stick and closes the card for
    /// taking out, answering with [`CardState::Ejecting`], then
    /// [`CardState::Ejected`] (or the card open again, and why not).
    EjectCard,
    /// Check card (the SD card plan's screen 8a): the app lets go of the
    /// card and has the MPC check it, answering with
    /// [`CardState::Checking`], then [`Browser::card_checked`] and the card
    /// open again.
    CheckCard,
    /// Repair the card, chosen on screen 8c's sheet (never otherwise): the
    /// app lets go of the card and has the MPC repair it, answering with
    /// [`CardState::Repairing`], then [`Browser::card_repaired`] and the
    /// card open again.
    RepairCard,
    /// A finger on the pad map (the Selected column's pads): kit pad `pad`
    /// (0 is A1) pressed or lifted. The app picks it, as a hit on the
    /// MPC's pad does, so Load names it, and plays what is on it while the
    /// finger is down.
    PadPress {
        pad: usize,
        down: bool,
    },
}

/// What waits for a yes.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    Delete(Loc),
    /// Delete this, in the SD card's MPFree folder, for good: the card has
    /// no Trash (the SD card plan's screen 3c).
    DeleteForGood(Loc),
    EmptyTrash,
    /// Open this project over unsaved changes.
    Open(Loc),
    /// Play this set over unsaved changes (its first song opens).
    PlaySet(Loc, Box<Set>),
    /// Open this earlier save of a project over unsaved changes.
    OpenVersion(Loc, String),
    /// Start a new, empty project over unsaved changes.
    NewProject,
    /// Save a preset over one of the musician's of the same name (the old
    /// one goes to the Trash).
    ReplacePreset {
        engine: String,
        name: String,
        text: String,
    },
    /// Open a project that can't open whole with what reads (live shows
    /// A1): a file it names is missing or damaged, or something of it
    /// can't be made here.
    OpenWhatReads(Box<OpenAsk>),
    /// Save a project that is on the SD card while the card is out or
    /// read only (the SD card plan's screen 4b): on the USB stick instead,
    /// the card's copy as it was. The save waits in
    /// [`Browser::card_out_save`].
    SaveCardOut(CardOutAsk),
    /// A project's last save didn't check, so the save before it opened
    /// (the SD card plan's screen 5b, [`mpfree_library::FellBack`]):
    /// Earlier saves lists them all, OK closes the sheet.
    OpenedEarlier(EarlierOpened),
    /// What Check card found (screen 8b): Repair… asks next
    /// ([`Confirm::RepairCard`]), Not now keeps the card read only.
    CardChecked(CardCheck),
    /// Repair the SD card? (screen 8c): what a repair can do to files
    /// anywhere on the card, then Cancel or Repair the card. The wheel
    /// starts on Cancel (`true`: on Repair the card).
    RepairCard(bool),
}

impl Confirm {
    /// A sheet whose two buttons the wheel picks between (screens 4b and
    /// 5b): whether the right-hand one is picked. None for the rest.
    pub fn pick(&self) -> Option<bool> {
        match self {
            Confirm::SaveCardOut(a) => Some(a.on_save),
            Confirm::OpenedEarlier(a) => Some(a.on_ok),
            Confirm::CardChecked(a) => Some(a.on_repair),
            Confirm::RepairCard(on) => Some(*on),
            _ => None,
        }
    }

    fn pick_mut(&mut self) -> Option<&mut bool> {
        match self {
            Confirm::SaveCardOut(a) => Some(&mut a.on_save),
            Confirm::OpenedEarlier(a) => Some(&mut a.on_ok),
            Confirm::CardChecked(a) => Some(&mut a.on_repair),
            Confirm::RepairCard(on) => Some(on),
            _ => None,
        }
    }
}

/// Screen 5b's sheet ([`Confirm::OpenedEarlier`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EarlierOpened {
    pub loc: Loc,
    /// When the last save, the one that didn't check, was made, as the
    /// sheet says it (None when its project.txt doesn't say).
    pub last: Option<String>,
    /// When the save that opened was made, as the sheet says it.
    pub saved: String,
    /// What opened is the stick's copy of the card project's last good
    /// save (B3c), not an earlier save on the card.
    pub from_stick: bool,
    /// The wheel's pick: OK (else Earlier saves).
    pub on_ok: bool,
}

/// Screen 4b's question ([`Confirm::SaveCardOut`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardOutAsk {
    /// The card is in but read only (else it is out).
    pub read_only: bool,
    /// Takes whose files are on the card, which a save on the stick can't
    /// copy while the card is out: they come in at a later save.
    pub on_card: usize,
    /// The wheel's pick: Save on the USB stick (else Cancel).
    pub on_save: bool,
}

/// A job a set being played waits on ([`Browser::send_tracked`]).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tracked {
    /// A set's song opening: its name in the set.
    SetSong(String),
    OnStageCopy,
}

/// A project waiting for Open what reads ([`Confirm::OpenWhatReads`]).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenAsk {
    pub loc: Loc,
    pub snap: Snapshot,
    /// What it would leave out, a few words each.
    pub left_out: Vec<String>,
    /// Its last save didn't check, so this is the save before it (screen
    /// 5b follows the open).
    pub fell_back: Option<mpfree_library::FellBack>,
}

/// Save as's Save to (the SD card plan's screen 4a): which drive the
/// project goes to, whole, and how much room each has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SaveTo {
    /// The SD card is picked (its MPFree / Projects); else the USB stick.
    pub card: bool,
    /// Bytes free on each, once the worker has looked ([`Job::Rooms`]).
    pub rooms: mpfree_library::Rooms,
}

/// What the keyboard is typing.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    Rename(Loc),
    NewFolder(Loc),
    /// A name for the project being saved, and where it goes: the drive
    /// picked when the SD card is open for saving (Save to, the SD card
    /// plan's screen 4a), else None (the USB stick, as before).
    SaveAs(Option<SaveTo>),
    /// Text to look for.
    Search,
    /// Text to look for among the plugins.
    PluginSearch,
    /// A name for the synth's sound, saved as a preset of the engine's.
    SavePreset(String),
    /// A name for a new set.
    NewSet,
    /// A new name for this set.
    RenameSet(Loc),
    /// The notes of the song picked in the set being edited.
    SetNotes,
}

impl Purpose {
    /// The most characters it takes.
    fn max_len(&self) -> usize {
        match self {
            Purpose::NewSet | Purpose::RenameSet(_) => SET_NAME_MAX,
            Purpose::SetNotes => mpfree_library::sets::MAX_NOTES,
            _ => mpfree_library::name::MAX_NAME,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    None,
    Confirm {
        what: Confirm,
        text: String,
    },
    Keyboard {
        purpose: Purpose,
        title: String,
        text: String,
        shift: bool,
    },
}

/// What the right-hand panel shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub title: String,
    /// "WAV audio", "Project", "Folder" ...
    pub kind: String,
    /// Label and value lines.
    pub lines: Vec<(String, String)>,
    /// A quick waveform: (min, max) per column.
    pub overview: Option<Vec<(f32, f32)>>,
    pub buttons: Vec<Button>,
    /// Those of `buttons` shown faint: a tap only says why it does
    /// nothing here (elsewhere on an SD card open for saving, Rename, Cut
    /// and Delete: the SD card plan's screen 3b).
    pub off: Vec<Button>,
    /// Words under the lines, wrapped (empty: none): the SD card's, while
    /// it is read only for something Check card can help with (screen 8a).
    pub note: String,
}

/// The kit on the pads, for the Selected column's pad map (the Play, Pads
/// and Sequencer redesign's board 8): each pad's sound and the pad
/// picked. The app gives it before each step ([`Browser::set_pad_map`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadMap {
    /// Whose kit it is, for the map's heading ("Drums' kit").
    pub kit: String,
    /// Each pad's sound's name, A1 first, 16 a bank (None: empty).
    pub pads: Vec<Option<String>>,
    /// The pad picked (0 is A1): Load puts a sound there.
    pub picked: usize,
}

/// A bank of the pad map, as the Selected column shows it under a sound.
#[derive(Clone, Debug, PartialEq)]
pub struct MapShown {
    /// "Drums' kit · bank B · tap a pad".
    pub title: String,
    /// The bank shown (0 is A) and how many the kit has.
    pub bank: usize,
    pub banks: usize,
    /// Its 16 pads, pad 1 (bottom left) first.
    pub cells: Vec<MapCell>,
}

/// A pad on the pad map.
#[derive(Clone, Debug, PartialEq)]
pub struct MapCell {
    /// "B13".
    pub label: String,
    /// Its sound, or None for an empty pad.
    pub name: Option<String>,
    /// The pad picked.
    pub picked: bool,
}

/// Everything the widget draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub source: usize,
    /// `"Samples / Drums"`.
    pub path: String,
    /// A few faint words at the right of the list's head where it has no
    /// buttons: elsewhere on an SD card open for saving, "look, load,
    /// copy" (the SD card plan's screen 3b).
    pub path_note: Option<String>,
    /// A faint line at the foot of the list, above the filters: in
    /// Projects while the SD card is open, where its projects are (the SD
    /// card plan's screen 5a).
    pub list_note: Option<String>,
    pub can_go_back: bool,
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    /// The first row shown.
    pub top: usize,
    pub filter: Filter,
    pub detail: Detail,
    /// The list's own buttons (New folder, Paste, Empty Trash).
    pub list_buttons: Vec<Button>,
    pub audition: bool,
    /// A line under the list: what just happened, or an error.
    pub status: Option<(String, bool)>,
    pub busy: bool,
    pub modal: Modal,
    /// `"Copied: Kick.wav"` while something is on the clipboard.
    pub clipboard: Option<String>,
    /// The places column's title ("Library", or a picker's).
    pub title: String,
    /// The places shown, top to bottom (indices into [`SOURCES`]).
    pub sources: Vec<usize>,
    /// The filter chips shown (none in a picker).
    pub filters: Vec<Filter>,
    /// The picker this is, if it is one.
    pub pick: Option<Pick>,
    /// The list's order.
    pub sort: Sort,
    /// The Export panel, over everything, while it is open (hidden while
    /// a picker is open).
    pub export: Option<ExportPanel>,
    /// The Plugins place, while it is the place shown.
    pub plugins: Option<PluginsScreen>,
    /// The Sets place, while it is the place shown.
    pub sets: Option<SetsScreen>,
    /// The track a kit's Load gives the kit to (the armed track's name,
    /// `"Drums"`), named on the button: Load on Drums.
    pub kit_on: Option<String>,
    /// The pad Load puts a sound on (`"A5"`, the pad picked), named on
    /// the button: Load on A5.
    pub load_on: Option<String>,
    /// The kit's pads under a sound selected, to pick and hear a pad
    /// (none in a picker, or with no kit on the pads).
    pub pad_map: Option<MapShown>,
    /// **New project** at the foot of the places column, whatever place
    /// shows (Jay's device round, 20 Nov: it was only in the Projects
    /// place's head, so the browser opened on Samples had none). Not in
    /// a picker or under the Export panel.
    pub new_project: bool,
    /// The SD card was ejected (B2c): its place says "out", and shows that
    /// it can be taken out with Use the card again.
    pub card_ejected: bool,
    /// Ejected with takes' first parts left on it: the place says the
    /// same card back joins them.
    pub card_takes_out: bool,
}

impl Screen {
    /// The name of place `i` (an index into [`SOURCES`]) as it shows: a
    /// preset picker calls the engine's folder "Yours".
    pub fn place_label(&self, i: usize) -> &'static str {
        let src = SOURCES[i];
        self.pick
            .as_ref()
            .map_or_else(|| src.label(), |p| p.place_label(src))
    }

    /// Nothing to show (before the browser has listed anything).
    pub fn empty() -> Screen {
        Screen {
            source: SAMPLES,
            path: String::new(),
            path_note: None,
            list_note: None,
            can_go_back: false,
            rows: Vec::new(),
            selected: None,
            top: 0,
            filter: Filter::All,
            detail: Detail::default(),
            list_buttons: Vec::new(),
            audition: true,
            status: None,
            busy: false,
            modal: Modal::None,
            clipboard: None,
            title: "Library".into(),
            sources: (0..SOURCES.len()).collect(),
            filters: FILTERS.to_vec(),
            pick: None,
            sort: Sort::Name,
            export: None,
            plugins: None,
            sets: None,
            kit_on: None,
            load_on: None,
            pad_map: None,
            new_project: false,
            card_ejected: false,
            card_takes_out: false,
        }
    }
}

/// A quick waveform: (min, max) per column.
pub type Overview = Vec<(f32, f32)>;

/// How many rows Recent keeps.
pub const RECENT: usize = 20;
/// Earlier saves kept per project.
pub const KEEP_VERSIONS: usize = mpfree_library::project::KEEP_VERSIONS;
/// A listing that took longer than this on the worker is said in the log.
const SLOW_MS: u64 = 1500;
/// Overview columns asked of the worker.
pub const OVERVIEW_COLUMNS: usize = 360;
/// The most search results shown.
pub const MAX_FOUND: usize = 200;

/// The drive words in Projects' where column for a project on the SD card
/// (the SD card plan's screen 5a); the view draws the card's mark beside
/// them.
pub const ON_CARD: &str = "SD card";

/// What the list holds besides a place's folder.
/// What an open of a project changed here, as it was before
/// ([`Browser::open_refused`] puts it back).
#[derive(Clone, Debug, PartialEq)]
struct BeforeOpen {
    project: Option<Loc>,
    last: Option<Loc>,
    created: u64,
    unsaved: bool,
    recovering: bool,
    recent: Vec<Loc>,
    left_out: Vec<String>,
    /// The open was Prefs > At start's (no one is there to ask).
    at_start: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Mode {
    /// The folder (or Recent, Favourites, Factory, Trash).
    Folder,
    /// A project's earlier saves, newest first.
    Versions(Loc, Vec<Version>),
    /// A search: the text, and what it found.
    Found(String, Vec<(Loc, Entry)>),
}

enum Exec {
    /// Runs each job at once (previews, tests).
    Inline(Library),
    Thread(Worker, Library),
}

enum Clip {
    Copy(Loc),
    Cut(Loc),
}

/// The browser.
pub struct Browser {
    exec: Exec,
    source: usize,
    folder: Loc,
    entries: Vec<Entry>,
    /// The SD card's projects, listed in Projects beside the stick's
    /// while the card is open (the SD card plan's screen 5a).
    card_projects: Vec<Entry>,
    /// A save of a project on the SD card, held while screen 4b asks
    /// whether to save it on the stick: the project, the snapshot and
    /// its sounds.
    card_out_save: Option<(Loc, Snapshot, Vec<NewSample>)>,
    trash: Vec<TrashItem>,
    factory: Vec<String>,
    /// The SD card place's state, from the app.
    card: CardState,
    /// The card's last check in this run (Check card, screen 8a's Last
    /// checked): when, and what it found. Forgotten when the card goes.
    last_check: Option<(u64, &'static str)>,
    rows: Vec<Row>,
    selected: Option<usize>,
    top: usize,
    visible: usize,
    filter: Filter,
    audition: bool,
    detail_info: Option<(Loc, AudioInfo)>,
    detail_overview: Option<(Loc, Option<Overview>)>,
    detail_meta: Option<(Loc, Meta)>,
    status: Option<(String, bool)>,
    pending: usize,
    /// Jobs whose answers nothing waits for (a manifest after a save), by
    /// id: not counted in `pending`, so the app neither keeps stepping the
    /// browser nor holds a power-off for them.
    quiet: Vec<u64>,
    /// Jobs a set being played waits on (live shows B1), by their numbers,
    /// so a failure answers the set player rather than only the status
    /// line.
    tracked: Vec<(u64, Tracked)>,
    /// The job [`Browser::send_tracked`] runs inline (no worker), while it
    /// runs.
    tracking_inline: Option<Tracked>,
    /// How long the library took to read the last project opened (its
    /// parts and the check of its files), until the app takes it for the
    /// open's line (live shows A4).
    open_read: Option<std::time::Duration>,
    modal: Modal,
    clip: Option<Clip>,
    /// The SD card folder a Paste went to, until it lands: its line says
    /// so in the card's words (screen 3a).
    card_paste: Option<Loc>,
    /// The SD card project Copy to the stick is copying (its name), until
    /// it lands.
    to_stick: Option<String>,
    recent: Vec<Loc>,
    favourites: Vec<Loc>,
    /// Pick this name when the list next arrives.
    select_name: Option<String>,
    /// The project being worked on (where SHIFT + BROWSE saves).
    project: Option<Loc>,
    /// The project last saved or opened, kept with Recent and Favourites:
    /// Prefs > At start can open it again ([`Browser::open_last`]).
    last: Option<Loc>,
    /// [`Browser::open_last`] is waiting for the library.
    opening_last: bool,
    /// A project whose last save didn't check, so the save before opened
    /// (screen 5b), with when that last save was made (0: unknown). Its
    /// Earlier saves lists that last save too, to open as it is, until a
    /// save keeps it as an earlier save.
    unchecked_last: Option<(Loc, u64)>,
    /// When it was first saved.
    created: u64,
    actions: Vec<BrowseAction>,
    /// The picker open, if any, and where the full browser was before it.
    pick: Option<Pick>,
    before_pick: Option<(usize, Loc, Filter)>,
    /// A preset was tried since the preset picker opened.
    tried: bool,
    /// The engine's own presets, for a preset picker's Factory place, as
    /// the app gave them with [`Browser::open_preset_picker`].
    presets: Vec<String>,
    /// The sound the preset picker opened over (Cancel puts it back).
    preset_now: PresetNow,
    /// A preset being saved (engine, name, text), until the library says
    /// how it went: a name already there asks before replacing it.
    saving_preset: Option<(String, String, String)>,
    /// One of the XY pad's layouts being saved, by name
    /// ([`Browser::save_xy_layout`]).
    saving_xy: Option<String>,
    /// The work in progress changed since it was last saved or opened.
    unsaved: bool,
    /// An open of autosave's project is under way: still unsaved once it
    /// lands ([`Browser::open_landed`]).
    recovering: bool,
    /// What the last open of a project changed, until the app takes the
    /// project or refuses it ([`Browser::open_refused`]).
    before_open: Option<BeforeOpen>,
    /// What the project open left out, a few words each
    /// ([`Browser::left_out`]): a save would lose it, so SHIFT + BROWSE
    /// saves into a new project beside it.
    left_out: Vec<String>,
    /// A save going into such a new project: its name, and why.
    saving_beside: Option<(String, String)>,
    mode: Mode,
    sort: Sort,
    /// The Export panel while it is open (it stays through a picker and
    /// the overlay closing, so a running export comes back with it).
    export: Option<ExportPanel>,
    /// What the last export asked for, ticked again next time.
    export_last: Option<ExportChoice>,
    /// What the Plugins place shows, as the app last gave it.
    plugins: PluginsScreen,
    /// The rows the Plugins place's list has room for.
    plugin_rows: usize,
    /// The Sets place: the sets, the one being edited, the rig.
    sets: SetsPlace,
    /// Where Save kit was pressed: the folder [`Browser::save_kit`] saves into.
    kit_into: Option<Loc>,
    /// The sounds MPFree has put in the library, by their version
    /// (`bundled = ...` in the lists): the app adds them once.
    bundled: Option<String>,
    /// The track a kit's Load gives the kit to, as the app last gave it.
    kit_target: Option<String>,
    /// The pad Load puts a sound on, as the app last gave it.
    pad_target: Option<String>,
    /// The kit on the pads, for the pad map, and the bank it shows.
    pad_map: Option<PadMap>,
    map_bank: usize,
    /// The kit pad a finger holds down on the map, to lift.
    map_down: Option<usize>,
}

impl Browser {
    /// A browser whose jobs run on the library's worker thread.
    pub fn new(lib: Library) -> Browser {
        let w = Worker::start(lib.clone());
        Browser::with(Exec::Thread(w, lib))
    }

    /// A browser whose jobs run at once on the caller's thread (previews,
    /// tests).
    pub fn inline(lib: Library) -> Browser {
        Browser::with(Exec::Inline(lib))
    }

    fn with(exec: Exec) -> Browser {
        let mut b = Browser {
            exec,
            source: SAMPLES,
            folder: Loc::top(Place::Samples),
            entries: Vec::new(),
            card_projects: Vec::new(),
            card_out_save: None,
            trash: Vec::new(),
            factory: Vec::new(),
            card: CardState::Closed,
            last_check: None,
            rows: Vec::new(),
            selected: None,
            top: 0,
            visible: 11,
            filter: Filter::All,
            audition: true,
            detail_info: None,
            detail_overview: None,
            detail_meta: None,
            status: None,
            pending: 0,
            quiet: Vec::new(),
            tracked: Vec::new(),
            tracking_inline: None,
            open_read: None,
            modal: Modal::None,
            clip: None,
            card_paste: None,
            to_stick: None,
            recent: Vec::new(),
            favourites: Vec::new(),
            select_name: None,
            project: None,
            last: None,
            opening_last: false,
            unchecked_last: None,
            created: 0,
            actions: Vec::new(),
            pick: None,
            before_pick: None,
            tried: false,
            presets: Vec::new(),
            preset_now: PresetNow::default(),
            saving_preset: None,
            saving_xy: None,
            unsaved: false,
            recovering: false,
            before_open: None,
            left_out: Vec::new(),
            saving_beside: None,
            mode: Mode::Folder,
            sort: Sort::Name,
            export: None,
            export_last: None,
            plugins: PluginsScreen::default(),
            plugin_rows: 8,
            sets: SetsPlace::default(),
            kit_into: None,
            bundled: None,
            kit_target: None,
            pad_target: None,
            pad_map: None,
            map_bank: 0,
            map_down: None,
        };
        b.refresh();
        b
    }

    pub fn library(&self) -> &Library {
        match &self.exec {
            Exec::Inline(l) | Exec::Thread(_, l) => l,
        }
    }

    // ------------------------------------------------------------ jobs

    fn send(&mut self, job: Job) {
        match &mut self.exec {
            Exec::Inline(lib) => {
                let at = std::time::Instant::now();
                let result = mpfree_library::worker::run(lib, job).map_err(|e| e.to_string());
                self.apply(Done {
                    id: 0,
                    result,
                    took_ms: at.elapsed().as_millis() as u64,
                });
            }
            Exec::Thread(w, _) => {
                if w.send(job) != 0 {
                    self.pending += 1;
                } else {
                    self.status = Some(("The library is not running".into(), true));
                }
            }
        }
    }

    /// Like `send`, for a job nothing waits for ([`Browser::busy`] stays
    /// as it is): its answer lands whenever the browser is next stepped.
    fn send_quiet(&mut self, job: Job) {
        match &mut self.exec {
            Exec::Inline(_) => self.send(job),
            Exec::Thread(w, _) => match w.send(job) {
                0 => self.status = Some(("The library is not running".into(), true)),
                id => self.quiet.push(id),
            },
        }
    }

    /// Like `send`, for a job a set being played waits on: its failure
    /// comes back as the set player's action ([`Browser::apply`]).
    fn send_tracked(&mut self, job: Job, what: Tracked) {
        match &mut self.exec {
            Exec::Inline(_) => {
                self.tracking_inline = Some(what);
                self.send(job);
                self.tracking_inline = None;
            }
            Exec::Thread(w, _) => match w.send(job) {
                0 => self.tracked_failed(what, "the library is not running".into()),
                id => {
                    self.pending += 1;
                    self.tracked.push((id, what));
                }
            },
        }
    }

    /// A tracked job failed: the set player hears why.
    fn tracked_failed(&mut self, what: Tracked, why: String) {
        self.actions.push(match what {
            Tracked::SetSong(song) => BrowseAction::SetSongFailed { song, why },
            Tracked::OnStageCopy => BrowseAction::OnStageFailed { why },
        });
    }

    /// Live shows B1: open a set's song, found by its lasting id wherever
    /// it is now, read whole and checked. It comes as
    /// [`BrowseAction::SetSongOpened`] then [`BrowseAction::ProjectOpened`],
    /// or as [`BrowseAction::SetSongFailed`]; nothing asks (a song that
    /// can't open whole fails, with why).
    pub fn open_set_song(&mut self, song: &mpfree_library::SetSong) {
        let what = Tracked::SetSong(song.name.clone());
        self.send_tracked(Job::OpenSetSong(song.clone()), what);
    }

    /// Live shows B1: the song's changes made on stage saved as its
    /// recovery copy (`snap` and its sounds, as a save has them), beside
    /// it in Projects. The song itself stays as saved. It comes as
    /// [`BrowseAction::OnStageCopied`] or [`BrowseAction::OnStageFailed`].
    pub fn on_stage_copy_with(&mut self, song: &str, snap: Snapshot, samples: Vec<NewSample>) {
        self.send_tracked(
            Job::OnStageCopy {
                song: song.to_string(),
                snap,
                samples,
            },
            Tracked::OnStageCopy,
        );
    }

    /// Like `send`, in a lane: a newer job of the same lane makes the worker
    /// skip this one if it hasn't started.
    fn send_in(&mut self, lane: Lane, job: Job) {
        match &mut self.exec {
            Exec::Inline(_) => self.send(job),
            Exec::Thread(w, _) => {
                if w.send_in(lane, job) != 0 {
                    self.pending += 1;
                } else {
                    self.status = Some(("The library is not running".into(), true));
                }
            }
        }
    }

    /// Takes what the worker finished; call once a frame. True if the
    /// screen changed.
    pub fn poll(&mut self) -> bool {
        let done = match &self.exec {
            Exec::Thread(w, _) => w.take(),
            Exec::Inline(_) => Vec::new(),
        };
        let any = !done.is_empty();
        for d in done {
            match self.quiet.iter().position(|&q| q == d.id) {
                Some(i) => {
                    self.quiet.swap_remove(i);
                }
                None => self.pending = self.pending.saturating_sub(1),
            }
            self.apply(d);
        }
        any
    }

    fn apply(&mut self, d: Done) {
        let tracked = match self.tracking_inline.take() {
            Some(t) => Some(t),
            None => self
                .tracked
                .iter()
                .position(|(id, _)| *id == d.id && d.id != 0)
                .map(|i| self.tracked.swap_remove(i).1),
        };
        if let (Some(what), Err(e)) = (tracked, &d.result) {
            return self.tracked_failed(what, e.clone());
        }
        if matches!(
            &d.result,
            Ok(Outcome::Project(..) | Outcome::SetSong(_, Ok(_)) | Outcome::Version(..))
        ) {
            self.open_read = Some(std::time::Duration::from_millis(d.took_ms));
        }
        match d.result {
            Err(e) => {
                self.sets_failed();
                self.card_paste = None;
                self.to_stick = None;
                if let Some((_, name, _)) = self.saving_preset.take() {
                    self.status = Some((format!("{name} wasn't saved: {e}"), true));
                    return;
                }
                if let Some(name) = self.saving_xy.take() {
                    let line = format!("{name} wasn't saved to the browser: {e}");
                    self.actions
                        .push(BrowseAction::XyLayoutNotSaved(line.clone()));
                    self.status = Some((line, true));
                    return;
                }
                // The XY layouts picker before any was saved: its folder
                // isn't there either.
                if let Some(Pick::XyLayout) = &self.pick {
                    if self.at_pick_root() && self.rows.is_empty() {
                        self.status = Some((NO_XY_LAYOUTS.to_string(), false));
                        return;
                    }
                }
                // A preset picker for an engine with no presets saved yet:
                // its folder isn't there, which is not a fault.
                if let Some(Pick::Preset { engine }) = &self.pick {
                    if self.at_pick_root() && self.rows.is_empty() {
                        self.status = Some((
                            format!(
                                "No {engine} presets of yours yet: Save preset keeps the sound you have"
                            ),
                            false,
                        ));
                        return;
                    }
                }
                if std::mem::take(&mut self.opening_last) {
                    self.actions.push(BrowseAction::LastNotOpened(e.clone()));
                }
                self.status = Some((e, true))
            }
            Ok(Outcome::Skipped) => {}
            Ok(Outcome::Listed(loc, entries)) => {
                if d.took_ms >= SLOW_MS {
                    self.actions.push(BrowseAction::Note(format!(
                        "browser: listed {} ({} items) in {:.1} s",
                        loc.display(),
                        entries.len(),
                        d.took_ms as f64 / 1000.0
                    )));
                }
                if loc == self.folder && self.current_source().is_place() {
                    let need_sizes = entries.iter().any(|e| !e.sized);
                    self.entries = entries;
                    self.rebuild();
                    if need_sizes {
                        self.send_in(Lane::List, Job::Sizes(loc, mpfree_library::MAX_LIST));
                    }
                }
            }
            Ok(Outcome::Rooms(rooms)) => {
                if let Modal::Keyboard {
                    purpose: Purpose::SaveAs(Some(to)),
                    ..
                } = &mut self.modal
                {
                    to.rooms = rooms;
                }
            }
            Ok(Outcome::CardProjects(entries)) => {
                self.card_projects = entries;
                if self.lists_card_projects() {
                    self.rebuild();
                }
            }
            Ok(Outcome::Sizes(loc, sizes)) => {
                if d.took_ms >= SLOW_MS {
                    self.actions.push(BrowseAction::Note(format!(
                        "browser: read the sizes in {} ({} items) in {:.1} s",
                        loc.display(),
                        sizes.len(),
                        d.took_ms as f64 / 1000.0
                    )));
                }
                if loc == self.folder && self.current_source().is_place() {
                    let by_name: std::collections::HashMap<&str, (u64, u64)> = sizes
                        .iter()
                        .map(|(n, b, m)| (n.as_str(), (*b, *m)))
                        .collect();
                    for e in &mut self.entries {
                        if let Some(&(b, m)) = by_name.get(e.name.as_str()) {
                            e.bytes = b;
                            e.modified = m;
                            e.sized = true;
                        }
                    }
                    self.rebuild();
                }
            }
            Ok(Outcome::KitSaved(loc)) => {
                self.status = Some((format!("Saved the kit as {}", loc.display()), false));
                if loc.parent().as_ref() == Some(&self.folder) {
                    self.select_name = Some(loc.name().to_string());
                }
                self.remember(loc);
                self.refresh();
            }
            Ok(Outcome::Preset(PresetSave::Taken(_))) => {
                if let Some((engine, name, text)) = self.saving_preset.take() {
                    self.status = None;
                    self.modal = Modal::Confirm {
                        text: format!(
                            "You already have a preset called \u{201c}{name}\u{201d}. Replace it? The old one goes to the Trash"
                        ),
                        what: Confirm::ReplacePreset { engine, name, text },
                    };
                }
            }
            Ok(Outcome::Preset(PresetSave::Saved(loc))) if in_xy_folder(&loc) => {
                // Setup's Save to browser: one of the XY pad's layouts.
                let name = mpfree_library::preset_name(loc.name()).to_string();
                self.saving_xy = None;
                self.remember(loc.clone());
                self.actions.push(BrowseAction::XyLayoutSaved { loc, name });
                self.refresh();
            }
            Ok(Outcome::Preset(PresetSave::Saved(loc))) => {
                self.saving_preset = None;
                let name = mpfree_library::preset_name(loc.name()).to_string();
                let engine = loc
                    .parent()
                    .map(|p| p.name().to_string())
                    .unwrap_or_default();
                self.status = Some((format!("Saved {name} in Yours"), false));
                self.preset_now = PresetNow {
                    name: name.clone(),
                    factory: None,
                    changed: false,
                };
                // The saved sound is the one to come back to now: Cancel
                // keeps it, and only a try after it is taken back.
                self.tried = false;
                self.remember(loc.clone());
                self.actions.push(BrowseAction::PresetSaved {
                    loc: loc.clone(),
                    engine,
                    name: name.clone(),
                });
                match (&self.pick, loc.parent()) {
                    (Some(Pick::Preset { .. }), Some(folder)) => {
                        self.go_folder_select(folder, Some(name))
                    }
                    _ => self.refresh(),
                }
            }
            Ok(Outcome::Trash(items)) => {
                if self.current() == Source::Place(Place::Trash) {
                    self.trash = items;
                    self.rebuild();
                }
            }
            Ok(Outcome::Info(loc, info)) => self.detail_info = Some((loc, info)),
            Ok(Outcome::Overview(loc, o)) => self.detail_overview = Some((loc, o)),
            Ok(Outcome::Read(loc, bytes)) => {
                if let Ok(m) = Meta::parse(&String::from_utf8_lossy(&bytes)) {
                    self.detail_meta = loc.parent().map(|p| (p, m));
                }
            }
            Ok(Outcome::At(loc)) if loc.place == Place::Sets && self.sets_waits_new() => {
                self.sets_made(loc)
            }
            Ok(Outcome::At(loc))
                if loc.place == Place::Card
                    && loc.parent().is_some()
                    && loc.parent() == self.card_paste =>
            {
                self.card_paste = None;
                let into = loc
                    .parent()
                    .map(|p| p.names().join(" / "))
                    .unwrap_or_default();
                self.status = Some((
                    format!(
                        "Pasted \u{201c}{}\u{201d} into the card's {into}.",
                        loc.name()
                    ),
                    false,
                ));
                if loc.parent().as_ref() == Some(&self.folder) {
                    self.select_name = Some(loc.name().to_string());
                }
                self.refresh();
            }
            Ok(Outcome::At(loc))
                if loc.place == Place::Projects
                    && loc.names().len() == 1
                    && self.to_stick.is_some() =>
            {
                let from = self.to_stick.take().unwrap_or_default();
                self.status = Some((
                    if from == loc.name() {
                        format!("Copied \u{201c}{from}\u{201d} to the USB stick")
                    } else {
                        format!(
                            "Copied \u{201c}{from}\u{201d} to the USB stick as \u{201c}{}\u{201d}",
                            loc.name()
                        )
                    },
                    false,
                ));
                self.refresh();
            }
            Ok(Outcome::At(loc)) => {
                let what = match loc.place {
                    // A set renamed or copied: by its name, as the place shows it.
                    Place::Sets => loc.name().trim_end_matches(".set").to_string(),
                    _ => loc.display(),
                };
                self.status = Some((format!("Done: {what}"), false));
                if loc.parent().as_ref() == Some(&self.folder) {
                    self.select_name = Some(loc.name().to_string());
                }
                self.refresh();
            }
            Ok(Outcome::Deleted(item)) => {
                self.status = Some((format!("Moved {} to the Trash", item.name), false));
                if let Some(from) = &item.from {
                    self.forget(from);
                }
                self.refresh();
            }
            Ok(Outcome::DeletedForGood(loc)) => {
                self.status = Some((
                    format!("Deleted {} from the SD card for good", loc.name()),
                    false,
                ));
                self.forget(&loc);
                self.refresh();
            }
            Ok(Outcome::Emptied(bytes)) => {
                self.status = Some((format!("Trash emptied: {} freed", size(bytes)), false));
                self.refresh();
            }
            // The manifest a save asked for: nothing to say unless it
            // failed (the error says so on the status line).
            Ok(Outcome::Manifest(..)) => {}
            // Sets (live shows B1): the Sets place and the Set editor.
            Ok(Outcome::Sets(list)) => self.sets_listed(list),
            Ok(Outcome::Songs(songs)) => self.sets_songs(songs),
            Ok(Outcome::SetChecked(loc, checks)) => self.sets_checked(loc, checks),
            // A set read or saved: the editor already has it.
            Ok(Outcome::Set(..) | Outcome::SetSaved(..)) => {}
            Ok(Outcome::SetSong(song, Err(why))) => {
                self.actions.push(BrowseAction::SetSongFailed { song, why })
            }
            Ok(Outcome::SetSong(song, Ok((loc, snap, check)))) => {
                // Nothing asks on stage: a song that can't open whole
                // doesn't open, and says why.
                let (missing, damaged) = check.gaps();
                if let Some(f) = missing.first().or(damaged.first()) {
                    let what = if missing.is_empty() {
                        "damaged"
                    } else {
                        "missing"
                    };
                    let more = missing.len() + damaged.len() - 1;
                    let why = match more {
                        0 => format!("the file {f} is {what}"),
                        n => format!("the file {f} is {what}, and {n} more"),
                    };
                    self.actions.push(BrowseAction::SetSongFailed { song, why });
                    return;
                }
                self.actions
                    .push(BrowseAction::SetSongOpened { loc: loc.clone() });
                self.accept_open(loc, snap, false, Vec::new(), check.no_manifest);
            }
            Ok(Outcome::OnStageCopied(loc)) => {
                self.actions.push(BrowseAction::OnStageCopied { loc })
            }
            Ok(Outcome::OnStageKept { copy, song }) => self.sets_kept(copy, song),
            Ok(Outcome::Autosaved(loc)) => {
                self.actions.push(BrowseAction::Autosaved { loc });
                if self.folder == Loc::top(Place::Projects) {
                    self.refresh();
                }
            }
            Ok(Outcome::Saved(loc, saved)) => {
                // A last save that didn't check (screen 5b) is an earlier
                // save now, listed as any other.
                if self.unchecked_last.as_ref().is_some_and(|(l, _)| *l == loc) {
                    self.unchecked_last = None;
                }
                // A folder copied outside mpfree carried its original's
                // id; it has its own now, so a set list tells them apart.
                // Which drive, when it is the SD card (screen 4a).
                let on = if loc.place == Place::Card {
                    " on the SD card"
                } else {
                    ""
                };
                let line = match (self.saving_beside.take(), &saved.copy_of) {
                    (Some((name, why)), _) => format!("Saved as {name}{on}: {why}"),
                    (None, Some(of)) => format!(
                        "Saved {}{on}. It was a copy of {of}, so from now on it counts as a song of its own",
                        loc.name()
                    ),
                    (None, None) => format!("Saved {}{on}", loc.name()),
                };
                // Takes on a card that's out, waiting (screen 4b).
                let line = match saved.waiting.len() {
                    0 => line,
                    1 => format!("{line}. A take is still on the SD card: save again once the card is back to copy it in"),
                    n => format!("{line}. {n} takes are still on the SD card: save again once the card is back to copy them in"),
                };
                // Takes no kept save names went to the Trash: where to get
                // one back, or the room.
                let line = match saved.cleared {
                    0 => line,
                    1 => format!("{line}, and moved a take it no longer uses to the Trash"),
                    n => format!("{line}, and moved {n} takes it no longer uses to the Trash"),
                };
                // A card project's copy on the stick (B3c) not made: said,
                // as a warning; the save itself is on the card.
                let (line, warn) = match &saved.no_stick_copy {
                    None => (line, false),
                    Some(e) => (
                        format!("{line}. Its copy on the USB stick wasn\u{2019}t made: {e}"),
                        true,
                    ),
                };
                self.status = Some((line, warn));
                // The project saved holds all it has: nothing left out to
                // keep from it.
                self.left_out.clear();
                self.unsaved = false;
                self.project = Some(loc.clone());
                self.last = Some(loc.clone());
                self.remember(loc.clone());
                self.actions
                    .push(BrowseAction::ProjectSaved { loc: loc.clone() });
                self.refresh();
                // The list of its files a set list checks, off the save.
                self.send_quiet(Job::UpdateManifest(loc));
            }
            Ok(Outcome::Project(loc, snap, ..)) if snap.meta.is_autosave() => {
                // Autosave's project opens as a new, unsaved one: SHIFT +
                // BROWSE keeps it as a project of the musician's (named for
                // the time), never as autosave's again.
                self.before_open = Some(self.as_before_open());
                self.status = Some((
                    format!(
                        "Opened the work autosaved {}. SHIFT + BROWSE saves it as a new project",
                        when(snap.meta.saved)
                    ),
                    false,
                ));
                self.project = None;
                self.created = 0;
                self.unsaved = true;
                self.recovering = true;
                self.left_out.clear();
                self.actions.push(BrowseAction::ProjectOpened {
                    loc,
                    snap,
                    what_reads: false,
                });
                if self.pick.is_some() && !std::mem::take(&mut self.opening_last) {
                    self.close_pick(true);
                }
            }
            Ok(Outcome::Project(loc, snap, check, fell_back)) => {
                // Checked first (live shows A1): a file it names is gone or
                // damaged, so it can't open whole. Nothing changes until
                // the musician picks Open what reads.
                let (missing, damaged) = check.gaps();
                if !missing.is_empty() || !damaged.is_empty() {
                    let why = files_why(missing.len(), damaged.len());
                    let left_out = missing
                        .iter()
                        .map(|p| format!("the file {p} (missing)"))
                        .chain(damaged.iter().map(|p| format!("the file {p} (damaged)")))
                        .collect();
                    return self.ask_what_reads(loc, snap, why, left_out, fell_back);
                }
                self.accept_open(loc.clone(), snap, false, Vec::new(), check.no_manifest);
                if let Some(f) = fell_back {
                    self.opened_earlier(loc, f);
                }
            }
            Ok(Outcome::Versions(loc, list)) => {
                if matches!(&self.mode, Mode::Versions(l, _) if *l == loc) {
                    self.mode = Mode::Versions(loc, list);
                    self.rebuild();
                }
            }
            Ok(Outcome::Version(loc, id, snap)) => {
                self.before_open = Some(self.as_before_open());
                self.status = Some(if id == mpfree_library::project::LAST_SAVE {
                    // Screen 5b's last save, which didn't check.
                    (
                        format!(
                            "Opened the last save of {} as it is: it doesn\u{2019}t check, so some of it may be missing or wrong. SHIFT + BROWSE saves it as the newest",
                            loc.name()
                        ),
                        true,
                    )
                } else {
                    (
                        format!(
                            "Opened {} as saved {}. SHIFT + BROWSE saves it as the newest",
                            loc.name(),
                            when(snap.meta.saved)
                        ),
                        false,
                    )
                });
                self.project = Some(loc.clone());
                self.last = Some(loc.clone());
                self.created = snap.meta.created;
                // Not the newest save: saving it keeps what it replaces.
                self.unsaved = true;
                self.left_out.clear();
                self.remember(loc.clone());
                self.actions.push(BrowseAction::ProjectOpened {
                    loc,
                    snap,
                    what_reads: false,
                });
            }
            Ok(Outcome::Found(query, hits)) => {
                if matches!(&self.mode, Mode::Found(q, _) if *q == query) {
                    self.status = Some((
                        match hits.len() {
                            0 => format!("Nothing called \u{201c}{query}\u{201d}"),
                            MAX_FOUND => {
                                format!("The first {MAX_FOUND} found: type more to narrow it")
                            }
                            1 => "1 found".into(),
                            n => format!("{n} found"),
                        },
                        false,
                    ));
                    self.mode = Mode::Found(query, hits);
                    self.rebuild();
                }
            }
        }
    }

    /// Lists the current place again.
    pub fn refresh(&mut self) {
        match &self.mode {
            Mode::Versions(l, _) => return self.send(Job::Versions(l.clone())),
            Mode::Found(q, _) => return self.send(Job::Search(q.clone(), MAX_FOUND)),
            Mode::Folder => {}
        }
        match self.current() {
            Source::Place(Place::Trash) => self.send(Job::Trash),
            Source::Place(Place::Sets) => self.sets_refresh(),
            Source::Place(Place::Card) if !matches!(self.card, CardState::Open { .. }) => {
                self.entries.clear();
                self.rebuild();
            }
            Source::Place(_) => {
                self.send_in(Lane::List, Job::List(self.folder.clone()));
                if self.lists_card_projects() {
                    // Not in the list's lane: it would skip the listing.
                    self.send(Job::CardProjects);
                }
            }
            _ => self.rebuild(),
        }
    }

    /// Whether the list has a note at its foot (`Screen::list_note`), which
    /// takes a little of the rows' room.
    pub fn has_list_note(&self) -> bool {
        self.list_note().is_some()
    }

    /// The list's foot note: in Projects while it lists the SD card's
    /// projects (screen 5a); at the SD card's top while it is read only
    /// for something Check card can help with, why (screen 8a).
    fn list_note(&self) -> Option<&'static str> {
        if self.current() == Source::Place(Place::Projects) && self.lists_card_projects() {
            return Some(CARD_PROJECTS_NOTE);
        }
        match self.card_unclean() {
            Some(Unclean::Marked) => Some(CARD_MARKED_NOTE),
            Some(Unclean::Problems) => Some(CARD_PROBLEMS_NOTE),
            Some(Unclean::Errors) => Some(CARD_ERRORS_NOTE),
            None => None,
        }
    }

    /// At the SD card place's top, in the full browser, with the card open
    /// read only for something Check card can help with: why.
    fn card_unclean(&self) -> Option<Unclean> {
        match &self.card {
            CardState::Open { unclean, .. }
                if self.current() == Source::Place(Place::Card)
                    && self.mode == Mode::Folder
                    && self.pick.is_none()
                    && self.folder.is_top() =>
            {
                *unclean
            }
            _ => None,
        }
    }

    /// Whether the list shows the SD card's projects beside the stick's:
    /// Projects, in the full browser, while the card is open (the SD card
    /// plan's screen 5a). Pickers and set lists keep to the stick's.
    fn lists_card_projects(&self) -> bool {
        self.pick.is_none()
            && self.mode == Mode::Folder
            && self.folder == Loc::top(Place::Projects)
            && matches!(self.card, CardState::Open { .. })
    }

    /// The SD card's state, from the app (after [`BrowseAction::OpenCard`],
    /// or when it closes). While the card place shows, it is listed again.
    pub fn set_card(&mut self, state: CardState) {
        if state == self.card {
            return;
        }
        let was_open = matches!(self.card, CardState::Open { .. });
        self.card = state;
        if !matches!(self.card, CardState::Open { .. }) {
            self.card_projects.clear();
        }
        if matches!(
            self.card,
            CardState::Closed | CardState::NotOpened(_) | CardState::Ejected { .. }
        ) {
            self.last_check = None;
        }
        match &self.card {
            // Screen 8a's note says why, and Check card is beside it.
            CardState::Open {
                dirty: true,
                unclean: None,
                ..
            } => {
                self.status = Some((
                    "This card wasn't safely removed last time: check it on a computer".into(),
                    true,
                ));
            }
            CardState::NotOpened(why) if self.current() == Source::Place(Place::Card) => {
                self.status = Some((format!("The SD card didn't open: {why}"), true));
            }
            _ => {}
        }
        // What was copied from the card can't be pasted once it is closed.
        if was_open
            && !matches!(self.card, CardState::Open { .. })
            && matches!(&self.clip, Some(Clip::Copy(l)) if l.place == Place::Card)
        {
            self.clip = None;
        }
        if self.current() == Source::Place(Place::Card) {
            if !matches!(self.card, CardState::Open { .. }) {
                self.folder = Loc::top(Place::Card);
            }
            self.selected = None;
            self.refresh();
        } else if self.current() == Source::Place(Place::Projects)
            && self.folder == Loc::top(Place::Projects)
        {
            // The card's projects come and go with it (screen 5a).
            self.refresh();
        }
    }

    /// The SD card place's state.
    pub fn card(&self) -> &CardState {
        &self.card
    }

    /// Screen 8a's card, with nothing picked at the SD card's top: the
    /// card read only for `u`, which Check card can help with.
    fn unclean_detail(&self, u: Unclean, about: &str) -> Detail {
        Detail {
            title: "SD card, read only".into(),
            kind: "Takes go on the USB stick for now".into(),
            lines: vec![
                ("Format".into(), about.to_string()),
                (
                    "Why".into(),
                    match u {
                        Unclean::Marked => "not put away cleanly",
                        Unclean::Problems => "its check found problems",
                        Unclean::Errors => "read and write errors",
                    }
                    .into(),
                ),
                (
                    "Last checked".into(),
                    match self.last_check {
                        Some((t, found)) => format!("{}: {found}", when_short(t, now_utc())),
                        None => "not since MPFree started".into(),
                    },
                ),
            ],
            note: "Takes are recorded on the USB stick until the card checks clean. Check card reads the whole card and changes nothing (about a minute). If it finds anything, it says what, and offers Repair as a step of its own.".into(),
            ..Detail::default()
        }
    }

    /// What Check card found (screen 8b), from the app, or why there was
    /// no check: the sheet, when there is something to mend (Repair…
    /// asks next, Not now keeps the card read only); else the status line.
    /// The card's opening again follows ([`Browser::set_card`]). `now`:
    /// the time, in seconds since 1970 (UTC), for Last checked.
    pub fn card_checked(&mut self, r: Result<CardCheck, String>, now: u64) {
        let k = match r {
            Ok(k) => k,
            Err(why) => {
                self.status = Some((format!("The SD card wasn\u{2019}t checked: {why}"), true));
                return;
            }
        };
        let found = if k.unfinished {
            "didn\u{2019}t finish"
        } else if k.problems {
            "problems"
        } else if k.clean() {
            "clean"
        } else {
            "mark set"
        };
        self.last_check = Some((now, found));
        if k.unfinished {
            self.status = Some((
                "The SD card\u{2019}s check couldn\u{2019}t finish: check the card on a computer"
                    .into(),
                true,
            ));
            return;
        }
        if k.clean() {
            self.status = Some((
                "The SD card checks clean: MPFree records and saves on it again".into(),
                false,
            ));
            return;
        }
        self.modal = Modal::Confirm {
            text: if k.problems {
                "The check found problems on the card".into()
            } else {
                "The card\u{2019}s files check clean".into()
            },
            what: Confirm::CardChecked(CardCheck {
                on_repair: true,
                ..k
            }),
        };
    }

    /// Repair the card's answer (screen 8c), from the app: repaired (the
    /// card opens for saving next), or why not (it opens read only).
    pub fn card_repaired(&mut self, r: Result<(), String>) {
        self.status = Some(match r {
            Ok(()) => (
                "The SD card is repaired and checks clean: MPFree records and saves on it again"
                    .into(),
                false,
            ),
            Err(why) => (format!("The SD card wasn\u{2019}t repaired: {why}"), true),
        });
    }

    // ------------------------------------------------------------ rows

    fn current(&self) -> Source {
        SOURCES[self.source]
    }

    fn current_source(&self) -> SourceKind {
        SourceKind(self.current())
    }

    /// Whether things can be made or pasted in the folder shown: a place
    /// of the library's (not the Trash), or the SD card's MPFree folder
    /// and its folders while the card is open for saving.
    fn folder_changes(&self) -> bool {
        if self.current() == Source::Place(Place::Card) {
            return self.mode == Mode::Folder && self.library().can_change(&self.folder);
        }
        self.current_source().is_writable_place()
    }

    /// Whether a thing on the SD card can be renamed, moved or deleted:
    /// inside the card's MPFree folder (never that folder itself), while
    /// the card is open for saving.
    fn can_rename(&self, loc: &Loc) -> bool {
        self.library().can_change(loc) && loc.names().len() > 1
    }

    fn rebuild(&mut self) {
        let keep = self.select_name.take().or_else(|| {
            self.selected
                .and_then(|i| self.rows.get(i))
                .map(|r| r.name.clone())
        });
        let fav = |l: &Loc| self.favourites.contains(l);
        let mut rows: Vec<Row> = match (&self.mode, self.current()) {
            (Mode::Versions(project, list), _) => self
                .unchecked_last
                .iter()
                .filter(|(l, _)| l == project)
                .map(|&(_, last)| Row {
                    // Screen 5b: the last save, which didn't check, first.
                    name: if last > 0 {
                        format!("Saved {} \u{b7} doesn\u{2019}t check", when(last))
                    } else {
                        "The last save \u{b7} doesn\u{2019}t check".to_string()
                    },
                    kind: Kind::Project,
                    detail: String::new(),
                    favourite: false,
                    loc: Some(project.clone()),
                    trash_id: None,
                    factory: None,
                    version: Some(mpfree_library::project::LAST_SAVE.to_string()),
                    modified: last,
                })
                .chain(list.iter().map(|v| Row {
                    name: if v.saved > 0 {
                        format!("Saved {}", when(v.saved))
                    } else {
                        v.id.clone()
                    },
                    kind: Kind::Project,
                    detail: String::new(),
                    favourite: false,
                    loc: Some(project.clone()),
                    trash_id: None,
                    factory: None,
                    version: Some(v.id.clone()),
                    modified: v.saved,
                }))
                .collect(),
            (Mode::Found(_, hits), _) => hits
                .iter()
                .map(|(l, e)| Row {
                    name: e.name.clone(),
                    kind: e.kind,
                    detail: l.parent().map(|p| p.display()).unwrap_or_default(),
                    favourite: fav(l),
                    loc: Some(l.clone()),
                    trash_id: None,
                    factory: None,
                    version: None,
                    modified: e.modified,
                })
                .collect(),
            (Mode::Folder, src) => match src {
                Source::Place(Place::Trash) => self
                    .trash
                    .iter()
                    .map(|t| Row {
                        name: t.name.clone(),
                        kind: t.kind,
                        detail: t
                            .from
                            .as_ref()
                            .and_then(Loc::parent)
                            .map(|p| format!("from {}", p.display()))
                            .unwrap_or_default(),
                        favourite: false,
                        loc: None,
                        trash_id: Some(t.id.clone()),
                        factory: None,
                        version: None,
                        modified: 0,
                    })
                    .collect(),
                Source::Place(_) => {
                    let mut rows: Vec<Row> = self
                        .entries
                        .iter()
                        .filter_map(|e| {
                            let loc = self.folder.join(&e.name).ok()?;
                            Some(Row {
                                detail: entry_detail(e),
                                favourite: fav(&loc),
                                name: e.name.clone(),
                                kind: e.kind,
                                loc: Some(loc),
                                trash_id: None,
                                factory: None,
                                version: None,
                                modified: e.modified,
                            })
                        })
                        .collect();
                    if self.lists_card_projects() {
                        // Each project says which drive it is on, and the
                        // card's join the stick's in name order.
                        for r in rows.iter_mut().filter(|r| r.kind == Kind::Project) {
                            r.detail = "USB stick".into();
                        }
                        let top = mpfree_library::Library::card_projects();
                        rows.extend(self.card_projects.iter().filter_map(|e| {
                            Some(Row {
                                detail: ON_CARD.into(),
                                favourite: false,
                                name: e.name.clone(),
                                kind: Kind::Project,
                                loc: Some(top.join(&e.name).ok()?),
                                trash_id: None,
                                factory: None,
                                version: None,
                                modified: e.modified,
                            })
                        }));
                        rows.sort_by(|a, b| {
                            b.kind
                                .is_folder()
                                .cmp(&a.kind.is_folder())
                                .then_with(|| mpfree_library::natural_cmp(&a.name, &b.name))
                        });
                    }
                    rows
                }
                Source::Recent | Source::Favourites => {
                    let list = if self.current() == Source::Recent {
                        &self.recent
                    } else {
                        &self.favourites
                    };
                    list.iter()
                        .map(|l| Row {
                            name: l.name().to_string(),
                            kind: guess_kind(l),
                            detail: l.parent().map(|p| p.display()).unwrap_or_default(),
                            favourite: fav(l),
                            loc: Some(l.clone()),
                            trash_id: None,
                            factory: None,
                            version: None,
                            modified: 0,
                        })
                        .collect()
                }
                Source::Plugins => Vec::new(),
                // A preset picker's Factory: the engine's own presets.
                Source::Factory if matches!(self.pick, Some(Pick::Preset { .. })) => self
                    .presets
                    .iter()
                    .enumerate()
                    .map(|(i, n)| Row {
                        name: n.clone(),
                        kind: Kind::Preset,
                        detail: String::new(),
                        favourite: false,
                        loc: None,
                        trash_id: None,
                        factory: Some(i),
                        version: None,
                        modified: 0,
                    })
                    .collect(),
                Source::Factory => self
                    .factory
                    .iter()
                    .enumerate()
                    .map(|(i, n)| Row {
                        name: n.clone(),
                        kind: Kind::Kit,
                        detail: "read only".into(),
                        favourite: false,
                        loc: None,
                        trash_id: None,
                        factory: Some(i),
                        version: None,
                        modified: 0,
                    })
                    .collect(),
            },
        };
        if self.sort == Sort::Newest && !matches!(self.mode, Mode::Versions(..)) {
            // Stable: equal times keep the name order.
            rows.sort_by(|a, b| {
                b.kind
                    .is_folder()
                    .cmp(&a.kind.is_folder())
                    .then_with(|| b.modified.cmp(&a.modified))
            });
        }
        rows.retain(|r| self.filter.shows(r.kind));
        if let Some(p) = &self.pick {
            rows.retain(|r| p.shows(r));
            if matches!(p, Pick::Preset { .. } | Pick::XyLayout) {
                // Presets by their names, as the Synth tab lists them (and
                // the XY pad's layouts, as its list does).
                for r in rows.iter_mut().filter(|r| r.kind == Kind::Preset) {
                    r.name = mpfree_library::preset_name(&r.name).to_string();
                }
            }
        }
        self.rows = rows;
        // At the top of an SD card read only for something Check card can
        // help with, nothing is picked at first: the Selected column says
        // why (screen 8a).
        let first = (!self.rows.is_empty() && self.card_unclean().is_none()).then_some(0);
        self.selected = keep
            .and_then(|n| self.rows.iter().position(|r| r.name == n))
            .or(first);
        self.top = self.top.min(self.rows.len().saturating_sub(1));
        self.keep_in_view();
        self.on_select(false);
    }

    fn keep_in_view(&mut self) {
        let v = self.visible.max(1);
        if let Some(s) = self.selected {
            if s < self.top {
                self.top = s;
            } else if s >= self.top + v {
                self.top = s + 1 - v;
            }
        }
        self.top = self.top.min(self.rows.len().saturating_sub(v));
    }

    /// The selection changed: ask for its details, and audition it if a
    /// person moved it (not when a list arrives).
    fn on_select(&mut self, by_hand: bool) {
        let Some(row) = self.selected_row().cloned() else {
            return;
        };
        if let (Some(index), Some(Pick::Preset { engine }), Kind::Preset, true) =
            (row.factory, &self.pick, row.kind, by_hand)
        {
            self.tried = true;
            self.actions.push(BrowseAction::TryFactoryPreset {
                engine: engine.clone(),
                index,
            });
            return;
        }
        let Some(loc) = row.loc.clone() else {
            return;
        };
        if row.version.is_some() {
            return;
        }
        match row.kind {
            Kind::Audio(_) if row.trash_id.is_none() => {
                let have = self.detail_info.as_ref().is_some_and(|(l, _)| *l == loc);
                if !have {
                    // The header is quick; the picture reads more, so only
                    // the newest selection's is drawn.
                    self.send(Job::Info(loc.clone()));
                    self.send_in(Lane::Detail, Job::Overview(loc.clone(), OVERVIEW_COLUMNS));
                }
                if self.audition && by_hand {
                    if let Ok(path) = self.library().file_path(&loc) {
                        self.actions.push(BrowseAction::Audition { path });
                    }
                }
            }
            Kind::Project => {
                if let Ok(f) = loc.join(mpfree_library::PROJECT_FILE) {
                    self.send_in(Lane::Detail, Job::Read(f, 64 * 1024));
                }
            }
            Kind::Preset if by_hand && matches!(self.pick, Some(Pick::Preset { .. })) => {
                if let Ok(path) = self.library().file_path(&loc) {
                    self.tried = true;
                    self.actions.push(BrowseAction::TryPreset {
                        engine: preset_engine(&loc),
                        loc,
                        path,
                    });
                }
            }
            _ => {}
        }
    }

    pub fn selected_row(&self) -> Option<&Row> {
        self.selected.and_then(|i| self.rows.get(i))
    }

    // ------------------------------------------------------------ lists

    /// The factory kits' names (from kits.bin), shown under Factory.
    pub fn set_factory(&mut self, names: Vec<String>) {
        self.factory = names;
        if self.current() == Source::Factory {
            self.rebuild();
        }
    }

    /// Recent and Favourites, and the last project, as saved by
    /// [`Browser::lists_text`].
    pub fn load_lists(&mut self, text: &str) {
        self.recent.clear();
        self.favourites.clear();
        self.last = None;
        self.bundled = None;
        for line in text.lines() {
            if let Some(b) = line.strip_prefix("bundled = ") {
                self.bundled = Some(b.trim().to_string());
            } else if let Some(l) = line.strip_prefix("project = ").and_then(Loc::from_line) {
                self.last = Some(l);
            } else if let Some(l) = line.strip_prefix("recent = ").and_then(Loc::from_line) {
                if self.recent.len() < RECENT && !self.recent.contains(&l) {
                    self.recent.push(l);
                }
            } else if let Some(l) = line.strip_prefix("favourite = ").and_then(Loc::from_line) {
                if !self.favourites.contains(&l) {
                    self.favourites.push(l);
                }
            }
        }
        self.rebuild();
    }

    /// Recent and Favourites as text, one `recent = Samples/Drums/Kick.wav`
    /// or `favourite = ...` line each, after the last project's
    /// (`project = Projects/Night drive`) and MPFree's own sounds' version
    /// (`bundled = mpfree-kits 2`).
    pub fn lists_text(&self) -> String {
        let mut s = String::new();
        if let Some(b) = &self.bundled {
            s.push_str(&format!("bundled = {b}\n"));
        }
        if let Some(l) = &self.last {
            s.push_str(&format!("project = {}\n", l.to_line()));
        }
        for l in &self.recent {
            s.push_str(&format!("recent = {}\n", l.to_line()));
        }
        for l in &self.favourites {
            s.push_str(&format!("favourite = {}\n", l.to_line()));
        }
        s
    }

    /// Which of MPFree's own sounds were put in the library, as the app
    /// last said ([`Browser::set_bundled`]).
    pub fn bundled(&self) -> Option<&str> {
        self.bundled.as_deref()
    }

    /// MPFree's own sounds (version `tag`) are in the library now: kept with
    /// the lists, so they are added once, and not again after the musician
    /// deletes them.
    pub fn set_bundled(&mut self, tag: &str) {
        if self.bundled.as_deref() != Some(tag) {
            self.bundled = Some(tag.to_string());
            self.actions
                .push(BrowseAction::SaveLists(self.lists_text()));
        }
    }

    fn remember(&mut self, l: Loc) {
        // The card comes and goes: what is on it isn't kept in Recent.
        if l.place == Place::Card {
            return;
        }
        self.recent.retain(|r| *r != l);
        self.recent.insert(0, l);
        self.recent.truncate(RECENT);
        self.actions
            .push(BrowseAction::SaveLists(self.lists_text()));
    }

    fn forget(&mut self, l: &Loc) {
        let before = self.recent.len() + self.favourites.len();
        self.recent.retain(|r| !l.contains(r));
        self.favourites.retain(|r| !l.contains(r));
        let last = self.last.take_if(|p| l.contains(p)).is_some();
        if last || self.recent.len() + self.favourites.len() != before {
            self.actions
                .push(BrowseAction::SaveLists(self.lists_text()));
        }
    }

    // ------------------------------------------------------------ moving around

    pub fn go_source(&mut self, i: usize) {
        if i >= SOURCES.len()
            || self
                .pick
                .as_ref()
                .is_some_and(|p| !p.sources().contains(&i))
        {
            return;
        }
        self.source = i;
        self.mode = Mode::Folder;
        if let Source::Place(p) = SOURCES[i] {
            self.folder = match &self.pick {
                Some(pk) if pk.root().place == p => pk.root(),
                _ => Loc::top(p),
            };
        }
        self.top = 0;
        self.selected = None;
        self.entries.clear();
        self.rows.clear();
        self.trash.clear();
        self.modal = Modal::None;
        if SOURCES[i] == Source::Plugins {
            self.actions.push(BrowseAction::Plugins(PluginInput::Shown));
        }
        if SOURCES[i] == Source::Place(Place::Sets) {
            self.sets_reset();
        }
        if SOURCES[i] == Source::Place(Place::Card)
            && matches!(self.card, CardState::Closed | CardState::NotOpened(_))
        {
            self.card = CardState::Opening;
            self.status = None;
            self.actions.push(BrowseAction::OpenCard);
        }
        self.refresh();
    }

    /// The SD card place's top, shown as a tap on it shows it (System
    /// status's Check card, the SD card plan's screen 8d). Not while a
    /// picker is open.
    pub fn show_card_place(&mut self) {
        if let Some(i) = SOURCES
            .iter()
            .position(|s| *s == Source::Place(Place::Card))
        {
            self.go_source(i);
        }
    }

    /// The browser shows again (BROWSE, the folder icon): the SD card
    /// place, if it is the one shown and its card was put away meanwhile,
    /// asks for the card again rather than wait for a tap. A card that
    /// didn't open waits for the tap.
    pub fn shown_again(&mut self) {
        if self.current() == Source::Place(Place::Card) && self.card == CardState::Closed {
            self.card = CardState::Opening;
            self.status = None;
            self.actions.push(BrowseAction::OpenCard);
            self.refresh();
        }
    }

    /// The hint line for the SD card place, while it shows (no picker
    /// open), and for Projects while it lists the card's projects
    /// ([`crate::CARD_PROJECTS_HINT`]): ERASE deletes for good inside the card's MPFree folder open
    /// for saving ([`crate::CARD_SAVES_HINT`], the SD card plan's screen
    /// 3a), and does nothing anywhere else on the card
    /// ([`crate::CARD_HINT`], screen 3b). Save as with Save to has its own
    /// ([`crate::SAVE_TO_HINT`], screen 4a). None elsewhere.
    pub fn card_hint(&self) -> Option<&'static str> {
        if matches!(
            self.modal,
            Modal::Confirm {
                what: Confirm::SaveCardOut(_),
                ..
            }
        ) {
            // Screen 4b's question.
            return Some(crate::CARD_OUT_HINT);
        }
        if matches!(
            self.modal,
            Modal::Confirm {
                what: Confirm::OpenedEarlier(_),
                ..
            }
        ) {
            // Screen 5b's sheet.
            return Some(crate::OPENED_EARLIER_HINT);
        }
        match &self.modal {
            // Screens 8b and 8c.
            Modal::Confirm {
                what: Confirm::CardChecked(_),
                ..
            } => return Some(crate::CARD_CHECKED_HINT),
            Modal::Confirm {
                what: Confirm::RepairCard(_),
                ..
            } => return Some(crate::CARD_OUT_HINT),
            _ => {}
        }
        if matches!(
            self.modal,
            Modal::Keyboard {
                purpose: Purpose::SaveAs(Some(_)),
                ..
            }
        ) {
            // Save as with Save to (screen 4a).
            return Some(crate::SAVE_TO_HINT);
        }
        if self.current() == Source::Place(Place::Projects) && self.lists_card_projects() {
            // Projects with the card's beside the stick's (screen 5a).
            return Some(crate::CARD_PROJECTS_HINT);
        }
        if self.pick.is_some() || self.current() != Source::Place(Place::Card) {
            return None;
        }
        Some(if self.mode == Mode::Folder && self.folder_changes() {
            crate::CARD_SAVES_HINT
        } else {
            crate::CARD_HINT
        })
    }

    /// The Plugins place is the one shown (and no picker is open).
    pub fn plugins_shown(&self) -> bool {
        self.pick.is_none() && self.current() == Source::Plugins
    }

    /// What the Plugins place shows, from the app.
    pub fn set_plugins(&mut self, s: PluginsScreen) {
        self.plugins = s;
    }

    /// The rows the Plugins place's list has room for (the app keeps the
    /// selected one among them).
    pub fn plugin_rows(&self) -> usize {
        self.plugin_rows
    }

    pub fn set_plugin_rows(&mut self, rows: usize) {
        if rows > 0 {
            self.plugin_rows = rows;
        }
    }

    /// The Plugins place's dial, push and buttons go to the app.
    fn send_plugins(&mut self, i: PluginInput) -> bool {
        if self.plugins_shown()
            && matches!(self.modal, Modal::None)
            && self.export_shown().is_none()
        {
            self.actions.push(BrowseAction::Plugins(i));
            return true;
        }
        false
    }

    fn go_folder(&mut self, folder: Loc) {
        self.go_folder_select(folder, None);
    }

    /// Into `folder`, picking the row named `select` once it is listed.
    fn go_folder_select(&mut self, folder: Loc, select: Option<String>) {
        if let Some(i) = SOURCES
            .iter()
            .position(|s| *s == Source::Place(folder.place))
        {
            self.source = i;
        }
        self.select_name = select;
        self.mode = Mode::Folder;
        self.folder = folder;
        self.top = 0;
        self.selected = None;
        self.entries.clear();
        // Not the last folder's rows under this one's name, even if
        // listing it fails.
        self.rows.clear();
        self.refresh();
    }

    /// Up one folder (the - button, Back).
    pub fn back(&mut self) {
        if self.card_out_pick(Some(false)) {
            return;
        }
        if self.send_plugins(PluginInput::Back) || self.send_sets(SetKey::Back) {
            return;
        }
        if self.export_shown().is_some() {
            return self.export_input(ExportInput::Close);
        }
        if let Mode::Versions(l, _) = &self.mode {
            self.select_name = Some(l.name().to_string());
        }
        if self.mode != Mode::Folder {
            self.mode = Mode::Folder;
            self.top = 0;
            self.status = None;
            return self.refresh();
        }
        // The preset picker's places are lists of presets: at the top of
        // one, - goes to the place before it (Factory, Yours ...).
        if self.preset_pick() && (self.at_pick_root() || !self.current_source().is_place()) {
            return self.dial_places(-1);
        }
        if self.at_pick_root() {
            return;
        }
        if let Some(parent) = self.folder.parent() {
            if self.current_source().is_place() {
                let name = self.folder.name().to_string();
                self.go_folder(parent);
                self.select_name = Some(name);
            }
        }
    }

    /// Into the selected folder (the + button).
    pub fn enter(&mut self) {
        if self.card_out_pick(Some(true)) {
            return;
        }
        if self.send_plugins(PluginInput::Enter) || self.send_sets(SetKey::Enter) {
            return;
        }
        let row = self.selected_row().cloned();
        if let Some(r) = &row {
            // A kit is a folder too: + shows its sounds one by one.
            if matches!(r.kind, Kind::Folder | Kind::Kit) && r.trash_id.is_none() {
                if let Some(l) = r.loc.clone() {
                    self.go_folder(l);
                }
                return;
            }
        }
        // In the preset picker, + on a preset goes to the next place.
        if self.preset_pick() {
            self.dial_places(1);
        }
    }

    /// The preset picker shows.
    fn preset_pick(&self) -> bool {
        matches!(self.pick, Some(Pick::Preset { .. }))
    }

    /// The data dial: moves the selection.
    pub fn dial(&mut self, delta: i32) {
        // Screen 4b: the wheel picks Cancel or Save on the USB stick.
        if self.card_out_pick(if delta > 0 { Some(true) } else { Some(false) }) {
            return;
        }
        if self.pick.is_none() {
            if let Some(p) = self.export.as_mut() {
                // The panel's bar count, while it is ready.
                if p.phase == ExportPhase::Ready {
                    p.step_bars(delta);
                }
                return;
            }
        }
        if self.send_plugins(PluginInput::Dial(delta)) || self.send_sets(SetKey::Dial(delta)) {
            return;
        }
        if !matches!(self.modal, Modal::None) || self.rows.is_empty() {
            return;
        }
        let n = self.rows.len() as i32;
        let s = self
            .selected
            .map_or(0, |s| s as i32 + delta)
            .clamp(0, n - 1) as usize;
        if Some(s) != self.selected {
            self.selected = Some(s);
            self.keep_in_view();
            self.on_select(true);
        }
    }

    /// SHIFT + the data dial: moves through the places.
    pub fn dial_places(&mut self, delta: i32) {
        let shown = self.shown_sources();
        let at = shown.iter().position(|s| *s == self.source).unwrap_or(0) as i32;
        let i = (at + delta).rem_euclid(shown.len() as i32) as usize;
        self.go_source(shown[i]);
    }

    fn at_pick_root(&self) -> bool {
        self.pick.as_ref().is_some_and(|p| p.root() == self.folder)
    }

    fn shown_sources(&self) -> Vec<usize> {
        match &self.pick {
            Some(p) => p.sources(),
            None => (0..SOURCES.len()).collect(),
        }
    }

    // ------------------------------------------------------------ pickers

    /// Opens the browser as a focused picker (see [`Pick`]). The full
    /// browser's place and folder come back when it closes.
    pub fn open_picker(&mut self, p: Pick) {
        if self.pick.is_none() {
            self.before_pick = Some((self.source, self.folder.clone(), self.filter));
        }
        let root = p.root();
        self.pick = Some(p);
        self.tried = false;
        self.filter = Filter::All;
        self.modal = Modal::None;
        self.status = None;
        self.go_folder(root);
    }

    /// Opens the preset picker for `engine` (its folder under
    /// Instruments). Factory lists `factory`, the engine's own presets as
    /// the Synth tab lists them; Yours the musician's. It opens where `now`
    /// is, picked: on Factory for one of the engine's own, else on Yours.
    /// Turning tries each preset ([`BrowseAction::TryFactoryPreset`],
    /// [`BrowseAction::TryPreset`]); Cancel puts `now` back.
    pub fn open_preset_picker(&mut self, engine: &str, factory: Vec<String>, now: PresetNow) {
        let p = Pick::Preset {
            engine: engine.to_string(),
        };
        if self.pick.is_none() {
            self.before_pick = Some((self.source, self.folder.clone(), self.filter));
        }
        let root = p.root();
        self.pick = Some(p);
        self.tried = false;
        self.filter = Filter::All;
        self.modal = Modal::None;
        self.status = None;
        self.presets = factory;
        let at = now.factory.filter(|i| *i < self.presets.len());
        let name = now.name.clone();
        self.preset_now = now;
        match at {
            Some(i) => {
                // Yours opens on the engine's folder from here.
                self.folder = root;
                let factory = SOURCES
                    .iter()
                    .position(|s| *s == Source::Factory)
                    .expect("Factory is a place");
                self.go_source(factory);
                self.selected = Some(i);
                self.keep_in_view();
            }
            None => self.go_folder_select(root, Some(name)),
        }
    }

    /// The answer to [`BrowseAction::SavePresetRequested`]: saves `text`
    /// (the synth's sound as preset text for `engine`) as `name` among the
    /// musician's presets. A name already there asks before replacing it.
    pub fn save_preset(&mut self, engine: &str, name: &str, text: String) {
        self.send_preset(engine.to_string(), name.to_string(), text, false);
    }

    fn send_preset(&mut self, engine: String, name: String, text: String, replace: bool) {
        self.saving_preset = Some((engine.clone(), name.clone(), text.clone()));
        self.send(Job::SavePreset {
            engine,
            name,
            text,
            replace,
        });
    }

    /// Setup's Save to browser (layout spec 4o): saves `text`, one of the
    /// XY pad's layouts as the app writes it, as `name` in
    /// Instruments › [`XY_FOLDER`]. One saved before under that name goes
    /// to the Trash first, so it can be put back. Answered with
    /// [`BrowseAction::XyLayoutSaved`] or
    /// [`BrowseAction::XyLayoutNotSaved`].
    pub fn save_xy_layout(&mut self, name: &str, text: String) {
        self.saving_xy = Some(name.to_string());
        self.send(Job::SavePreset {
            engine: XY_FOLDER.to_string(),
            name: name.to_string(),
            text,
            replace: true,
        });
    }

    /// The synth's sound couldn't be had for saving (why).
    pub fn preset_not_saved(&mut self, why: &str) {
        self.status = Some((format!("The preset wasn't saved: {why}"), true));
    }

    /// The picker open, if any.
    pub fn picking(&self) -> Option<&Pick> {
        self.pick.as_ref()
    }

    /// Cancel (or BROWSE, or the app closing it): nothing is loaded, and a
    /// tried preset is taken back.
    pub fn cancel_picker(&mut self) {
        if self.pick.is_some() {
            if self.tried {
                self.actions.push(BrowseAction::RevertPreset);
            }
            self.close_pick(false);
        }
    }

    fn close_pick(&mut self, loaded: bool) {
        self.pick = None;
        self.tried = false;
        self.modal = Modal::None;
        self.actions.push(BrowseAction::PickerClosed { loaded });
        if let Some((source, folder, filter)) = self.before_pick.take() {
            self.filter = filter;
            if matches!(SOURCES[source], Source::Place(_)) {
                self.go_folder(folder);
            } else {
                self.go_source(source);
            }
        }
    }

    /// The app says whether the work in progress has changed since it was
    /// last saved or opened (opening a project over it then asks first).
    pub fn set_unsaved(&mut self, unsaved: bool) {
        self.unsaved = unsaved;
    }

    /// How long the library took to read the project last opened, read
    /// once: the app's line for the open starts with it (live shows A4).
    pub fn take_open_read(&mut self) -> Option<std::time::Duration> {
        self.open_read.take()
    }

    /// The app says an open has landed (the engines hold the project):
    /// nothing is unsaved then, unless it was autosave's project, whose
    /// work is still to be saved as a project of the musician's.
    pub fn open_landed(&mut self) {
        self.unsaved = std::mem::take(&mut self.recovering);
        self.before_open = None;
    }

    /// A project read and checked goes in: the browser takes it as the
    /// project worked on and hands the parts to the app. `what_reads`: the
    /// musician chose Open what reads, and `left_out` is what it leaves
    /// out (a save then goes beside it). `unchecked`: it has no manifest
    /// yet, so its files weren't checked first, which the status line says.
    fn accept_open(
        &mut self,
        loc: Loc,
        snap: Snapshot,
        what_reads: bool,
        left_out: Vec<String>,
        unchecked: bool,
    ) {
        let mut before = self.as_before_open();
        let at_start = std::mem::take(&mut self.opening_last);
        before.at_start = at_start;
        self.unchecked_last = None;
        self.before_open = Some(before);
        let name = loc.name();
        self.status = Some((
            if what_reads {
                format!("Opened what reads of {name}: saving puts it in a new project beside it")
            } else if unchecked {
                format!(
                    "Opened {name}. Its files weren\u{2019}t checked first: it has no list of them yet (saving it makes one)"
                )
            } else {
                format!("Opened {name}")
            },
            false,
        ));
        self.project = Some(loc.clone());
        self.last = Some(loc.clone());
        self.created = snap.meta.created;
        self.unsaved = false;
        self.left_out = left_out;
        self.remember(loc.clone());
        self.actions.push(BrowseAction::ProjectOpened {
            loc,
            snap,
            what_reads,
        });
        // Opened at start (Prefs > At start), a picker opened meanwhile
        // stays where it is.
        if self.pick.is_some() && !at_start {
            self.close_pick(true);
        }
    }

    /// A project that can't open whole (`why`, in a few words): asks
    /// whether to open what reads, with nothing changed meanwhile. At
    /// start no one is there to ask, so it isn't opened and the app hears
    /// why ([`BrowseAction::LastNotOpened`]).
    fn ask_what_reads(
        &mut self,
        loc: Loc,
        snap: Snapshot,
        why: String,
        left_out: Vec<String>,
        fell_back: Option<mpfree_library::FellBack>,
    ) {
        let name = loc.name().to_string();
        if std::mem::take(&mut self.opening_last) {
            let line = format!(
                "Didn\u{2019}t open {name}: {why}. Open it from Projects to open what reads"
            );
            self.actions.push(BrowseAction::LastNotOpened(line.clone()));
            self.status = Some((line, true));
            return;
        }
        self.status = Some((format!("{name} can\u{2019}t open whole: {why}"), true));
        self.modal = Modal::Confirm {
            text: format!(
                "{name} can\u{2019}t open whole: {why}. Open what reads? Saving it then goes into a new project beside it, so {name} stays as it is"
            ),
            what: Confirm::OpenWhatReads(Box::new(OpenAsk {
                loc,
                snap,
                left_out,
                fell_back,
            })),
        };
    }

    /// The app found that the project just opened would leave things out
    /// (an effect or instrument this stick can't make: `left_out`), so
    /// nothing of it went in. What the open changed here goes back, as
    /// for [`Browser::open_refused`], and the musician is asked whether to
    /// open what reads (live shows A1).
    pub fn open_would_leave_out(&mut self, loc: Loc, snap: Snapshot, left_out: Vec<String>) {
        let at_start = self.before_open.as_ref().is_some_and(|b| b.at_start);
        self.put_back_before_open();
        self.opening_last = at_start;
        let why = match left_out.as_slice() {
            [] => "something of it can\u{2019}t be made here".to_string(),
            [one] => format!("it would leave out {one}"),
            [one, rest @ ..] => format!("it would leave out {one} and {} more", rest.len()),
        };
        // Opened with what reads, the app finds the same again and adds
        // it to the list itself.
        self.ask_what_reads(loc, snap, why, Vec::new(), None);
    }

    fn as_before_open(&self) -> BeforeOpen {
        BeforeOpen {
            project: self.project.clone(),
            last: self.last.clone(),
            created: self.created,
            unsaved: self.unsaved,
            recovering: self.recovering,
            recent: self.recent.clone(),
            left_out: self.left_out.clone(),
            at_start: false,
        }
    }

    /// The app refused the project just opened
    /// ([`BrowseAction::ProjectOpened`]): it was saved by a newer MPFree,
    /// or a part of it can't be read, so nothing of it went in. Where
    /// SHIFT + BROWSE saves, the project Prefs > At start opens, Recent and
    /// the unsaved mark go back to what they were, so the project still
    /// open can't be saved over the refused one; the status line says
    /// `line`.
    pub fn open_refused(&mut self, line: String) {
        self.put_back_before_open();
        self.status = Some((line, true));
    }

    /// What an open changed here goes back ([`BeforeOpen`]).
    fn put_back_before_open(&mut self) {
        if let Some(b) = self.before_open.take() {
            let lists = b.recent != self.recent || b.last != self.last;
            self.project = b.project;
            self.last = b.last;
            self.created = b.created;
            self.unsaved = b.unsaved;
            self.recovering = b.recovering;
            self.recent = b.recent;
            self.left_out = b.left_out;
            if lists {
                self.actions
                    .push(BrowseAction::SaveLists(self.lists_text()));
            }
        }
    }

    /// The dial's push: open a folder or project, load anything else, or
    /// answer the question on screen.
    pub fn push(&mut self) {
        if let Some(p) = self.export_shown() {
            let i = match p.phase {
                ExportPhase::Ready => ExportInput::Start,
                ExportPhase::Running { .. } => return,
                ExportPhase::Done { .. } | ExportPhase::Stopped(_) => ExportInput::Close,
            };
            return self.export_input(i);
        }
        match &self.modal {
            // Screens 4b and 5b: the button the wheel picked.
            Modal::Confirm { what, .. } if what.pick().is_some() => {
                let yes = what.pick() == Some(true);
                return self.input(if yes {
                    Input::ConfirmYes
                } else {
                    Input::ConfirmNo
                });
            }
            Modal::Confirm { .. } => return self.input(Input::ConfirmYes),
            Modal::Keyboard { .. } => return self.input(Input::Key(Key::Done)),
            Modal::None => {}
        }
        if self.send_plugins(PluginInput::Push) || self.send_sets(SetKey::Push) {
            return;
        }
        let Some(r) = self.selected_row().cloned() else {
            return;
        };
        match r.kind {
            _ if r.trash_id.is_some() => {}
            Kind::Folder | Kind::Project => self.button(Button::Open),
            _ => self.button(Button::Load),
        }
    }

    /// A tap on row `r`'s star: a favourite, or no longer one.
    fn toggle_star(&mut self, r: usize) {
        let Some(loc) = self.rows.get(r).and_then(|row| {
            (row.trash_id.is_none() && row.version.is_none())
                .then(|| row.loc.clone())
                .flatten()
        }) else {
            return;
        };
        if loc.place == Place::Card {
            self.status = Some((
                "Things on the SD card can't be starred: copy it into the library first".into(),
                false,
            ));
            return;
        }
        let now = if let Some(i) = self.favourites.iter().position(|f| *f == loc) {
            self.favourites.remove(i);
            false
        } else {
            self.favourites.push(loc.clone());
            true
        };
        self.status = Some((
            if now {
                format!("Starred {}: it is in Favourites", loc.name())
            } else {
                format!("{} is no longer in Favourites", loc.name())
            },
            false,
        ));
        self.actions
            .push(BrowseAction::SaveLists(self.lists_text()));
        self.rebuild();
    }

    /// PLAY while the browser is open: hear the selected sound.
    pub fn play(&mut self) {
        if let Some(Row {
            kind: Kind::Audio(_),
            loc: Some(loc),
            ..
        }) = self.selected_row().cloned()
        {
            if let Ok(path) = self.library().file_path(&loc) {
                self.actions.push(BrowseAction::Audition { path });
            }
        }
    }

    /// ERASE while the browser is open: Delete (asks first).
    pub fn erase(&mut self) {
        if self.plugins_shown() || self.send_sets(SetKey::Erase) {
            return;
        }
        self.button(Button::Delete);
    }

    /// The list was given this many rows of room by the widget.
    pub fn set_visible(&mut self, rows: usize) {
        if rows > 0 && rows != self.visible {
            self.visible = rows;
            self.keep_in_view();
        }
    }

    // ------------------------------------------------------------ input

    pub fn input(&mut self, i: Input) {
        // A finger off the pad map lets go of the pad it pressed, whatever
        // came up or turned since.
        if let Input::MapPad { down: false, .. } = i {
            if let Some(p) = self.map_down.take() {
                self.actions.push(BrowseAction::PadPress {
                    pad: p,
                    down: false,
                });
            }
            return;
        }
        // The Export panel, over everything, takes only its own touches.
        match (self.export_shown().is_some(), &i) {
            (true, Input::Export(e)) => return self.export_input(*e),
            (true, _) | (false, Input::Export(_)) => return,
            (false, _) => {}
        }
        if !matches!(self.modal, Modal::None)
            && !matches!(
                i,
                Input::Key(_) | Input::ConfirmYes | Input::ConfirmNo | Input::SaveTo(_)
            )
        {
            return;
        }
        match i {
            Input::Source(s) => self.go_source(s),
            Input::Row(r) if r < self.rows.len() => {
                // A folder opens with one tap (Jay, 16 Nov: no Open button);
                // anything else is picked first (heard, if a sound) and a
                // second tap opens or loads it, as the dial's push does.
                let folder = self.rows[r].kind == Kind::Folder && self.rows[r].trash_id.is_none();
                if self.selected == Some(r) || folder {
                    self.selected = Some(r);
                    self.push();
                } else {
                    self.selected = Some(r);
                    self.keep_in_view();
                    self.on_select(true);
                }
            }
            Input::Row(_) => {}
            Input::Star(r) => self.toggle_star(r),
            Input::Scroll(d) => {
                let max = self.rows.len().saturating_sub(self.visible.max(1)) as i32;
                self.top = (self.top as i32 + d).clamp(0, max.max(0)) as usize;
            }
            Input::Back => self.back(),
            Input::Filter(f) => {
                self.filter = f;
                self.rebuild();
            }
            Input::Button(b) => self.button(b),
            Input::Key(k) => self.key(k),
            Input::SaveTo(card) => {
                if let Modal::Keyboard {
                    purpose: Purpose::SaveAs(Some(to)),
                    ..
                } = &mut self.modal
                {
                    to.card = card;
                }
            }
            Input::ConfirmYes => self.confirm(true),
            Input::ConfirmNo => self.confirm(false),
            Input::Search => {
                self.modal = Modal::Keyboard {
                    purpose: Purpose::Search,
                    title: "Search the library for".into(),
                    text: match &self.mode {
                        Mode::Found(q, _) => q.clone(),
                        _ => String::new(),
                    },
                    shift: false,
                };
            }
            Input::Sort => {
                self.sort = match self.sort {
                    Sort::Name => Sort::Newest,
                    Sort::Newest => Sort::Name,
                };
                self.rebuild();
            }
            Input::Export(_) => {}
            Input::Plugins(PluginInput::Search) => {
                self.modal = Modal::Keyboard {
                    purpose: Purpose::PluginSearch,
                    title: "Look for a plugin".into(),
                    text: self.plugins.search.clone().unwrap_or_default(),
                    shift: false,
                };
            }
            Input::Plugins(p) => {
                self.send_plugins(p);
            }
            Input::Sets(i) => self.sets_input(i),
            Input::MapPad { pad, .. } => {
                let p = self.map_bank * 16 + pad;
                if pad < 16 && self.pad_map.as_ref().is_some_and(|m| p < m.pads.len()) {
                    if let Some(q) = self.map_down.replace(p) {
                        self.actions.push(BrowseAction::PadPress {
                            pad: q,
                            down: false,
                        });
                    }
                    self.actions
                        .push(BrowseAction::PadPress { pad: p, down: true });
                }
            }
            Input::MapBank(d) => {
                let banks = self.map_banks() as i32;
                self.map_bank = (self.map_bank as i32 + d).rem_euclid(banks) as usize;
            }
        }
    }

    /// A button that works on the selected row, with none selected: say so
    /// in place rather than do nothing (Jay, 13 Nov).
    fn pick_first(&mut self, b: Button) {
        self.status = Some((
            format!("Pick something in the list first, then {}", b.label()),
            false,
        ));
    }

    fn button(&mut self, b: Button) {
        if self.pick.as_ref().is_some_and(|p| !p.allows(b)) {
            return;
        }
        match b {
            Button::EjectCard if matches!(self.card, CardState::Open { .. }) => {
                self.actions.push(BrowseAction::EjectCard);
                return;
            }
            Button::UseCardAgain if matches!(self.card, CardState::Ejected { .. }) => {
                self.card = CardState::Opening;
                self.status = None;
                self.actions.push(BrowseAction::OpenCard);
                self.refresh();
                return;
            }
            Button::CheckCard
                if matches!(
                    self.card,
                    CardState::Open {
                        unclean: Some(_),
                        ..
                    }
                ) =>
            {
                self.actions.push(BrowseAction::CheckCard);
                return;
            }
            Button::EjectCard | Button::UseCardAgain | Button::CheckCard => return,
            _ => {}
        }
        let row = self.selected_row().cloned();
        let loc = row.as_ref().and_then(|r| r.loc.clone());
        // On the SD card only its MPFree folder changes, while the card is
        // open for saving (the SD card plan's B3): nothing elsewhere on it
        // is renamed, moved or deleted (ERASE included), nothing is made
        // there, and the MPFree folder itself stays as it is.
        let in_folder = self.current() == Source::Place(Place::Card) && self.mode == Mode::Folder;
        let on_card = loc.as_ref().map_or(in_folder, |l| l.place == Place::Card);
        let changes = match b {
            Button::NewFolder | Button::Paste => self.folder_changes(),
            _ => loc.as_ref().is_some_and(|l| self.can_rename(l)),
        };
        if on_card
            && !changes
            && matches!(
                b,
                Button::Delete | Button::Rename | Button::Cut | Button::NewFolder | Button::Paste
            )
        {
            let what = loc
                .as_ref()
                .filter(|l| l.names().len() > 1 || l.name() != mpfree_library::CARD_FOLDER)
                .map(|l| l.name().to_string());
            self.status = Some((
                if !self.library().card_saves() {
                    "The SD card is read only: nothing on it changes. Copy puts a thing in the library."
                        .into()
                } else if loc
                    .as_ref()
                    .is_some_and(|l| l.names() == [mpfree_library::CARD_FOLDER])
                    && !matches!(b, Button::NewFolder | Button::Paste)
                {
                    "The card's MPFree folder stays as it is: what's in it can change.".into()
                } else if let Some(name) = what {
                    format!(
                        "Only the card's MPFree folder can be changed. Copy puts \u{201c}{name}\u{201d} in your library or in MPFree."
                    )
                } else {
                    "Only the card's MPFree folder can be changed.".into()
                },
                false,
            ));
            return;
        }
        // An earlier save's row stands for the project's folder: only
        // opening it means anything (never Delete, Rename ... on the project).
        if let Some(id) = row.as_ref().and_then(|r| r.version.clone()) {
            if let (Button::Open | Button::Load, Some(loc)) = (b, loc) {
                if self.unsaved {
                    self.modal = Modal::Confirm {
                        text: format!(
                            "Unsaved changes. Open the save of \u{201c}{}\u{201d} from {} anyway?",
                            loc.name(),
                            row.as_ref().map_or(String::new(), |r| when(r.modified))
                        ),
                        what: Confirm::OpenVersion(loc, id),
                    };
                } else {
                    self.send(Job::OpenVersion(loc, id));
                }
            }
            return;
        }
        match b {
            // Answered above.
            Button::EjectCard | Button::UseCardAgain | Button::CheckCard => {}
            Button::Cancel => self.cancel_picker(),
            Button::Save => self.actions.push(BrowseAction::SaveRequested),
            Button::SaveKit => {
                if self.folder.place == Place::Kits && self.current_source().is_place() {
                    self.actions.push(BrowseAction::SaveKitRequested);
                    self.kit_into = Some(self.folder.clone());
                    self.status = Some(("Saving the kit…".into(), false));
                }
            }
            Button::Export => self.actions.push(BrowseAction::ExportAsked),
            Button::SavePreset => {
                if let Some(Pick::Preset { engine }) = &self.pick {
                    self.modal = Modal::Keyboard {
                        title: format!("Save preset \u{b7} it goes in Yours, for {engine}"),
                        purpose: Purpose::SavePreset(engine.clone()),
                        text: self.preset_now.name.clone(),
                        shift: false,
                    };
                }
            }
            Button::SaveAs => self.save_as(now_utc()),
            Button::NewProject => {
                if self.unsaved {
                    self.modal = Modal::Confirm {
                        text: "Unsaved changes. Start a new, empty project anyway?".into(),
                        what: Confirm::NewProject,
                    };
                } else {
                    self.start_new_project();
                }
            }
            Button::Versions => {
                let Some(r) = row else {
                    return self.pick_first(b);
                };
                let Some(loc) = loc.filter(|_| r.kind == Kind::Project) else {
                    return;
                };
                self.show_versions(loc);
            }
            Button::Load | Button::LoadToPad => {
                let to_pad = b == Button::LoadToPad;
                let Some(r) = row else {
                    return self.pick_first(b);
                };
                if let (Some(index), Some(Pick::Preset { engine }), Kind::Preset) =
                    (r.factory, &self.pick, r.kind)
                {
                    self.actions.push(BrowseAction::LoadFactoryPreset {
                        engine: engine.clone(),
                        index,
                    });
                    self.status = Some((format!("Loaded {}", r.name), false));
                    self.close_pick(true);
                    return;
                }
                if let Some(index) = r.factory {
                    self.actions
                        .push(BrowseAction::LoadFactoryKit { index, to_pad });
                    self.status = Some((format!("Loading {}", r.name), false));
                    return;
                }
                let Some(loc) = loc else { return };
                match r.kind {
                    Kind::Project | Kind::Folder => self.button(Button::Open),
                    Kind::Audio(_) | Kind::Kit | Kind::Preset => {
                        let path = if r.kind == Kind::Kit {
                            self.library().kit_path(&loc)
                        } else {
                            self.library().file_path(&loc)
                        };
                        let Ok(path) = path else {
                            // Which button asked, so Load to pad after Load
                            // says something new.
                            self.status =
                                Some((format!("{}: {} is not there", b.label(), r.name), true));
                            return;
                        };
                        self.actions.push(match (r.kind, to_pad) {
                            (Kind::Kit, _) => BrowseAction::LoadKit {
                                loc: loc.clone(),
                                path,
                            },
                            (Kind::Preset, _) => BrowseAction::LoadPreset {
                                loc: loc.clone(),
                                path,
                                engine: preset_engine(&loc),
                            },
                            (_, true) => BrowseAction::LoadToPad {
                                loc: loc.clone(),
                                path,
                            },
                            _ => BrowseAction::LoadSample {
                                loc: loc.clone(),
                                path,
                            },
                        });
                        self.status = Some((
                            if r.kind == Kind::Kit {
                                match &self.kit_target {
                                    Some(t) => format!("Loading the kit {} on {t}", r.name),
                                    None => format!("Loading the kit {}", r.name),
                                }
                            } else if to_pad {
                                format!("{}: hit a pad to put it there", r.name)
                            } else if let Some(pad) = &self.pad_target {
                                format!("Loaded {} on {pad}", r.name)
                            } else {
                                format!("Loaded {}", r.name)
                            },
                            false,
                        ));
                        self.remember(loc);
                        if self.pick.is_some() {
                            self.close_pick(true);
                        }
                    }
                    Kind::Midi => {
                        let Ok(path) = self.library().file_path(&loc) else {
                            self.status =
                                Some((format!("{}: {} is not there", b.label(), r.name), true));
                            return;
                        };
                        self.actions.push(BrowseAction::LoadMidi {
                            loc: loc.clone(),
                            path,
                        });
                        self.status = Some((format!("Loading {} as clips", r.name), false));
                        self.remember(loc);
                    }
                    _ => self.status = Some((format!("{} is not a sound", r.name), true)),
                }
            }
            Button::MakePhrase => {
                let Some(r) = row.filter(|r| r.kind == Kind::Midi) else {
                    return;
                };
                let Some(loc) = loc else {
                    return;
                };
                let Ok(path) = self.library().file_path(&loc) else {
                    self.status = Some((format!("Make a phrase: {} is not there", r.name), true));
                    return;
                };
                self.actions.push(BrowseAction::MakePhrase {
                    loc: loc.clone(),
                    path,
                });
                self.status = Some((format!("Reading {} for a phrase", r.name), false));
            }
            Button::NewTrackSound => {
                let (Some(r), Some(Pick::Preset { engine })) = (row, &self.pick) else {
                    return;
                };
                if r.kind != Kind::Preset {
                    return;
                }
                let from = match (r.factory, &loc) {
                    (Some(i), _) => PresetFrom::Factory(i),
                    (None, Some(l)) => match self.library().file_path(l) {
                        Ok(path) => PresetFrom::File(path),
                        Err(_) => {
                            self.status =
                                Some((format!("{}: {} is not there", b.label(), r.name), true));
                            return;
                        }
                    },
                    (None, None) => return,
                };
                let engine = engine.clone();
                if self.tried {
                    self.actions.push(BrowseAction::RevertPreset);
                }
                self.actions.push(BrowseAction::NewTrackWithPreset {
                    engine,
                    name: r.name.clone(),
                    from,
                });
                self.status = Some((format!("A new track for {}", r.name), false));
                if let Some(l) = loc {
                    self.remember(l);
                }
                self.close_pick(true);
            }
            Button::NewTrack => {
                let Some(r) = row.filter(|r| r.kind == Kind::Kit) else {
                    return;
                };
                let Some(loc) = loc else { return };
                let Ok(path) = self.library().kit_path(&loc) else {
                    self.status = Some((format!("{}: {} is not there", b.label(), r.name), true));
                    return;
                };
                self.actions.push(BrowseAction::NewTrackWithKit {
                    loc: loc.clone(),
                    path,
                });
                self.status = Some((format!("A new track for the kit {}", r.name), false));
                self.remember(loc);
            }
            Button::Open => {
                let Some(r) = row else {
                    return self.pick_first(b);
                };
                let Some(loc) = loc else { return };
                match r.kind {
                    Kind::Folder => self.go_folder(loc),
                    Kind::Project if self.unsaved => {
                        self.modal = Modal::Confirm {
                            text: format!(
                                "Unsaved changes. Open \u{201c}{}\u{201d} anyway?",
                                r.name
                            ),
                            what: Confirm::Open(loc),
                        };
                    }
                    Kind::Project => self.send(Job::OpenProject(loc)),
                    _ => self.button(Button::Load),
                }
            }
            Button::Audition => {
                self.audition = !self.audition;
                if self.audition {
                    self.play();
                } else {
                    self.actions.push(BrowseAction::StopAudition);
                }
            }
            Button::Favourite => {
                let Some(loc) = loc else { return };
                if let Some(i) = self.favourites.iter().position(|f| *f == loc) {
                    self.favourites.remove(i);
                } else {
                    self.favourites.push(loc);
                }
                self.actions
                    .push(BrowseAction::SaveLists(self.lists_text()));
                self.rebuild();
            }
            Button::Rename => {
                let Some(loc) = loc else { return };
                self.modal = Modal::Keyboard {
                    title: format!("Rename {}", loc.name()),
                    text: loc.name().to_string(),
                    purpose: Purpose::Rename(loc),
                    shift: false,
                };
            }
            Button::NewFolder => {
                if self.folder_changes() {
                    self.modal = Modal::Keyboard {
                        title: format!("New folder in {}", self.folder.display()),
                        text: "New folder".into(),
                        purpose: Purpose::NewFolder(self.folder.clone()),
                        shift: false,
                    };
                }
            }
            Button::CopyToStick => {
                let Some(loc) = loc.filter(|l| l.place == Place::Card) else {
                    return;
                };
                self.status = Some((
                    format!(
                        "Copying \u{201c}{}\u{201d} to the USB stick\u{2026}",
                        loc.name()
                    ),
                    false,
                ));
                self.to_stick = Some(loc.name().to_string());
                self.send(Job::Copy {
                    from: loc,
                    to: Loc::top(Place::Projects),
                });
            }
            Button::Copy | Button::Cut => {
                let Some(loc) = loc else { return };
                self.status = Some((
                    format!(
                        "{} {}: go to a folder and press Paste",
                        if b == Button::Copy { "Copied" } else { "Cut" },
                        loc.name()
                    ),
                    false,
                ));
                self.clip = Some(if b == Button::Copy {
                    Clip::Copy(loc)
                } else {
                    Clip::Cut(loc)
                });
            }
            Button::Paste => {
                if !self.folder_changes() || self.mode != Mode::Folder {
                    return;
                }
                let to = self.folder.clone();
                self.card_paste = (to.place == Place::Card).then(|| to.clone());
                match self.clip.take() {
                    Some(Clip::Copy(from)) => {
                        self.send(Job::Copy {
                            from: from.clone(),
                            to,
                        });
                        self.clip = Some(Clip::Copy(from));
                    }
                    Some(Clip::Cut(from)) => {
                        let moved_to = to.join(from.name()).ok();
                        if self.favourites.contains(&from) || self.recent.contains(&from) {
                            if let Some(n) = moved_to {
                                for l in self.favourites.iter_mut().chain(self.recent.iter_mut()) {
                                    if *l == from {
                                        *l = n.clone();
                                    }
                                }
                                self.actions
                                    .push(BrowseAction::SaveLists(self.lists_text()));
                            }
                        }
                        self.send(Job::Move { from, to });
                    }
                    None => {}
                }
            }
            Button::Delete => {
                let Some(r) = row else {
                    return self.pick_first(b);
                };
                let Some(loc) = loc else { return };
                if r.factory.is_some() || r.trash_id.is_some() {
                    return;
                }
                if loc.place == Place::Card {
                    self.modal = Modal::Confirm {
                        text: format!("Delete \u{201c}{}\u{201d} for good?", r.name),
                        what: Confirm::DeleteForGood(loc),
                    };
                    return;
                }
                self.modal = Modal::Confirm {
                    text: format!("Move \u{201c}{}\u{201d} to the Trash?", r.name),
                    what: Confirm::Delete(loc),
                };
            }
            Button::Restore => {
                if let Some(id) = row.and_then(|r| r.trash_id) {
                    self.send(Job::Restore(id));
                }
            }
            Button::EmptyTrash => {
                if !self.trash.is_empty() {
                    let total = self.trash.len();
                    self.modal = Modal::Confirm {
                        text: format!(
                            "Delete the {total} item{} in the Trash for good?",
                            if total == 1 { "" } else { "s" }
                        ),
                        what: Confirm::EmptyTrash,
                    };
                }
            }
        }
    }

    fn confirm(&mut self, yes: bool) {
        let Modal::Confirm { what, .. } = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        if let (false, Confirm::OpenWhatReads(a)) = (yes, &what) {
            self.status = Some((
                format!(
                    "Didn\u{2019}t open {}. The project you had open is unchanged",
                    a.loc.name()
                ),
                false,
            ));
        }
        if let (false, Confirm::SaveCardOut(_)) = (yes, &what) {
            self.saving_beside = None;
            if let Some((loc, ..)) = self.card_out_save.take() {
                self.status = Some((
                    format!(
                        "{} wasn't saved: it is on the SD card. Put the card back in, or save it on the USB stick",
                        loc.name()
                    ),
                    false,
                ));
            }
        }
        if let (false, Confirm::OpenedEarlier(a)) = (yes, &what) {
            // Screen 5b's Earlier saves: the project's saves, the one that
            // didn't check among them.
            self.show_versions(a.loc.clone());
        }
        if let (false, Confirm::CardChecked(_)) = (yes, &what) {
            self.status = Some((
                "The SD card stays read only: Check card checks it again".into(),
                false,
            ));
        }
        if let (false, Confirm::RepairCard(_)) = (yes, &what) {
            self.status = Some((
                "The SD card wasn\u{2019}t repaired: it stays read only".into(),
                false,
            ));
        }
        if let (false, Confirm::ReplacePreset { name, .. }) = (yes, &what) {
            self.status = Some((
                format!("{name} wasn't saved: Save preset again with another name"),
                false,
            ));
        }
        if yes {
            match what {
                Confirm::Delete(loc) => {
                    if self.clip.as_ref().is_some_and(|c| match c {
                        Clip::Copy(l) | Clip::Cut(l) => loc.contains(l),
                    }) {
                        self.clip = None;
                    }
                    self.send(Job::Delete(loc));
                }
                Confirm::DeleteForGood(loc) => {
                    if self.clip.as_ref().is_some_and(|c| match c {
                        Clip::Copy(l) | Clip::Cut(l) => loc.contains(l),
                    }) {
                        self.clip = None;
                    }
                    self.send(Job::DeleteForGood(loc));
                }
                Confirm::EmptyTrash => self.send(Job::EmptyTrash),
                Confirm::SaveCardOut(_) => self.save_card_out_on_stick(),
                Confirm::OpenedEarlier(_) => {}
                // Screen 8b's Repair…: screen 8c asks first, on Cancel.
                Confirm::CardChecked(_) => {
                    self.modal = Modal::Confirm {
                        text: "Repair the SD card?".into(),
                        what: Confirm::RepairCard(false),
                    };
                }
                Confirm::RepairCard(_) => self.actions.push(BrowseAction::RepairCard),
                Confirm::Open(loc) => self.send(Job::OpenProject(loc)),
                Confirm::PlaySet(loc, set) => {
                    self.actions.push(BrowseAction::PlaySet { loc, set: *set })
                }
                Confirm::OpenVersion(loc, id) => self.send(Job::OpenVersion(loc, id)),
                Confirm::NewProject => self.start_new_project(),
                Confirm::ReplacePreset { engine, name, text } => {
                    self.send_preset(engine, name, text, true)
                }
                Confirm::OpenWhatReads(a) => {
                    let OpenAsk {
                        loc,
                        snap,
                        left_out,
                        fell_back,
                    } = *a;
                    self.accept_open(loc.clone(), snap, true, left_out, false);
                    if let Some(f) = fell_back {
                        self.opened_earlier(loc, f);
                    }
                }
            }
        }
    }

    fn key(&mut self, k: Key) {
        let Modal::Keyboard {
            purpose,
            text,
            shift,
            ..
        } = &mut self.modal
        else {
            return;
        };
        match k {
            Key::Char(c) => {
                if text.chars().count() < purpose.max_len() {
                    text.push(if *shift { c.to_ascii_uppercase() } else { c });
                    *shift = false;
                }
            }
            Key::Space => {
                if !text.is_empty() && text.chars().count() < purpose.max_len() {
                    text.push(' ');
                }
            }
            Key::Backspace => {
                text.pop();
            }
            Key::Shift => *shift = !*shift,
            Key::Cancel => self.modal = Modal::None,
            Key::Done => {
                let name = text.trim().to_string();
                if *purpose == Purpose::PluginSearch {
                    self.modal = Modal::None;
                    self.actions
                        .push(BrowseAction::Plugins(PluginInput::SearchText(name)));
                    return;
                }
                if *purpose == Purpose::Search {
                    if name.is_empty() {
                        return;
                    }
                    self.modal = Modal::None;
                    self.mode = Mode::Found(name.clone(), Vec::new());
                    self.top = 0;
                    self.selected = None;
                    self.rows.clear();
                    self.status = Some((format!("Searching for \u{201c}{name}\u{201d}"), false));
                    self.send(Job::Search(name, MAX_FOUND));
                    return;
                }
                if *purpose == Purpose::SetNotes {
                    self.modal = Modal::None;
                    return self.sets_notes_typed(name);
                }
                if !valid_name(&name) {
                    self.status = Some((
                        "That name can't be used: no / \\ : * ? \" < > |, and not starting with a dot".into(),
                        true,
                    ));
                    return;
                }
                let purpose = purpose.clone();
                self.modal = Modal::None;
                match purpose {
                    Purpose::Rename(loc) => {
                        if loc.name() != name {
                            self.send(Job::Rename { loc, name });
                        }
                    }
                    Purpose::NewFolder(parent) => self.send(Job::NewFolder { parent, name }),
                    Purpose::SaveAs(to) => {
                        // The drive picked: the card's MPFree / Projects,
                        // or the stick's Projects.
                        let top = match to {
                            Some(SaveTo { card: true, .. }) => Library::card_projects(),
                            _ => Loc::top(Place::Projects),
                        };
                        if let Ok(loc) = top.join(&name) {
                            // The name typed is the musician's choice, even
                            // the project's own after an open that left
                            // things out (the name ready to keep was the
                            // one beside it).
                            self.left_out.clear();
                            self.project = Some(loc);
                            self.actions.push(BrowseAction::SaveRequested);
                        }
                    }
                    Purpose::SavePreset(engine) => {
                        self.status = Some((format!("Saving {name}\u{2026}"), false));
                        self.actions
                            .push(BrowseAction::SavePresetRequested { engine, name });
                    }
                    Purpose::NewSet | Purpose::RenameSet(_) => self.sets_named(purpose, name),
                    Purpose::Search | Purpose::PluginSearch | Purpose::SetNotes => {}
                }
            }
        }
    }

    // ------------------------------------------------------------ projects

    /// The project being worked on, if it has been saved or opened.
    pub fn project(&self) -> Option<&Loc> {
        self.project.as_ref()
    }

    /// The project last saved or opened, in this run or an earlier one.
    pub fn last_project(&self) -> Option<&Loc> {
        self.last.as_ref()
    }

    /// Opens the last project (Prefs > At start), as the Projects list
    /// would, without closing a picker opened meanwhile. False when there is
    /// none. It comes as [`BrowseAction::ProjectOpened`], or
    /// [`BrowseAction::LastNotOpened`] if the library can't open it.
    pub fn open_last(&mut self) -> bool {
        let Some(loc) = self.last.clone() else {
            return false;
        };
        self.opening_last = true;
        self.send(Job::OpenProject(loc));
        true
    }

    /// Opens the project at `loc` again with nothing asked (Soundcheck's
    /// end, live shows B2b: the song open before it). It comes as
    /// [`BrowseAction::ProjectOpened`], like an open from Projects.
    pub fn reopen(&mut self, loc: Loc) {
        self.send(Job::OpenProject(loc));
    }

    /// The answer to [`BrowseAction::SaveKitRequested`]: saves the kit the
    /// pads play as a kit folder named `name` (or `name 2` ...) where Save
    /// kit was pressed (the top of Kits if it wasn't). `text` is the
    /// sampler's part for that one kit and `sounds` the files it names.
    pub fn save_kit(&mut self, name: &str, text: String, sounds: Vec<NewSample>) {
        let folder = self
            .kit_into
            .take()
            .unwrap_or_else(|| Loc::top(Place::Kits));
        let name = mpfree_library::clean_name(name, "Kit");
        self.send(Job::SaveKit {
            folder,
            name,
            text,
            sounds,
        });
    }

    /// The kit couldn't be gathered for saving (why).
    pub fn kit_not_saved(&mut self, why: &str) {
        self.kit_into = None;
        self.status = Some((format!("The kit wasn't saved: {why}"), true));
    }

    /// SHIFT + BROWSE: saves `snap` as the current project, or, the first
    /// time, as a new project named for the time (no typing needed;
    /// Rename changes it later). `now` is seconds since 1970 (UTC).
    pub fn save(&mut self, snap: Snapshot, now: u64) {
        let _ = self.save_with(snap, Vec::new(), now);
    }

    /// [`Browser::save`] with the sounds the parts name (the sampler's
    /// recordings and kits), written into the project first where it
    /// doesn't have them yet.
    ///
    /// A project whose open left things out ([`Browser::left_out`]) isn't
    /// saved over: the save goes into a new project beside it
    /// (`Night drive 2`), which is the project from then on, and the
    /// status line says why. Save as, to any name, saves where it is told.
    /// Gives, for a save beside, "Saving as Night drive 2: Night drive
    /// opened without the effect X on Master, so it stays as it was", for
    /// the hint line.
    pub fn save_with(
        &mut self,
        mut snap: Snapshot,
        samples: Vec<NewSample>,
        now: u64,
    ) -> Option<String> {
        self.saving_beside = None;
        let loc = match &self.project {
            Some(l) if !self.left_out.is_empty() => {
                let name = self.library().copy_project_name(l.name());
                // Beside it, on its drive.
                let top = match l.place {
                    Place::Card => Library::card_projects(),
                    _ => Loc::top(Place::Projects),
                };
                match top.join(&name) {
                    Ok(beside) => {
                        let why = format!(
                            "{} opened without {}, so it stays as it was",
                            l.name(),
                            self.left_out_words()
                        );
                        self.saving_beside = Some((name, why));
                        snap.meta.name = String::new();
                        beside
                    }
                    Err(e) => {
                        self.status = Some((e.to_string(), true));
                        return None;
                    }
                }
            }
            Some(l) => l.clone(),
            None => {
                let name = self.library().new_project_name(now);
                // The first save goes to the card while it is open for
                // saving (the S2b plan: saves go to the card when one is
                // in, the stick the fallback); Save as picks the drive.
                let top = if self.library().card_saves() {
                    Library::card_projects()
                } else {
                    Loc::top(Place::Projects)
                };
                match top.join(&name) {
                    Ok(l) => l,
                    Err(e) => {
                        self.status = Some((e.to_string(), true));
                        return None;
                    }
                }
            }
        };
        if snap.meta.name.is_empty() {
            snap.meta.name = loc.name().to_string();
        }
        if self.project.is_none() || self.created == 0 {
            self.created = now;
        }
        if snap.meta.created == 0 {
            snap.meta.created = self.created;
        }
        snap.meta.saved = now;
        // A project on the SD card while the card can't take it (out, or
        // read only): screen 4b asks first.
        if loc.place == Place::Card && !self.library().card_saves() {
            return self.ask_card_out(loc, snap, samples);
        }
        // Said before the job is sent: an inline library answers at once.
        let beside = self.saving_beside();
        self.status = Some((
            beside
                .clone()
                .unwrap_or_else(|| format!("Saving {}", loc.name())),
            false,
        ));
        self.send(Job::SaveProject {
            project: loc,
            snap,
            keep: KEEP_VERSIONS,
            samples,
        });
        beside
    }

    /// Autosave (every 2 minutes while there is unsaved work, the app's
    /// clock): `snap` and its sounds go to autosave's own project
    /// (`mpfree_library::Library::autosave_project`), keeping no earlier
    /// saves. The current project, the unsaved mark and the status line
    /// stay as they are; a failed autosave says so on the status line.
    pub fn autosave_with(&mut self, mut snap: Snapshot, samples: Vec<NewSample>, now: u64) {
        snap.meta.name = match &self.project {
            Some(l) => format!("Autosave of {}", l.name()),
            None => "Autosave of a new project".to_string(),
        };
        if snap.meta.created == 0 {
            snap.meta.created = now;
        }
        snap.meta.saved = now;
        self.send(Job::Autosave { snap, samples });
    }

    /// At the start, before anything autosaves: autosave's project, if it
    /// holds work newer than the last project's save (the last run ended,
    /// by a crash or the power switch, with unsaved work), is set aside as
    /// a project of its own (`mpfree_library::Library::keep_autosave`), so
    /// that this run's autosave can't write over it. Its new place, or why
    /// it stayed. A rename in Projects, on the caller's thread.
    pub fn keep_newer_autosave(&mut self) -> Option<Result<Loc, String>> {
        let (loc, saved) = self.newer_autosave()?;
        let kept = self
            .library()
            .keep_autosave(&loc, saved)
            .map_err(|e| e.to_string());
        if kept.is_ok() && self.folder == Loc::top(Place::Projects) {
            self.refresh();
        }
        Some(kept)
    }

    /// Autosave's project and when it was last written, if there is one
    /// and it holds work newer than the last project's save (the work a
    /// crash or the power switch would otherwise lose). Reads two
    /// project.txt files.
    fn newer_autosave(&self) -> Option<(Loc, u64)> {
        let (loc, meta) = self.library().autosave_meta()?;
        let last = self
            .last
            .as_ref()
            .and_then(|l| self.library().project_meta(l).ok())
            .map_or(0, |m| m.saved);
        (meta.saved > last).then_some((loc, meta.saved))
    }

    /// Save as: asks for a name (the time-stamped one ready to keep, or
    /// the project's; the one beside it when its open left things out).
    pub fn save_as(&mut self, now: u64) {
        let text = match &self.project {
            Some(l) if !self.left_out.is_empty() => self.library().copy_project_name(l.name()),
            Some(l) => l.name().to_string(),
            None => self.library().new_project_name(now),
        };
        // Save to (screen 4a) while the card is open for saving: the card
        // first, as the S2b plan has it (saves go to the card when one is
        // in, the stick the fallback).
        let to = self.library().card_saves().then(|| SaveTo {
            card: true,
            rooms: Default::default(),
        });
        self.modal = Modal::Keyboard {
            purpose: Purpose::SaveAs(to),
            title: "Save the project as".into(),
            text,
            shift: false,
        };
        if to.is_some() {
            // Each drive's room, from the worker (it may wait on a drive).
            self.send(Job::Rooms);
        }
    }

    /// The browser closed (BROWSE): Save as, if it was asking for a name,
    /// is cancelled, as its hint line says ("BROWSE: Cancel", screen 4a).
    pub fn closed(&mut self) {
        if matches!(
            self.modal,
            Modal::Keyboard {
                purpose: Purpose::SaveAs(_),
                ..
            }
        ) {
            self.modal = Modal::None;
        }
        // Screen 4b's question too ("BROWSE: Cancel"), and screen 5b's
        // sheet (as OK: it only tells).
        match &self.modal {
            Modal::Confirm {
                what: Confirm::SaveCardOut(_),
                ..
            } => self.confirm(false),
            Modal::Confirm {
                what: Confirm::OpenedEarlier(_),
                ..
            } => self.confirm(true),
            // Screens 8b and 8c: Not now, Cancel.
            Modal::Confirm {
                what: Confirm::CardChecked(_) | Confirm::RepairCard(_),
                ..
            } => self.confirm(false),
            _ => {}
        }
    }

    /// The project's earlier saves, in the list (Earlier saves).
    fn show_versions(&mut self, loc: Loc) {
        self.mode = Mode::Versions(loc.clone(), Vec::new());
        self.top = 0;
        self.selected = None;
        self.rows.clear();
        self.send(Job::Versions(loc));
    }

    /// Screen 5b: `loc` opened from the save before its last, which
    /// didn't check. The sheet says so; nothing was deleted, and the next
    /// save carries on from this one (it isn't the newest save, so it
    /// counts as unsaved).
    pub(crate) fn opened_earlier(&mut self, loc: Loc, f: mpfree_library::FellBack) {
        let now = now_utc();
        let saved = when_short(f.saved, now);
        self.unsaved = true;
        self.unchecked_last = Some((loc.clone(), f.last.unwrap_or(0)));
        let from = if f.from_stick {
            format!("its copy on the USB stick, saved {saved}")
        } else {
            format!("its save of {saved}")
        };
        self.status = Some((
            format!(
                "Opened {} from {from}: its last save doesn\u{2019}t check",
                loc.name()
            ),
            true,
        ));
        self.modal = Modal::Confirm {
            text: format!("\u{201c}{}\u{201d} opened from the save before", loc.name()),
            what: Confirm::OpenedEarlier(EarlierOpened {
                loc,
                last: f.last.map(|t| when_short(t, now)),
                saved,
                from_stick: f.from_stick,
                on_ok: true,
            }),
        };
    }

    /// A sheet the wheel picks on is open (screen 4b's question, screen
    /// 5b's sheet): the wheel's or - / +'s pick moves to the right-hand
    /// button (`Some(true)`: Save on the USB stick, OK) or the left-hand
    /// one. False when none is open.
    fn card_out_pick(&mut self, right: Option<bool>) -> bool {
        let Modal::Confirm { what, .. } = &mut self.modal else {
            return false;
        };
        let Some(pick) = what.pick_mut() else {
            return false;
        };
        if let Some(v) = right {
            *pick = v;
        }
        true
    }

    /// Screen 4b: a save of `loc`, a project on the SD card, while the
    /// card is out or read only. The save waits while the sheet asks:
    /// Save on the USB stick ([`Browser::save_card_out_on_stick`]) or
    /// Cancel.
    fn ask_card_out(
        &mut self,
        loc: Loc,
        snap: Snapshot,
        samples: Vec<NewSample>,
    ) -> Option<String> {
        let read_only =
            matches!(self.card, CardState::Open { .. }) && self.library().card().is_some();
        // A take copied from a file outside the library (its projects and
        // its work folder are all in it) is on the card; while the card is
        // out it can't be read.
        let stick = self.library().root().to_path_buf();
        let on_card = if read_only {
            0
        } else {
            samples
                .iter()
                .filter(|s| s.from.as_ref().is_some_and(|f| !f.starts_with(&stick)))
                .count()
        };
        let which = if read_only { "read only" } else { "out" };
        self.modal = Modal::Confirm {
            text: format!(
                "\u{201c}{}\u{201d} is on the SD card, which is {which}",
                loc.name()
            ),
            what: Confirm::SaveCardOut(CardOutAsk {
                read_only,
                on_card,
                on_save: true,
            }),
        };
        self.card_out_save = Some((loc, snap, samples));
        None
    }

    /// Screen 4b's Save on the USB stick: the project goes to the stick's
    /// Projects under its name (or the next free one), whole but for the
    /// takes still on a card that's out, which wait for a later save
    /// ([`mpfree_library::NewSample::may_wait`]). The card's copy stays
    /// as it was, and the stick's is the project from now on.
    fn save_card_out_on_stick(&mut self) {
        let Some((from, mut snap, samples)) = self.card_out_save.take() else {
            return;
        };
        let name = self.library().copy_project_name(from.name());
        let Ok(loc) = Loc::top(Place::Projects).join(&name) else {
            return;
        };
        let samples: Vec<NewSample> = samples.into_iter().map(NewSample::may_wait).collect();
        // Named by its folder on the stick (as a save beside is).
        snap.meta.name = String::new();
        self.saving_beside = None;
        self.left_out.clear();
        self.project = Some(loc.clone());
        self.status = Some((format!("Saving {name} on the USB stick"), false));
        self.send(Job::SaveProject {
            project: loc,
            snap,
            keep: KEEP_VERSIONS,
            samples,
        });
    }

    /// Forgets the current project (a new, empty one is being made).
    pub fn new_project(&mut self) {
        self.project = None;
        self.created = 0;
        self.left_out.clear();
    }

    /// The app says what the project just opened left out (an effect or
    /// instrument this stick can't make, a take or loop whose file isn't
    /// there), a few words each, as it finds out (some parts are read
    /// after the open). Until the project is saved somewhere else or
    /// another opens, SHIFT + BROWSE saves into a new project beside it,
    /// so the one on the stick keeps all it has
    /// (docs/dev/design/project-safety.md).
    pub fn left_out(&mut self, what: impl IntoIterator<Item = String>) {
        self.left_out.extend(what);
    }

    /// What the project open left out, as [`Browser::left_out`] was told.
    pub fn left_out_list(&self) -> &[String] {
        &self.left_out
    }

    /// A save going into a new project beside the one open (its open
    /// left things out), as the status line says it while it goes.
    fn saving_beside(&self) -> Option<String> {
        self.saving_beside
            .as_ref()
            .map(|(name, why)| format!("Saving as {name}: {why}"))
    }

    /// "the effect X on Master", "the effect X on Master and 2 more".
    fn left_out_words(&self) -> String {
        match self.left_out.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [first, rest @ ..] => format!("{first} and {} more", rest.len()),
        }
    }

    /// New project, agreed: forget the project and ask the app for a
    /// fresh one ([`BrowseAction::NewProject`]).
    fn start_new_project(&mut self) {
        self.new_project();
        self.unsaved = false;
        self.status = Some((
            "New project: nothing saved yet (Save names it for the time)".into(),
            false,
        ));
        self.actions.push(BrowseAction::NewProject);
    }

    /// The status line now, and whether it is an error: what a save that
    /// didn't land said, say.
    pub fn status_line(&self) -> Option<(&str, bool)> {
        self.status.as_ref().map(|(t, bad)| (t.as_str(), *bad))
    }

    /// Whether the work has changed since it was last saved or opened.
    pub fn unsaved(&self) -> bool {
        self.unsaved
    }

    /// Whether the worker has jobs not answered yet (a save, say): the app
    /// keeps stepping the browser while it doesn't show, so the answer
    /// lands.
    pub fn busy(&self) -> bool {
        self.pending > 0
    }

    // ------------------------------------------------------------ export

    /// Opens the Export panel (after [`BrowseAction::ExportAsked`]), with
    /// what it needs to know about the song. A panel already open (an
    /// export running, say) stays as it is.
    pub fn open_export(&mut self, setup: ExportSetup) {
        if self.export.as_ref().is_some_and(ExportPanel::running) {
            return;
        }
        self.export = Some(ExportPanel::new(setup, self.export_last));
    }

    /// The panel, if it is open.
    pub fn export_panel(&self) -> Option<&ExportPanel> {
        self.export.as_ref()
    }

    /// The panel as the screen shows it (not while a picker is open).
    fn export_shown(&self) -> Option<&ExportPanel> {
        self.export.as_ref().filter(|_| self.pick.is_none())
    }

    /// Whether an export runs (Start was pressed, and it isn't over).
    pub fn exporting(&self) -> bool {
        self.export.as_ref().is_some_and(ExportPanel::running)
    }

    /// How far the export has got: "1:12 of 3:50", and the part done when
    /// the length is known.
    pub fn export_running(&mut self, words: String, part: Option<f32>) {
        if let Some(p) = self.export.as_mut().filter(|p| p.running()) {
            p.phase = ExportPhase::Running {
                words,
                part: part.map(|f| f.clamp(0.0, 1.0)),
            };
        }
    }

    /// The export is over: `folder` is where its files are when it made
    /// them (Show in BROWSE goes there), None when it stopped or failed;
    /// `text` says what happened. The status line says it too.
    pub fn export_over(&mut self, text: String, folder: Option<Loc>) {
        let ok = folder.is_some();
        self.status = Some((text.clone(), !ok));
        let phase = match folder {
            Some(f) => ExportPhase::Done {
                text,
                folder: Some(f),
            },
            None => ExportPhase::Stopped(text),
        };
        match self.export.as_mut() {
            Some(p) => p.phase = phase,
            None => {
                // Closed in the meantime: the status line has it.
            }
        }
    }

    fn export_input(&mut self, i: ExportInput) {
        let Some(p) = self.export.as_mut() else {
            return;
        };
        match i {
            ExportInput::Start => {
                if p.can_start() {
                    let c = p.choice();
                    self.export_last = Some(c);
                    p.phase = ExportPhase::Running {
                        words: "Starting".into(),
                        part: None,
                    };
                    self.actions.push(BrowseAction::ExportStart(c));
                }
            }
            ExportInput::Cancel if p.running() => {
                self.actions.push(BrowseAction::ExportCancel);
                p.phase = ExportPhase::Running {
                    words: "Stopping".into(),
                    part: None,
                };
            }
            ExportInput::Cancel | ExportInput::Close => {
                if !p.running() {
                    self.export = None;
                }
            }
            ExportInput::Show => {
                if let ExportPhase::Done {
                    folder: Some(f), ..
                } = &p.phase
                {
                    let f = f.clone();
                    self.export = None;
                    self.mode = Mode::Folder;
                    self.go_folder(f);
                }
            }
            other => p.pick(other),
        }
    }

    // ------------------------------------------------------------ out

    /// What the app must do since the last call.
    pub fn take_actions(&mut self) -> Vec<BrowseAction> {
        std::mem::take(&mut self.actions)
    }

    /// The list's title: where it is.
    fn path_text(&self, src: Source) -> String {
        match (&self.mode, src) {
            (Mode::Versions(l, _), _) => format!("{} / Earlier saves", l.name()),
            (Mode::Found(q, _), _) => format!("Search: \u{201c}{q}\u{201d}"),
            (_, Source::Place(Place::Trash)) => "Trash".into(),
            (_, Source::Place(Place::Card)) => match &self.card {
                // Read only for something Check card can help with: its
                // two buttons take the room, and the Selected column says
                // what it is (screen 8a).
                CardState::Open {
                    unclean: Some(_), ..
                } if self.folder.is_top() => "SD card \u{b7} read only".into(),
                CardState::Open { about, .. } if self.folder.is_top() => {
                    if self.library().card_saves() {
                        format!("SD card \u{b7} {about} \u{b7} saves go in MPFree")
                    } else {
                        format!("SD card \u{b7} {about} \u{b7} read only")
                    }
                }
                CardState::Ejecting => "SD card \u{b7} ejecting".into(),
                CardState::Ejected { .. } => "SD card \u{b7} ejected".into(),
                CardState::Checking => "SD card \u{b7} checking".into(),
                CardState::Repairing => "SD card \u{b7} repairing".into(),
                _ => self.folder.display(),
            },
            (_, Source::Place(_)) => self.folder.display(),
            (_, s) => s.label().into(),
        }
    }

    /// What the widget draws.
    pub fn screen(&self) -> Screen {
        let src = self.current();
        Screen {
            source: self.source,
            path: match (&self.mode, src, &self.pick) {
                (Mode::Folder, Source::Factory, Some(Pick::Preset { engine })) => {
                    format!("Factory \u{b7} {engine}")
                }
                (Mode::Folder, Source::Place(Place::Instruments), Some(Pick::Preset { .. })) => {
                    let shown = self.folder.display();
                    format!(
                        "Yours \u{b7} {}",
                        shown.strip_prefix("Instruments / ").unwrap_or(&shown)
                    )
                }
                _ => self.path_text(src),
            },
            path_note: (src == Source::Place(Place::Card)
                && self.mode == Mode::Folder
                && self.pick.is_none()
                && matches!(self.card, CardState::Open { .. })
                && self.library().card_saves()
                && !self.folder.is_top()
                && !self.folder_changes())
            .then(|| "look, load, copy".to_string()),
            list_note: self.list_note().map(str::to_string),
            can_go_back: self.mode != Mode::Folder
                || (src != Source::Place(Place::Trash)
                    && self.current_source().is_place()
                    && !self.folder.is_top()
                    && !self.at_pick_root()),
            rows: self.rows.clone(),
            selected: self.selected,
            top: self.top,
            filter: self.filter,
            detail: self.detail(),
            list_buttons: match src {
                _ if matches!(self.pick, Some(Pick::Preset { .. })) => {
                    vec![Button::SavePreset, Button::Cancel]
                }
                _ if self.pick.is_some() => vec![Button::Cancel],
                // Nothing to make or paste in a search or a project's saves.
                _ if self.mode != Mode::Folder => Vec::new(),
                Source::Place(Place::Trash) => vec![Button::EmptyTrash],
                // Inside its MPFree folder, while the card is open for
                // saving: Paste and New folder (screen 3a). Elsewhere on
                // it nothing is made or pasted; at its top, open, it can be
                // ejected.
                Source::Place(Place::Card)
                    if matches!(self.card, CardState::Open { .. }) && self.folder_changes() =>
                {
                    let mut v = Vec::new();
                    if self.clip.is_some() {
                        v.push(Button::Paste);
                    }
                    v.push(Button::NewFolder);
                    v
                }
                // Read only for something a repair can mend: Check card
                // first (screen 8a).
                Source::Place(Place::Card) if self.card_unclean().is_some() => {
                    vec![Button::CheckCard, Button::EjectCard]
                }
                Source::Place(Place::Card)
                    if matches!(self.card, CardState::Open { .. }) && self.folder.is_top() =>
                {
                    vec![Button::EjectCard]
                }
                Source::Place(Place::Card)
                    if matches!(self.card, CardState::Open { .. })
                        && !self.library().card_saves() =>
                {
                    vec![Button::EjectCard]
                }
                Source::Place(Place::Card) => Vec::new(),
                Source::Place(p) => {
                    // Projects are made by saving, so no New folder there:
                    // Save and Save as instead (New project is at the foot
                    // of the places column, in every place).
                    let mut v = if p == Place::Projects {
                        vec![Button::SaveAs, Button::Save, Button::Export]
                    } else if p == Place::Kits {
                        vec![Button::SaveKit, Button::NewFolder]
                    } else {
                        vec![Button::NewFolder]
                    };
                    if self.clip.is_some() {
                        v.push(Button::Paste);
                    }
                    v
                }
                _ => Vec::new(),
            },
            audition: self.audition,
            status: self.status.clone(),
            busy: self.pending > 0,
            modal: self.modal.clone(),
            clipboard: self.clip.as_ref().map(|c| match c {
                Clip::Copy(l) => format!("Copied: {}", l.name()),
                Clip::Cut(l) => format!("Cut: {}", l.name()),
            }),
            title: self
                .pick
                .as_ref()
                .map_or_else(|| "Library".into(), Pick::title),
            sources: self.shown_sources(),
            filters: if self.pick.is_some() {
                Vec::new()
            } else {
                FILTERS.to_vec()
            },
            pick: self.pick.clone(),
            sort: self.sort,
            export: self.export.clone().filter(|_| self.pick.is_none()),
            plugins: self.plugins_shown().then(|| self.plugins.clone()),
            sets: self.sets_shown().then(|| self.sets_screen()),
            kit_on: self.kit_target.clone(),
            load_on: self.pad_target.clone(),
            pad_map: self.map_shown(),
            new_project: self.pick.is_none(),
            card_ejected: matches!(self.card, CardState::Ejected { .. }),
            card_takes_out: self.card == CardState::Ejected { takes: true },
        }
    }

    /// The track a kit's Load gives the kit to (the armed track's name:
    /// the kit it plays is the one replaced), so the button says where it
    /// goes: Load on Drums. None (no track armed, or the pads play an
    /// instrument) says plain Load.
    pub fn set_kit_target(&mut self, track: Option<String>) {
        self.kit_target = track;
    }

    /// The kit on the pads (None: the pads play an instrument), for the
    /// pad map under a sound. The map shows the picked pad's bank, until
    /// its arrows turn it; a pad picked in another bank brings that one.
    pub fn set_pad_map(&mut self, map: Option<PadMap>) {
        if let Some(m) = &map {
            if self.pad_map.as_ref().map(|o| o.picked) != Some(m.picked) {
                self.map_bank = m.picked / 16;
            }
        }
        self.pad_map = map;
    }

    /// The pad map's banks (16 pads a bank, at least one).
    fn map_banks(&self) -> usize {
        self.pad_map
            .as_ref()
            .map_or(1, |m| m.pads.len().div_ceil(16).max(1))
    }

    /// The pad map's bank as the Selected column shows it: under a sound
    /// selected, out of a picker, with a kit on the pads.
    fn map_shown(&self) -> Option<MapShown> {
        let m = self.pad_map.as_ref()?;
        let sound = self
            .selected_row()
            .is_some_and(|r| matches!(r.kind, Kind::Audio(_)) && r.trash_id.is_none());
        if self.pick.is_some() || !sound || m.pads.is_empty() {
            return None;
        }
        let banks = self.map_banks();
        let bank = self.map_bank.min(banks - 1);
        let letter = char::from(b'A' + bank as u8);
        let cells = (0..16)
            .map(|i| {
                let p = bank * 16 + i;
                MapCell {
                    label: format!("{letter}{}", i + 1),
                    name: m.pads.get(p).cloned().flatten(),
                    picked: p == m.picked,
                }
            })
            .collect();
        Some(MapShown {
            title: format!("{} · bank {letter} · tap a pad", m.kit),
            bank,
            banks,
            cells,
        })
    }

    /// The pad Load puts a sound on (`"A5"`: the pad picked, which a pad
    /// hit changes), so the button says where it goes: Load on A5. None
    /// says plain Load.
    pub fn set_pad_target(&mut self, pad: Option<String>) {
        self.pad_target = pad;
    }

    fn detail(&self) -> Detail {
        let Some(r) = self.selected_row() else {
            match &self.mode {
                Mode::Versions(l, _) => {
                    return Detail {
                        title: l.name().into(),
                        kind: "No earlier saves yet: each save keeps the one before".into(),
                        ..Detail::default()
                    }
                }
                Mode::Found(q, _) => {
                    return Detail {
                        title: format!("\u{201c}{q}\u{201d}"),
                        kind: if self.pending > 0 {
                            "Searching…".into()
                        } else {
                            "Nothing found".into()
                        },
                        ..Detail::default()
                    }
                }
                Mode::Folder => {}
            }
            if let (Some(u), CardState::Open { about, .. }) = (self.card_unclean(), &self.card) {
                // Screen 8a's card: why it is read only, and what Check
                // card does. (An empty card says so in the list instead.)
                if !self.rows.is_empty() {
                    return self.unclean_detail(u, about);
                }
            }
            let preset_pick = matches!(self.pick, Some(Pick::Preset { .. }));
            return Detail {
                title: self
                    .pick
                    .as_ref()
                    .map_or_else(|| self.current().label(), |p| p.place_label(self.current()))
                    .into(),
                kind: match self.current() {
                    Source::Factory if preset_pick => {
                        "This engine has no presets of its own".into()
                    }
                    Source::Place(Place::Instruments) if preset_pick => {
                        "None saved yet: Save preset keeps the sound you have".into()
                    }
                    Source::Place(Place::Trash) => "The Trash is empty".into(),
                    Source::Place(Place::Card) => match &self.card {
                        CardState::Opening => "Opening the SD card, read only…".into(),
                        CardState::NotOpened(why) => {
                            format!("{why} Tap SD card to try again.")
                        }
                        CardState::Closed => "Tap SD card to open it".into(),
                        CardState::Ejecting => {
                            "Ejecting the SD card: waiting for MPFree to let go of it\u{2026}"
                                .into()
                        }
                        CardState::Ejected { .. } => "The SD card can be taken out now".into(),
                        CardState::Checking => {
                            "Checking the SD card (about a minute)\u{2026}".into()
                        }
                        CardState::Repairing => "Repairing the SD card: leave it in\u{2026}".into(),
                        CardState::Open { .. } if self.folder.is_top() => {
                            "Nothing on the card".into()
                        }
                        CardState::Open { .. } => "Empty folder".into(),
                    },
                    Source::Factory => "No factory kits on this stick".into(),
                    Source::Recent => "Nothing loaded or saved yet".into(),
                    Source::Favourites => "Nothing starred yet".into(),
                    _ => "Empty folder".into(),
                },
                ..Detail::default()
            };
        };
        let xy = r.kind == Kind::Preset && r.loc.as_ref().is_some_and(in_xy_folder);
        let mut d = Detail {
            title: r.name.clone(),
            kind: if xy {
                "XY layout".into()
            } else {
                kind_label(r.kind)
            },
            ..Detail::default()
        };
        if let Some(from) = &r.trash_id.as_ref().and(Some(&r.detail)) {
            d.lines
                .push(("Was in".into(), from.trim_start_matches("from ").into()));
            d.buttons = vec![Button::Restore];
            return d;
        }
        if let (Some(_), Some(l)) = (&r.version, &r.loc) {
            d.kind = "Earlier save".into();
            d.lines.push(("Project".into(), l.name().into()));
            d.lines
                .push(("Kept".into(), format!("The last {KEEP_VERSIONS} saves")));
            d.lines.push(("".into(), "Tap it again to open it".into()));
            return d;
        }
        if let (Some(Pick::Preset { engine }), Kind::Preset) = (&self.pick, r.kind) {
            let own = r.factory.is_some();
            d.kind = if own {
                "Comes with the engine".into()
            } else {
                "Your preset".into()
            };
            d.lines.push(("Engine".into(), engine.clone()));
            d.lines
                .push(("From".into(), if own { "Factory" } else { "Yours" }.into()));
            if let Some(i) = r.factory {
                d.lines.push((
                    "In the list".into(),
                    format!("{} of {}", i + 1, self.presets.len()),
                ));
            }
            if !self.preset_now.name.is_empty() {
                d.lines.push(("You had".into(), self.preset_now.label()));
            }
            d.lines
                .push(("New track".into(), "Its own synth, with this sound".into()));
            // The row's star stars one of the musician's.
            d.buttons = vec![Button::Load, Button::NewTrackSound];
            return d;
        }
        if r.factory.is_some() {
            d.kind = "Factory kit (read only)".into();
            d.lines
                .push(("From".into(), "kits.bin on the stick".into()));
            d.buttons = vec![Button::Load, Button::LoadToPad];
            return d;
        }
        let loc = r.loc.as_ref();
        if let Some(l) = loc.and_then(Loc::parent) {
            d.lines.push(("In".into(), l.display()));
        }
        match r.kind {
            Kind::Audio(_) => {
                if let Some((_, i)) = self.detail_info.as_ref().filter(|(l, _)| Some(l) == loc) {
                    d.lines.push(("Length".into(), duration(i.seconds())));
                    d.lines.push((
                        "Format".into(),
                        format!(
                            "{} · {}",
                            mpfree_library::audio::rate_label(i.rate),
                            if i.float {
                                format!("{}-bit float", i.bits)
                            } else {
                                format!("{}-bit", i.bits)
                            }
                        ),
                    ));
                    d.lines.push((
                        "Channels".into(),
                        match i.channels {
                            1 => "Mono".into(),
                            2 => "Stereo".into(),
                            n => format!("{n}"),
                        },
                    ));
                }
                if let Some((_, o)) = self
                    .detail_overview
                    .as_ref()
                    .filter(|(l, _)| Some(l) == loc)
                {
                    d.overview = o.clone();
                }
                d.buttons = vec![
                    Button::Load,
                    Button::LoadToPad,
                    Button::Audition,
                    Button::Rename,
                    Button::Copy,
                    Button::Cut,
                    Button::Delete,
                ];
            }
            Kind::Project => {
                if let Some((_, m)) = self.detail_meta.as_ref().filter(|(l, _)| Some(l) == loc) {
                    d.lines
                        .push(("Tempo".into(), format!("{} BPM", trim_num(m.tempo))));
                    if m.saved > 0 {
                        d.lines.push(("Saved".into(), when(m.saved)));
                    }
                }
                if self.project.as_ref() == loc {
                    d.lines.push(("".into(), "Open now".into()));
                }
                if loc.is_some_and(|l| l.place == Place::Card) {
                    // A project on the SD card (screen 5a): where it is,
                    // in place of the folder it is in, and Copy to the
                    // stick in place of Copy.
                    d.lines.retain(|(k, _)| k != "In");
                    d.lines
                        .insert(0, ("On".into(), "SD card \u{b7} MPFree / Projects".into()));
                    d.buttons = vec![
                        Button::Versions,
                        Button::Rename,
                        Button::CopyToStick,
                        Button::Delete,
                    ];
                } else {
                    d.buttons = vec![
                        Button::Versions,
                        Button::Rename,
                        Button::Copy,
                        Button::Delete,
                    ];
                }
            }
            Kind::Folder => {
                d.buttons = vec![Button::Rename, Button::Copy, Button::Cut, Button::Delete];
            }
            Kind::Preset => {
                if let Some(e) = loc.map(preset_engine).filter(|e| !e.is_empty() && !xy) {
                    d.lines.push(("Engine".into(), e));
                }
                d.lines.push(("Size".into(), r.detail.clone()));
                d.buttons = vec![
                    Button::Load,
                    Button::Rename,
                    Button::Copy,
                    Button::Cut,
                    Button::Delete,
                ];
            }
            Kind::Midi => {
                d.lines.push(("Size".into(), r.detail.clone()));
                d.lines.push((
                    "Load".into(),
                    "As clips: from the armed track on, a track each".into(),
                ));
                d.lines.push((
                    "Phrase".into(),
                    "Its first track with notes, for the arp".into(),
                ));
                d.buttons = vec![
                    Button::Load,
                    Button::MakePhrase,
                    Button::Rename,
                    Button::Copy,
                    Button::Cut,
                    Button::Delete,
                ];
            }
            Kind::Kit => {
                d.lines
                    .push(("Load".into(), "In place of the kit the pads play".into()));
                d.lines
                    .push(("New track".into(), "On a new track, in its own kit".into()));
                d.lines
                    .push(("Sounds".into(), "+ shows them one by one".into()));
                d.buttons = vec![
                    Button::Load,
                    Button::NewTrack,
                    Button::Rename,
                    Button::Copy,
                    Button::Cut,
                    Button::Delete,
                ];
            }
            _ => {
                d.lines.push(("Size".into(), r.detail.clone()));
                d.buttons = vec![Button::Rename, Button::Copy, Button::Cut, Button::Delete];
            }
        }
        let card_saves = loc.is_some_and(|l| l.place == Place::Card) && self.library().card_saves();
        if (!self.current_source().is_writable_place() && !card_saves) || self.mode != Mode::Folder
        {
            // Recent, Favourites and search results point at things: no cut or rename there.
            d.buttons
                .retain(|b| !matches!(b, Button::Cut | Button::Rename));
        }
        if card_saves && loc.is_some_and(|l| !self.can_rename(l)) {
            // Elsewhere on the card, and the card's MPFree folder itself:
            // shown faint, and a tap says why (screen 3b).
            d.off = d
                .buttons
                .iter()
                .copied()
                .filter(|b| matches!(b, Button::Rename | Button::Cut | Button::Delete))
                .collect();
        }
        if loc.is_some_and(|l| l.place == Place::Card) && !card_saves {
            // Read only: heard, loaded and copied out, nothing else.
            d.buttons.retain(|b| {
                matches!(
                    b,
                    Button::Load
                        | Button::LoadToPad
                        | Button::Audition
                        | Button::NewTrack
                        | Button::Copy
                        | Button::MakePhrase
                        | Button::Versions
                        | Button::CopyToStick
                )
            });
            d.lines
                .push(("Read only".into(), "Copy, then Paste in a place".into()));
        }
        if let Some(p) = &self.pick {
            d.buttons.retain(|b| p.allows(*b));
        }
        let shown = d.buttons.clone();
        d.off.retain(|b| shown.contains(b));
        d
    }
}

struct SourceKind(Source);

impl SourceKind {
    fn is_place(&self) -> bool {
        matches!(self.0, Source::Place(_))
    }
    fn is_writable_place(&self) -> bool {
        matches!(self.0, Source::Place(p) if p != Place::Trash && p != Place::Card)
    }
}

/// `"1.2 MB"`.
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if bytes < 1000 {
        format!("{bytes} B")
    } else if b < 1e6 {
        format!("{:.0} KB", b / 1e3)
    } else if b < 1e9 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.2} GB", b / 1e9)
    }
}

fn trim_num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `"2026-11-11 21:04 UTC"`.
/// Why a project's files keep it from opening whole, in a few words:
/// "2 of its files are missing and 1 is damaged".
fn files_why(missing: usize, damaged: usize) -> String {
    let some = |n: usize, what: &str, one: &str, many: &str| match n {
        1 => format!("{what}{one}"),
        n => format!("{n} of its files {many}"),
    };
    match (missing, damaged) {
        (m, 0) => some(m, "a file it needs ", "is missing", "are missing"),
        (0, d) => some(d, "a file it needs ", "is damaged", "are damaged"),
        (m, d) => format!(
            "{} and {d} {} damaged",
            some(m, "a file it needs ", "is missing", "are missing"),
            if d == 1 { "is" } else { "are" }
        ),
    }
}

pub fn when(secs: u64) -> String {
    let (y, m, d, h, mi) = mpfree_library::project::civil(secs);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02} UTC")
}

/// `secs` said briefly against `now`, for a line with little room: "today
/// 19:04 UTC" or "yesterday 19:04 UTC", else the date as [`when`] says it.
pub fn when_short(secs: u64, now: u64) -> String {
    let (_, _, _, h, mi) = mpfree_library::project::civil(secs);
    match (now / 86_400).checked_sub(secs / 86_400) {
        Some(0) => format!("today {h:02}:{mi:02} UTC"),
        Some(1) => format!("yesterday {h:02}:{mi:02} UTC"),
        _ => when(secs),
    }
}

/// The foot of the Projects list while the SD card is open (the SD card
/// plan's screen 5a).
pub const CARD_PROJECTS_NOTE: &str =
    "The SD card's projects show here while the card is in. They're in its MPFree / Projects folder.";

/// The foot of the SD card's top while it is read only for its "in use"
/// mark (screen 8a).
pub const CARD_MARKED_NOTE: &str = "It wasn't put away cleanly last time (the power went, or it came out while open). MPFree reads it, but won't record or save on it until it's checked.";

/// The same, for problems its check found.
pub const CARD_PROBLEMS_NOTE: &str = "Its check found problems. MPFree reads it, but won't record or save on it until they're repaired.";

/// The same, for read and write errors while it was open (the SD card
/// plan's B4b, screen 8d).
pub const CARD_ERRORS_NOTE: &str = "The MPC couldn't read or write part of it. MPFree reads it, but won't record or save on it until it's checked.";

fn entry_detail(e: &Entry) -> String {
    match e.kind {
        Kind::Folder => String::new(),
        Kind::Project => "Project".into(),
        _ => size(e.bytes),
    }
}

fn guess_kind(l: &Loc) -> Kind {
    if l.place == Place::Projects && l.names().len() == 1 {
        Kind::Project
    } else if l.name().contains('.') {
        Kind::of_file(l.name())
    } else {
        Kind::Folder
    }
}

pub fn kind_label(k: Kind) -> String {
    match k {
        Kind::Folder => "Folder".into(),
        Kind::Set => "Set list".into(),
        Kind::Project => "Project".into(),
        Kind::Audio(f) => format!(
            "{} audio",
            match f {
                AudioFormat::Wav => "WAV",
                AudioFormat::Aiff => "AIFF",
                AudioFormat::Flac => "FLAC",
            }
        ),
        Kind::Kit => "Kit".into(),
        Kind::Preset => "Preset".into(),
        Kind::Pattern => "Pattern".into(),
        Kind::Midi => "MIDI file".into(),
        Kind::Other => "File".into(),
    }
}

/// The engine a preset belongs to: the first folder under Instruments
/// (`Instruments/FM/Bells/Glass.preset` is FM's), or empty.
fn preset_engine(loc: &Loc) -> String {
    match (loc.place, loc.names()) {
        (Place::Instruments, [engine, _, ..]) => engine.clone(),
        _ => String::new(),
    }
}
