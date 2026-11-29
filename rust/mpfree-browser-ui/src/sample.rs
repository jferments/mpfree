//! Sample browser screens over a real library in a scratch folder, for the
//! workstation preview (`mpfree-browser-preview`) and the tests: a few
//! folders of drums and loops (made-up tones, written as real WAV files),
//! projects saved twice (so they have versions), a kit, a recording and
//! an item in the Trash.

use crate::export::{ExportInput, ExportSetup};
use crate::sets::{RigThing, SetButton, SetInput};
use crate::state::{Browser, Button, CardState, Filter, Input, Key, Pick, SOURCES};
use crate::view::BrowserView;
use crate::{BROWSER, BROWSER_HINT, BROWSER_PAGE, PICKER_HINT};
use mpfree_library::audio::{tone_aiff, tone_wav, wav_bytes};
use mpfree_library::{
    Ends, Library, Loc, Meta, Need, Place, Set, SetSong, Snapshot, SongCheck, Starts,
};
use mpfree_ui::widgets::{Header, Label};
use mpfree_ui::{Align, Fonts, Theme, Tone, Ui};
use std::path::Path;

pub struct Sample {
    pub name: &'static str,
    pub about: &'static str,
    pub ui: Ui,
}

/// The screen size on the MPC One as the player sees it.
pub const W: i32 = 1280;
pub const H: i32 = 800;

/// The factory kits' names as kits.bin would give them (made up here).
pub const FACTORY: [&str; 4] = [
    "Factory kit 1",
    "Factory kit 2",
    "Factory kit 3",
    "Factory kit 4",
];

const RATE: u32 = 44_100;

/// Fills a new library in `data` the way a user's might look.
/// The sample kit's kit.txt: one pad playing Kick.wav.
const BOOM_BAP_KIT: &str = "mpfree-sampler 1\nkits = 1\nkit = 0\nkit.0.name = Boom bap\n\
kit.0.sources = 1\nkit.0.source.0.file = Kick.wav\nkit.0.source.0.name = Kick\n\
kit.0.pad.0.name = Kick\nkit.0.pad.0.layers = 1\nkit.0.pad.0.layer.0.source = 0\n";

/// A stand-in SD card at `at`, from sounds [`fill`] put in `lib`: a sound
/// at the top, Breaks, Drum hits and an empty Vinyl rips. Its folder. Made
/// as a library of its own whose Samples place is the card's top folder, so
/// the previews write only through the library.
pub fn fill_card(lib: &Library, at: &Path) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(at).map_err(|e| e.to_string())?;
    let card = Library::at(at).map_err(|e| e.to_string())?;
    let e = |e: std::io::Error| e.to_string();
    let top = Loc::top(Place::Samples);
    for (folder, files) in [
        ("", &["Rhodes chord.wav"][..]),
        ("Breaks", &["Break 92 bpm.wav", "Kick 01.wav"][..]),
        (
            "Drum hits",
            &["Clap.wav", "Snare tight.wav", "Hat open.wav"][..],
        ),
        ("Vinyl rips", &[][..]),
    ] {
        let to = match folder {
            "" => top.clone(),
            f => card.new_folder_unsynced(&top, f).map_err(e)?,
        };
        for f in files {
            let from = ["", "Drums", "Loops"]
                .iter()
                .map(|d| lib.root().join("Samples").join(d).join(f))
                .find(|p| p.is_file())
                .ok_or_else(|| format!("no {f} in the samples"))?;
            let bytes = std::fs::read(&from).map_err(|e| e.to_string())?;
            card.write_new_unsynced(&to, f, &bytes).map_err(e)?;
        }
    }
    Ok(card.root().join(Place::Samples.folder()))
}

/// The card's own `MPFree` folder on a stand-in card [`fill_card`] made at
/// `at` (as the write window leaves it, with a few sounds saved there):
/// `MPFree / Samples` holding Field recordings, Bass stab, Kick 03, Snare
/// room and Vox chop 2.
pub fn fill_card_folder(lib: &Library, at: &Path) -> Result<(), String> {
    let card = Library::at(at).map_err(|e| e.to_string())?;
    let e = |e: std::io::Error| e.to_string();
    let top = Loc::top(Place::Samples);
    let own = card
        .new_folder_unsynced(&top, mpfree_library::CARD_FOLDER)
        .map_err(e)?;
    let samples = card.new_folder_unsynced(&own, "Samples").map_err(e)?;
    card.new_folder_unsynced(&samples, "Field recordings")
        .map_err(e)?;
    for (from, name) in [
        ("Loops/Bass loop A.wav", "Bass stab.wav"),
        ("Drums/Kick 02.wav", "Kick 03.wav"),
        ("Drums/Snare tight.wav", "Snare room.wav"),
        ("Drums/Rim.wav", "Vox chop 2.wav"),
    ] {
        let bytes = std::fs::read(lib.root().join("Samples").join(from))
            .map_err(|err| format!("{from}: {err}"))?;
        card.write_new_unsynced(&samples, name, &bytes).map_err(e)?;
    }
    Ok(())
}

pub fn fill(data: &Path) -> Result<Library, String> {
    let lib = Library::at(data).map_err(|e| e.to_string())?;
    let e = |e: std::io::Error| e.to_string();
    let s = Loc::top(Place::Samples);
    let drums = lib.new_folder(&s, "Drums").map_err(e)?;
    let loops = lib.new_folder(&s, "Loops").map_err(e)?;
    let vox = lib.new_folder(&s, "Vox").map_err(e)?;
    lib.write_new(&vox, "Vocal chop.aif", &tone_aiff(RATE, 30_000, 330.0, 3.0))
        .map_err(e)?;
    lib.new_folder(&s, "Field recordings").map_err(e)?;
    let tones: [(&str, f32, f32, u32); 8] = [
        ("Kick 01.wav", 55.0, 9.0, 18_000),
        ("Kick 02.wav", 48.0, 7.0, 22_000),
        ("Snare tight.wav", 190.0, 18.0, 12_000),
        ("Hat closed.wav", 7_000.0, 40.0, 4_000),
        ("Hat open.wav", 6_500.0, 8.0, 16_000),
        ("Clap.wav", 1_200.0, 22.0, 9_000),
        ("Perc shaker.wav", 4_400.0, 25.0, 6_000),
        ("Rim.wav", 900.0, 30.0, 5_000),
    ];
    for (n, hz, decay, frames) in tones {
        lib.write_new(&drums, n, &tone_wav(RATE, frames, hz, decay))
            .map_err(e)?;
    }
    lib.write_new(
        &loops,
        "Break 92 bpm.wav",
        &tone_wav(RATE, 115_000, 140.0, 0.6),
    )
    .map_err(e)?;
    lib.write_new(
        &loops,
        "Bass loop A.wav",
        &tone_wav(RATE, 90_000, 82.0, 0.3),
    )
    .map_err(e)?;
    lib.write_new(&s, "Rhodes chord.wav", &tone_wav(RATE, 120_000, 262.0, 0.9))
        .map_err(e)?;
    lib.write_new(&s, "Old kick.wav", &wav_bytes(RATE, 1, 16, 8_000))
        .map_err(e)?;
    // A kit: its folder, with kit.txt and its sounds.
    let kick = tone_wav(RATE, 18_000, 55.0, 9.0);
    lib.save_kit(
        &Loc::top(Place::Kits),
        "Boom bap",
        BOOM_BAP_KIT,
        &[mpfree_library::NewSample::new(
            "Kick.wav",
            std::sync::Arc::new(move |w: &mut dyn std::io::Write| w.write_all(&kick)),
        )],
    )
    .map_err(e)?;
    let inst = Loc::top(Place::Instruments);
    for (engine, preset) in [
        ("FM", "Glass bell.preset"),
        ("FM", "Soft keys.preset"),
        ("FM", "Metal bass.preset"),
        ("Poly", "Warm pad.preset"),
    ] {
        let f = inst.join(engine).map_err(e)?;
        if lib.list(&f).is_err() {
            lib.new_folder(&inst, engine).map_err(e)?;
        }
        lib.write_new(&f, preset, b"mpfree-preset 1\n").map_err(e)?;
    }
    lib.write_new(
        &Loc::top(Place::Recordings),
        "Take 2026-11-11 20.31.wav",
        &tone_wav(RATE, 80_000, 330.0, 1.5),
    )
    .map_err(e)?;
    let p = Loc::top(Place::Projects);
    for (name, tempo, saves) in [
        ("Night drive", 92.0, 3),
        ("Sunday chops", 88.0, 1),
        ("Live set", 124.0, 2),
    ] {
        let loc = p.join(name).map_err(e)?;
        for i in 0..saves {
            // Each earlier save one BPM slower, so they can be told apart.
            let tempo = tempo - (saves - 1 - i) as f64;
            let snap = Snapshot {
                meta: Meta {
                    name: name.into(),
                    tempo,
                    created: 1_794_400_000,
                    saved: 1_794_430_000 + i * 600,
                    app: "preview".into(),
                    ..Meta::default()
                },
                parts: vec![("transport".into(), format!("bpm = {tempo}\n"))],
            };
            lib.save_project(&loc, &snap, 10).map_err(e)?;
        }
    }
    let old = s.join("Old kick.wav").map_err(e)?;
    lib.delete(&old).map_err(e)?;
    Ok(lib)
}

fn ui(fonts: Fonts, theme: Theme, tab: &str, hint: &str, b: &Browser) -> Result<Ui, String> {
    let mut ui = Ui::new(theme, fonts, W, H);
    ui.add("header", Header::app(tab));
    ui.add("hint", Label::new(hint, Tone::Dim, Align::Left));
    crate::add(&mut ui, b)?;
    ui.show(BROWSER_PAGE)?;
    Ok(ui)
}

/// The place of the source labelled `label` in [`SOURCES`].
pub fn source(label: &str) -> usize {
    SOURCES.iter().position(|s| s.label() == label).unwrap_or(0)
}

/// Selects the row called `name`, if it shows.
pub fn select(b: &mut Browser, name: &str) {
    let s = b.screen();
    if let Some(i) = s.rows.iter().position(|r| r.name == name) {
        if s.selected != Some(i) {
            b.input(Input::Row(i));
        }
    }
}

/// Opens the folder called `name` with a tap on its row (one tap opens a
/// folder, picked or not).
pub fn into(b: &mut Browser, name: &str) {
    if let Some(i) = b.screen().rows.iter().position(|r| r.name == name) {
        b.input(Input::Row(i));
    }
}

/// Selects the row called `name` and opens it.
pub fn open(b: &mut Browser, name: &str) {
    select(b, name);
    b.push();
}

/// The sample screens, each with its own browser over a library filled
/// by [`fill`] in `data` (which must be a new or empty folder).
pub fn samples(fonts: impl Fn() -> Fonts, data: &Path) -> Result<Vec<Sample>, String> {
    let lib = fill(data)?;
    let mut out = Vec::new();
    let mut shot = |name: &'static str,
                    about: &'static str,
                    theme: Theme,
                    setup: &dyn Fn(&mut Browser)|
     -> Result<(), String> {
        let mut b = Browser::inline(lib.clone());
        b.set_factory(FACTORY.iter().map(|s| s.to_string()).collect());
        b.load_lists(
            "recent = Projects/Night drive\nrecent = Samples/Drums/Kick 01.wav\nrecent = Samples/Loops/Break 92 bpm.wav\nfavourite = Samples/Drums/Snare tight.wav\nfavourite = Samples/Loops\n",
        );
        // A picker is opened from its own page.
        let tab = if name.contains("preset-picker") {
            "Synth"
        } else if name.contains("project-picker") {
            "Play"
        } else {
            "Sample"
        };
        let hint = if name.contains("picker") {
            PICKER_HINT
        } else if name.contains("set-add") {
            crate::SET_ADD_HINT
        } else if name.contains("set-check") {
            crate::SET_CHECK_HINT
        } else if name.contains("set-") {
            crate::SET_EDIT_HINT
        } else if name.contains("sets") {
            crate::SETS_HINT
        } else if name.contains("save-to") {
            crate::SAVE_TO_HINT
        } else if name.contains("card-out") {
            crate::CARD_OUT_HINT
        } else {
            BROWSER_HINT
        };
        let mut u = ui(fonts(), theme, tab, hint, &b)?;
        b.set_visible(BrowserView::rows_in(u.rect_of(BROWSER).unwrap_or_default()));
        let (list, songs) = BrowserView::set_rows_in(u.rect_of(BROWSER).unwrap_or_default());
        b.set_set_rows(list, songs);
        setup(&mut b);
        b.set_visible(BrowserView::rows_in_noted(
            u.rect_of(BROWSER).unwrap_or_default(),
            b.has_list_note(),
        ));
        let _ = b.take_actions();
        if let (Some(h), Some(l)) = (b.card_hint(), u.get_mut::<Label>("hint")) {
            l.text = h.to_string();
        }
        crate::show(&mut u, &b);
        out.push(Sample { name, about, ui: u });
        Ok(())
    };
    shot(
        "01-samples-drums",
        "Samples / Drums with Kick 01 selected: its length, format and a quick waveform; Load on A1 (the pad picked), Next pad hit, Audition, Rename, Copy, Cut, Delete",
        Theme::dark(),
        &|b| {
            b.set_pad_target(Some("A1".into()));
            b.go_source(source("Samples"));
            open(b, "Drums");
            select(b, "Kick 01.wav");
        },
    )?;
    shot(
        "02-samples-top",
        "The top of Samples: folders first, then files, in natural order; a favourite folder starred",
        Theme::dark(),
        &|b| {
            b.go_source(source("Samples"));
            select(b, "Rhodes chord.wav");
        },
    )?;
    shot(
        "03-projects",
        "Projects, with Night drive selected: tempo and when it was saved; Open, Favourite, Rename, Copy, Delete",
        Theme::dark(),
        &|b| {
            b.go_source(source("Projects"));
            select(b, "Night drive");
        },
    )?;
    shot(
        "04-rename-keyboard",
        "Rename: the on-screen keyboard over the browser, the name ready to edit",
        Theme::dark(),
        &|b| {
            b.go_source(source("Samples"));
            open(b, "Drums");
            select(b, "Snare tight.wav");
            b.input(Input::Button(Button::Rename));
            b.input(Input::Key(Key::Backspace));
        },
    )?;
    shot(
        "05-delete-asks",
        "Delete asks first, with the name, and moves the item to the Trash",
        Theme::dark(),
        &|b| {
            b.go_source(source("Samples"));
            open(b, "Drums");
            select(b, "Clap.wav");
            b.erase();
        },
    )?;
    shot(
        "06-trash",
        "The Trash: where each item was; Put back, Empty Trash",
        Theme::dark(),
        &|b| b.go_source(source("Trash")),
    )?;
    shot(
        "07-factory",
        "Factory: the kits made from the owner's own backup, read only; Load and Load to pad",
        Theme::dark(),
        &|b| b.go_source(source("Factory")),
    )?;
    shot(
        "08-recent",
        "Recent: what was last loaded, opened or saved, with where it is",
        Theme::dark(),
        &|b| b.go_source(source("Recent")),
    )?;
    shot(
        "09-cut-and-paste",
        "Cut a loop, go to another folder: Paste appears beside New folder; the Audio filter on",
        Theme::dark(),
        &|b| {
            b.go_source(source("Samples"));
            open(b, "Loops");
            select(b, "Bass loop A.wav");
            b.input(Input::Button(Button::Cut));
            b.back();
            b.input(Input::Filter(Filter::Audio));
        },
    )?;
    shot(
        "10-empty-place",
        "An empty place (Patterns)",
        Theme::dark(),
        &|b| b.go_source(source("Patterns")),
    )?;
    shot(
        "11-synthwave",
        "Samples / Drums in the synthwave theme (same font, the theme's colours)",
        Theme::synthwave(),
        &|b| {
            b.go_source(source("Samples"));
            open(b, "Drums");
            select(b, "Hat open.wav");
        },
    )?;
    shot(
        "12-preset-picker",
        "The preset picker from the Synth tab's title: the engine's own presets (Factory) and yours; turning the dial plays each; Load keeps it, Cancel puts the old sound back",
        Theme::dark(),
        &|b| {
            let own = ["Init", "Glass Keys", "E-Piano", "Bell Pad", "Metal Bass"];
            b.open_preset_picker(
                "FM",
                own.iter().map(|s| s.to_string()).collect(),
                crate::PresetNow {
                    name: "E-Piano".into(),
                    factory: Some(2),
                    changed: true,
                },
            );
            b.dial(1);
        },
    )?;
    shot(
        "13-sample-picker",
        "The sample picker from a pad: Samples, Recordings, Recent, Favourites; sounds audition; Load puts it on the pad",
        Theme::dark(),
        &|b| {
            b.open_picker(Pick::Sample);
            open(b, "Loops");
            select(b, "Break 92 bpm.wav");
        },
    )?;
    shot(
        "14-project-picker-asks",
        "Open project over unsaved work: it asks before replacing what you have",
        Theme::dark(),
        &|b| {
            b.open_picker(Pick::Project);
            b.set_unsaved(true);
            open(b, "Sunday chops");
        },
    )?;
    shot(
        "15-earlier-saves",
        "Earlier saves of Night drive: each save keeps the last 10 before it; Open puts one in place (saving it then makes it the newest)",
        Theme::dark(),
        &|b| {
            b.go_source(source("Projects"));
            select(b, "Night drive");
            b.input(Input::Button(Button::Versions));
            b.dial(1);
        },
    )?;
    shot(
        "16-search",
        "Search: \u{201c}kick\u{201d} typed on the keyboard finds names anywhere in the library (not the Trash); each row says where it is",
        Theme::dark(),
        &|b| {
            b.input(Input::Search);
            for c in "kick".chars() {
                b.input(Input::Key(Key::Char(c)));
            }
            b.input(Input::Key(Key::Done));
            b.dial(1);
        },
    )?;
    shot(
        "17-aiff-newest",
        "An AIFF with its quick waveform (AIFF and AIFF-C read like WAV), and the list sorted newest first",
        Theme::dark(),
        &|b| {
            b.go_source(source("Samples"));
            open(b, "Vox");
            b.input(Input::Sort);
            select(b, "Vocal chop.aif");
        },
    )?;
    shot(
        "18-export-ready",
        "Export (Projects place, beside Save): the mixdown, the stems (one per track, so the range plays again for each track that shares the drum kit) and the MIDI file ticked, the arrangement as the range, how it plays and where the files go",
        Theme::dark(),
        &|b| {
            b.go_source(source("Projects"));
            select(b, "Night drive");
            b.input(Input::Button(Button::Export));
            b.open_export(export_setup(true));
        },
    )?;
    shot(
        "19-export-running",
        "Exporting 8 bars of the clips playing, in listening mode because a track plays a synth over MIDI: the time done and left, Cancel",
        Theme::dark(),
        &|b| {
            b.go_source(source("Projects"));
            b.open_export(ExportSetup {
                mode: "Listen: it plays in real time and you hear it, because track 3 plays Juno over MIDI, which can only be recorded as it plays".into(),
                ..export_setup(false)
            });
            b.input(Input::Export(ExportInput::Start));
            b.export_running("0:09 of 0:16".into(), Some(0.56));
        },
    )?;
    shot(
        "20-export-done",
        "The export is done: what it made, and Show in BROWSE to go to its folder in Recordings",
        Theme::dark(),
        &|b| {
            b.go_source(source("Projects"));
            b.open_export(export_setup(true));
            b.input(Input::Export(ExportInput::Start));
            b.export_over(
                "Exported 3:52 to Night drive 2026-11-14 01.32: 7 WAV files and a MIDI file (Return D was silent, so left out)".into(),
                Loc::top(Place::Recordings).join("Night drive 2026-11-14 01.32").ok(),
            );
        },
    )?;
    // Last, as they add songs and sets to the library.
    fill_sets(&lib)?;
    shot(
        "21-sets",
        "The Sets place: three sets with their last check, Friday at the Lantern picked: its songs, when it was checked and what isn't ready; Play set, Edit set, Check set, Rename, Copy, Delete",
        Theme::dark(),
        &|b| {
            b.set_rig(sample_rig());
            b.go_source(source("Sets"));
            b.input(Input::Sets(SetInput::Row(1)));
        },
    )?;
    shot(
        "22-set-song",
        "Editing Friday at the Lantern, song 4 (Night drive) picked: Starts, Ends, Fade, Needs and its notes; Move up, Move down, Open in Make, Remove from set",
        Theme::dark(),
        &|b| {
            b.set_rig(sample_rig());
            b.go_source(source("Sets"));
            b.input(Input::Sets(SetInput::Row(1)));
            b.input(Input::Sets(SetInput::Button(SetButton::EditSet)));
            b.input(Input::Sets(SetInput::Row(3)));
        },
    )?;
    shot(
        "23-set-add",
        "Add songs: the projects in Projects, each with a + that puts it after the song picked",
        Theme::dark(),
        &|b| {
            b.set_rig(sample_rig());
            b.go_source(source("Sets"));
            b.input(Input::Sets(SetInput::Row(2)));
            b.input(Input::Sets(SetInput::Button(SetButton::EditSet)));
            b.input(Input::Sets(SetInput::Button(SetButton::AddSongs)));
            b.dial(3);
        },
    )?;
    // The check view (live shows B2): the songs get their sounds first.
    fill_set_files(&lib)?;
    shot(
        "23-set-check",
        "Check set on Friday at the Lantern: every song with its chip and its numbers, song 5 (Glass harbour, a sound missing) picked: every check with its mark; Check every file, Open in Make",
        Theme::dark(),
        &|b| {
            b.set_rig(sample_rig());
            b.set_machine(SAMPLE_MACHINE);
            b.fix_set_clock(SAMPLE_CHECKED);
            b.go_source(source("Sets"));
            b.input(Input::Sets(SetInput::Row(1)));
            b.input(Input::Sets(SetInput::Button(SetButton::CheckSet)));
        },
    )?;
    // The SD card place: a stand-in card beside the library, opened read
    // only as the app opens the real one (step S1 of the SD card plan).
    let card = fill_card(&lib, &data.join("sd-card-stand-in"))?;
    let open = |b: &mut Browser, dirty: bool| {
        b.go_source(source("SD card"));
        b.library().set_card(Some(card.clone()));
        b.set_card(CardState::Open {
            about: "exFAT, 63.9 GB".into(),
            dirty,
            unclean: None,
        });
    };
    shot(
        "24-sd-card-opening",
        "The SD card place, just tapped: the MPC opens the card read only (a few seconds)",
        Theme::dark(),
        &|b| {
            b.library().set_card(None);
            b.go_source(source("SD card"));
        },
    )?;
    shot(
        "25-sd-card-open",
        "The SD card open, read only: its folders and sounds as a place's, what it is at the top; a sound has Load on A5, Next pad hit, Audition and Copy (Copy, then Paste in a place, puts it in the library)",
        Theme::dark(),
        &|b| {
            b.set_pad_target(Some("A5".into()));
            open(b, false);
            select(b, "Rhodes chord.wav");
        },
    )?;
    shot(
        "26-sd-card-folder",
        "A folder on the card, a sound selected and copied: Copied shows under the list, ready to Paste in Samples",
        Theme::dark(),
        &|b| {
            b.set_pad_target(Some("A5".into()));
            open(b, false);
            crate::sample::open(b, "Breaks");
            select(b, "Break 92 bpm.wav");
            b.input(Input::Button(Button::Copy));
        },
    )?;
    shot(
        "27-sd-card-not-safely-removed",
        "A card that wasn't safely removed last time (its in-use mark still set): it opens read only all the same, and says to check it on a computer",
        Theme::dark(),
        &|b| open(b, true),
    )?;
    shot(
        "28-sd-card-no-card",
        "No card in the slot: the place says so, and a tap on SD card tries again",
        Theme::dark(),
        &|b| {
            b.library().set_card(None);
            b.go_source(source("SD card"));
            b.set_card(CardState::NotOpened(
                "There is no card in the SD slot.".into(),
            ));
        },
    )?;
    // Open for saving (the SD card plan's B3, screens 3a to 3c): the card's
    // MPFree folder changes, nothing else on it does.
    fill_card_folder(&lib, &data.join("sd-card-stand-in"))?;
    let saving = |b: &mut Browser| {
        b.set_pad_target(Some("A5".into()));
        b.go_source(source("SD card"));
        b.library().set_card(Some(card.clone()));
        b.library().set_card_saves(true);
        b.set_card(CardState::Open {
            about: "exFAT, 63.9 GB".into(),
            dirty: false,
            unclean: None,
        });
    };
    shot(
        "29-sd-card-saving",
        "Inside the card's MPFree folder, the card open for saving: Paste and New folder at the top, Rename, Copy, Cut and Delete for the sound; a sound copied from the card's Breaks pasted there, said in the card's words",
        Theme::dark(),
        &|b| {
            saving(b);
            into(b, "Breaks");
            select(b, "Kick 01.wav");
            b.input(Input::Button(Button::Copy));
            b.back();
            into(b, mpfree_library::CARD_FOLDER);
            into(b, "Samples");
            b.input(Input::Button(Button::Paste));
        },
    )?;
    shot(
        "30-sd-card-elsewhere",
        "Elsewhere on a card open for saving: look, load, copy at the top; Rename, Cut and Delete faint, and a tap on one says only the card's MPFree folder changes",
        Theme::dark(),
        &|b| {
            saving(b);
            into(b, "Breaks");
            select(b, "Break 92 bpm.wav");
            b.input(Input::Button(Button::Rename));
        },
    )?;
    shot(
        "31-sd-card-delete-for-good",
        "Delete in the card's MPFree folder asks first: the card has no Trash, so it goes for good",
        Theme::dark(),
        &|b| {
            saving(b);
            into(b, mpfree_library::CARD_FOLDER);
            into(b, "Samples");
            select(b, "Kick 03.wav");
            b.erase();
        },
    )?;
    // Projects with the card's beside the stick's (screen 5a): Tape loops
    // saved on the card.
    lib.set_card(Some(card.clone()));
    lib.set_card_saves(true);
    save_card_project(&lib)?;
    shot(
        "32-projects-card",
        "Projects while the SD card is open: the card's projects beside the stick's, each saying which drive it is on; Tape loops, on the card, has Earlier saves, Rename, Copy to the stick and Delete",
        Theme::dark(),
        &|b| {
            saving(b);
            b.go_source(source("Projects"));
            select(b, "Tape loops");
        },
    )?;
    // Save as with Save to (screen 4a): the card first, each drive's room.
    lib.set_room_probe(sample_room);
    shot(
        "33-save-as-save-to",
        "Save as while the SD card is open for saving: Save to, the SD card picked (its MPFree / Projects) or the USB stick, each with its room, and the button saying where it saves",
        Theme::dark(),
        &|b| {
            saving(b);
            b.go_source(source("Projects"));
            b.save_as(1_794_431_040);
            type_over(b, "Night drive 2");
        },
    )?;
    // Saving Tape loops with the card out (screen 4b): two takes on it.
    shot(
        "34-save-card-out",
        "Saving a project that is on the SD card while the card is out: put it back to save there, or save it on the USB stick, the card's copy as it was; two takes on the card wait for it",
        Theme::dark(),
        &|b| {
            saving(b);
            b.go_source(source("Projects"));
            select(b, "Tape loops");
            b.push();
            b.library().set_card(None);
            b.library().set_card_saves(false);
            b.set_card(CardState::Closed);
            let card = Path::new("/run/sd-card-out/MPFree/.work/audiotracks");
            let snap = Snapshot {
                meta: Meta {
                    name: "Tape loops".into(),
                    tempo: 84.0,
                    ..Meta::default()
                },
                parts: vec![("transport".into(), "bpm = 84\n".into())],
            };
            b.save_with(
                snap,
                vec![
                    mpfree_library::NewSample::file("take_3.wav", card.join("take_3.wav")),
                    mpfree_library::NewSample::file("take_4.wav", card.join("take_4.wav")),
                ],
                1_794_431_100,
            );
        },
    )?;
    // A last save that doesn't check (screen 5b): Tape loops opened, and
    // the sheet as an open that fell back to the save before shows it
    // (the library's side has its own tests; nothing on the card is
    // changed for a sample).
    shot(
        "35-opened-earlier",
        "A project whose last save doesn't check (cut off when the card came out or the power went) opens from the save before: the sheet says when each was made, that nothing was deleted, and offers Earlier saves",
        Theme::dark(),
        &|b| {
            saving(b);
            b.go_source(source("Projects"));
            select(b, "Tape loops");
            b.push();
            let tape = Library::card_projects().join("Tape loops").unwrap();
            b.opened_earlier(
                tape,
                mpfree_library::FellBack {
                    last: Some(1_794_431_160),
                    version: "1794429660-1".into(),
                    saved: 1_794_429_660,
                    from_stick: false,
                },
            );
        },
    )?;
    lib.set_card_saves(false);
    // Check card and Repair the card (the SD card plan's B4a, screens 8a
    // to 8c): a card Akai's system had, so marked in use, open read only
    // on a stick that saves to cards.
    let marked = |b: &mut Browser| {
        b.set_pad_target(Some("A5".into()));
        b.go_source(source("SD card"));
        b.library().set_card(Some(card.clone()));
        b.library().set_card_saves(false);
        b.set_card(CardState::Open {
            about: "exFAT, 63.9 GB".into(),
            dirty: true,
            unclean: Some(crate::state::Unclean::Marked),
        });
    };
    shot(
        "36-sd-card-check",
        "A card that wasn't put away cleanly, on a stick that saves to cards: read only, the note says why, and Check card reads the whole card without changing anything",
        Theme::dark(),
        &|b| marked(b),
    )?;
    let checked = crate::state::CardCheck {
        files: Some(4490),
        marked: true,
        ..Default::default()
    };
    shot(
        "37-sd-card-checked",
        "What Check card found: the card's files check clean, its mark is still set (as Akai's system leaves it); Repair… or Not now",
        Theme::dark(),
        &|b| {
            marked(b);
            b.card_checked(Ok(checked.clone()), 1_794_440_000);
        },
    )?;
    shot(
        "38-sd-card-repair",
        "Repair asks first: what the MPC's repair can do to files anywhere on the card, and how long it takes; Cancel is picked",
        Theme::dark(),
        &|b| {
            marked(b);
            b.card_checked(Ok(checked.clone()), 1_794_440_000);
            b.push();
        },
    )?;
    lib.set_card(None);
    Ok(out)
}

/// The samples' drives' room ([`Library::set_room_probe`]): 41.2 GB free
/// on the stand-in SD card (a folder `sd-card-stand-in`, or the manual
/// shots' `card`), 12.4 GB on the stick, as screen 4a has them.
pub fn sample_room(p: &Path) -> Option<u64> {
    let card = p
        .components()
        .any(|c| c.as_os_str() == "sd-card-stand-in" || c.as_os_str() == "card");
    Some(if card { 41_200_000_000 } else { 12_400_000_000 })
}

/// Clears the keyboard's text and types `text` (Shift for a capital).
pub fn type_over(b: &mut Browser, text: &str) {
    for _ in 0..80 {
        b.input(Input::Key(Key::Backspace));
    }
    for c in text.chars() {
        if c == ' ' {
            b.input(Input::Key(Key::Space));
            continue;
        }
        if c.is_ascii_uppercase() {
            b.input(Input::Key(Key::Shift));
        }
        b.input(Input::Key(Key::Char(c.to_ascii_lowercase())));
    }
}

/// Saves Tape loops, the samples' project on the SD card (the SD card
/// plan's screen 5a), in the card's MPFree / Projects. The card must be
/// set on `lib` and open for saving.
pub fn save_card_project(lib: &Library) -> Result<Loc, String> {
    let tape = Library::card_projects()
        .join("Tape loops")
        .map_err(|e| e.to_string())?;
    let snap = Snapshot {
        meta: Meta {
            name: "Tape loops".into(),
            tempo: 84.0,
            created: 1_794_400_000,
            saved: 1_794_431_040,
            app: "preview".into(),
            ..Meta::default()
        },
        parts: vec![("transport".into(), "bpm = 84\n".into())],
    };
    lib.save_project(&tape, &snap, 10)
        .map_err(|e| e.to_string())?;
    Ok(tape)
}

/// The rig the set samples know: two keyboards and a footswitch, the Nord
/// not plugged in.
pub fn sample_rig() -> Vec<RigThing> {
    [
        ("Keystep 37", true),
        ("Nord Electro", false),
        ("FS-6", true),
    ]
    .into_iter()
    .map(|(name, connected)| RigThing {
        name: name.into(),
        connected,
    })
    .collect()
}

/// What the check view's samples say of the MPC: 1,450 MB free for songs
/// and 11.8 GB free on the stick.
pub const SAMPLE_MACHINE: mpfree_library::preflight::Machine = mpfree_library::preflight::Machine {
    free_for_songs: Some(1_450_000_000),
    stick: Some((true, 11_800_000_000)),
};

/// When the check view's samples were checked (a fixed time, so they draw
/// the same every run).
pub const SAMPLE_CHECKED: u64 = 1_795_460_640;

/// Sounds for the check view's samples (live shows B2): each of the sets'
/// songs gets a sound, a second for Glass harbour, and its list of files;
/// then Glass harbour's strings go to the Trash, so the check finds a file
/// missing, as the approved board draws it. Call after [`fill_sets`].
pub fn fill_set_files(lib: &Library) -> Result<(), String> {
    let e = |err: std::io::Error| err.to_string();
    let p = Loc::top(Place::Projects);
    for (k, name) in [
        "Lanterns",
        "Copper sky",
        "Undertow",
        "Glass harbour",
        "Paper moons",
        "Slow signal",
        "Kite string",
        "Night drive",
        "Sunday chops",
    ]
    .into_iter()
    .enumerate()
    {
        let loc = p.join(name).map_err(e)?;
        let samples = loc.join("samples").map_err(e)?;
        if lib.list(&samples).is_err() {
            lib.new_folder(&loc, "samples").map_err(e)?;
        }
        // Half a second to a second and a half of stereo, so each song
        // keeps a different amount.
        let frames = 22_050 * (1 + k as u32 % 3);
        let wav = mpfree_library::audio::wav_bytes(44_100, 2, 16, frames);
        lib.write_new(&samples, "pad.wav", &wav).map_err(e)?;
        let strings = (name == "Glass harbour")
            .then(|| lib.write_new(&samples, "strings.wav", &wav))
            .transpose()
            .map_err(e)?;
        lib.update_manifest(&loc).map_err(e)?;
        // Its manifest lists strings.wav; then it goes to the Trash.
        if let Some(strings) = strings {
            lib.delete(&strings).map_err(e)?;
        }
    }
    Ok(())
}

/// Songs and three sets for the Sets samples: Friday at the Lantern (nine
/// songs, checked: one not ready, one with limits), Sunday rehearsal (all
/// ready) and Festival short set (not checked yet). The checks are kept in
/// the sets, at a fixed time, so the screens are the same every run.
pub fn fill_sets(lib: &Library) -> Result<(), String> {
    let e = |err: std::io::Error| err.to_string();
    let p = Loc::top(Place::Projects);
    let mut ids = std::collections::HashMap::new();
    for (name, tempo) in [
        ("Lanterns", 104.0),
        ("Copper sky", 96.0),
        ("Undertow", 78.0),
        ("Glass harbour", 110.0),
        ("Paper moons", 120.0),
        ("Slow signal", 84.0),
        ("Kite string", 100.0),
        ("Night drive", 92.0),
        ("Sunday chops", 88.0),
    ] {
        let loc = p.join(name).map_err(e)?;
        let id = match lib.project_meta(&loc) {
            Ok(m) if !m.id.is_empty() => m.id,
            _ => {
                let snap = Snapshot {
                    meta: Meta {
                        name: name.into(),
                        tempo,
                        created: 1_794_400_000,
                        saved: 1_794_430_000,
                        app: "preview".into(),
                        // The format the pad player opens, so a sample
                        // set's songs open (the sampler's step 14 made
                        // older formats refused).
                        extra: vec![(
                            mpfree_library::project::PARTS_FORMAT_KEY.to_string(),
                            mpfree_library::project::PARTS_FORMAT.to_string(),
                        )],
                        ..Meta::default()
                    },
                    parts: vec![("transport".into(), format!("bpm = {tempo}\n"))],
                };
                lib.save_project(&loc, &snap, 10).map_err(e)?.id
            }
        };
        ids.insert(name, (id, (tempo * 10.0) as u32));
    }
    const CHECKED: u64 = 1_794_510_000;
    let song = |name: &str, starts: Starts, ends: Ends, check: Option<SongCheck>| {
        let (id, tempo_x10) = ids.get(name).cloned().unwrap_or_default();
        let mut s = SetSong::new(&id, name);
        s.starts = starts;
        s.ends = ends;
        s.check = check.map(|c| (CHECKED, SongCheck { tempo_x10, ..c }));
        s
    };
    let ready = || Some(SongCheck::default());
    let mut night = song("Night drive", Starts::Stopped, Ends::Finish, ready());
    night.needs = vec![Need {
        name: "Keystep 37".into(),
        needed: true,
    }];
    night.set_notes("F minor, count in 4 on the hats. Sam starts the Rhodes riff; drums come in at bar 9. Chorus twice at the end if the room is up for it.");
    let mut moons = song(
        "Paper moons",
        Starts::CountIn,
        Ends::Cut,
        Some(SongCheck {
            limits: vec!["Nord Electro isn\u{2019}t connected".into()],
            ..SongCheck::default()
        }),
    );
    moons.needs = vec![Need {
        name: "Nord Electro".into(),
        needed: false,
    }];
    let friday = Set {
        media: None,
        songs: vec![
            song("Lanterns", Starts::CountIn, Ends::Cut, ready()),
            song("Copper sky", Starts::Playing, Ends::Finish, ready()),
            song("Undertow", Starts::Stopped, Ends::Fade(6), ready()),
            night,
            song(
                "Glass harbour",
                Starts::Stopped,
                Ends::Finish,
                Some(SongCheck {
                    not_ready: vec!["the file samples/strings.wav is missing".into()],
                    ..SongCheck::default()
                }),
            ),
            moons,
            song("Slow signal", Starts::Stopped, Ends::Finish, ready()),
            song("Sunday chops", Starts::Stopped, Ends::Finish, ready()),
            song("Kite string", Starts::Playing, Ends::Cut, ready()),
        ],
        extra: Vec::new(),
    };
    let sunday = Set {
        media: None,
        songs: vec![
            song("Sunday chops", Starts::Stopped, Ends::Finish, ready()),
            song("Slow signal", Starts::Stopped, Ends::Fade(4), ready()),
            song("Kite string", Starts::Playing, Ends::Finish, ready()),
        ],
        extra: Vec::new(),
    };
    let festival = Set {
        media: None,
        songs: vec![
            song("Lanterns", Starts::CountIn, Ends::Cut, None),
            song("Copper sky", Starts::Playing, Ends::Finish, None),
        ],
        extra: Vec::new(),
    };
    for (name, set) in [
        ("Friday at the Lantern", friday),
        ("Sunday rehearsal", sunday),
        ("Festival short set", festival),
    ] {
        let loc = lib.new_set(name).map_err(e)?;
        lib.save_set(&loc, &set).map_err(e)?;
    }
    Ok(())
}

/// What the app tells the Export panel in the samples.
fn export_setup(arrangement: bool) -> ExportSetup {
    ExportSetup {
        arrangement: arrangement.then(|| "3:50, 96 bars".to_string()),
        from_bar: 9,
        mode: "Fast, quiet: faster than real time, the speakers quiet (Prefs > Export)".into(),
        stems: 8,
        tracks_arrangement: (9, 5),
        tracks_bars: (7, 5),
        folder: "Recordings / Night drive 2026-11-14 01.32".into(),
        format: crate::export::ExportFormat {
            bits: crate::export::ExportBits::I24,
            rate: 44_100,
        },
        by: crate::export::StemsBy::Channel,
    }
}
