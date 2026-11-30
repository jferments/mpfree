//! A whole MPFree session without the MPC: the screen ([`Player`]) and the
//! control side behind it (the app, the mixer, the time engine, the looper
//! and the chain editor) wired as `player_session` wires them, so a test can
//! do what a musician does, step by step, and check both the screen and the
//! engines after each step.
//!
//! What goes through the same code as on the MPC: every touch (through
//! [`Player::touch`]), every screen action and app effect for the control
//! side ([`crate::desk::Desk`], which `player_session` calls too), the
//! buttons, the wheel and the Q-Link cards (through [`App`]'s own entry
//! points), and the time engine's periods (with the per-track arps, as
//! `player_session` runs them).
//!
//! What is mirrored here, because it is the audio loop's and needs the
//! sound card or the kits on disk: the pads (as `player_session` hands them
//! to the app and the time engine), the kit changes, the synth's settings,
//! and the boxes the screen lends the audio thread (the Sample tab's kit
//! views, the preview, the line input, the grain cloud), which come back at
//! once. No sound is rendered: the time engine's notes are counted as hits.

use crate::app::{self, App, Effect, View};
use crate::gui::{self, FromUi, Player, ToUi};
use crate::{
    audiotracks, cores, desk, looping, midi_in, mixing, modpanels, synth, time, undo, Out,
};
use mpfree_ui::{Fonts, PageTarget, Tone};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};

const RATE: u32 = crate::RATE;
const PERIOD: usize = crate::PERIOD;
/// How long one period is, in seconds.
pub const PERIOD_S: f64 = PERIOD as f64 / RATE as f64;
/// The device's default level: 6 dB under a 0 dB top (`--gain-db`).
const MAX_DB: f32 = 0.0;

/// The time engine's notes, counted (the sampler would play them).
#[derive(Default)]
pub struct Hits {
    /// (pad, velocity) for every note the clips and the arps started.
    pub on: Vec<(usize, u8)>,
    /// Every note started, with the track it came from and when.
    pub played: Vec<Played>,
    /// The session's time at the period's start (seconds).
    base: f64,
    /// This period's events as MIDI Out would read them, for an export's
    /// MIDI file: handed to the export's tap after the period, as
    /// main.rs's pads hand them over (export.rs).
    tapped: Vec<(mpfree_play::Out, crate::midi_out::NoteIs<'static>)>,
    /// This period's hits and releases (pad, velocity, offset), for the
    /// sounding kit when the session has one ([`Session::make_sounds`]).
    queued: Vec<(usize, u8, u32)>,
    released: Vec<(usize, u32)>,
    /// This period's locks on a kit pad's sound (address, value, offset),
    /// for the sounding kit, which takes them before the period's hits.
    lock_queue: Vec<(mpfree_play::mpfree_param::ParamAddr, Option<f32>, u32)>,
    /// Every lock on a pad's sound or an instrument the clips played, in
    /// order (`None`: its end), as main.rs's pads take them.
    pub locked: Vec<(mpfree_play::mpfree_param::ParamAddr, Option<f32>)>,
    /// While an export's replay plays one track alone: the other tracks'
    /// notes are kept quiet, as main.rs's pads keep them (`export::quiets`;
    /// every track plays the pads here).
    pub only: Option<mpfree_export::Only>,
}

/// A note the time engine started, with its track: what a test of a whole
/// song reads to see which tracks played in which section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub track: usize,
    /// The pad (or note) it played.
    pub note: u8,
    pub velocity: u8,
    /// Seconds into the session.
    pub at: f64,
}

impl Hits {
    /// Kept quiet by an export's replay of another track.
    fn quiet(&self, o: &mpfree_play::Out) -> bool {
        crate::export::quiets(self.only, o.track, true, o.event)
    }

    fn note(&mut self, o: &mpfree_play::Out) {
        if let mpfree_play::Event::NoteOn { note, velocity } = o.event {
            self.played.push(Played {
                track: usize::from(o.track),
                note,
                velocity,
                at: self.base + f64::from(o.offset) / f64::from(RATE),
            });
        }
    }
}

impl time::Pads for Hits {
    fn hit_at(&mut self, _track: u16, pad: usize, velocity: u8, offset: u32) -> bool {
        self.on.push((pad, velocity));
        self.queued.push((pad, velocity, offset));
        true
    }
    fn release_at(&mut self, _track: u16, pad: usize, offset: u32) {
        self.released.push((pad, offset));
    }
    fn stop_all(&mut self) {}
    fn pressure_at(&mut self, _track: u16, _pad: usize, _value: u8, _offset: u32) {}
    // A pad's sound or an instrument takes its locks, as main.rs's pads do.
    fn lock_at(
        &mut self,
        addr: mpfree_play::mpfree_param::ParamAddr,
        value: Option<f32>,
        offset: u32,
    ) -> bool {
        use mpfree_play::mpfree_param::Owner;
        match addr.owner {
            Owner::Pad(..) if crate::sampler::PadParam::of(addr.param).is_some() => {
                self.lock_queue.push((addr, value, offset));
            }
            Owner::Inst(_) => {}
            _ => return false,
        }
        self.locked.push((addr, value));
        true
    }
    // Every event goes on as usual; the notes are written down first.
    fn out(&mut self, o: &mpfree_play::Out) -> bool {
        use mpfree_play::Event;
        if self.quiet(o) {
            return true;
        }
        self.note(o);
        let pad = match o.event {
            Event::NoteOn { note, .. } | Event::NoteOff { note } | Event::Pressure { note, .. } => {
                usize::from(note)
            }
            _ => 0,
        };
        self.tapped.push((
            *o,
            crate::midi_out::NoteIs::Pad(crate::midi_out::kit_notes(pad)),
        ));
        false
    }
    // A live note records as its pad, and its notes are the pad's number:
    // the session doesn't tell the time engine which tracks play notes
    // (`TimeHost::set_notes_tracks`), so its takes stay pad hits.
    fn live(&mut self, o: &mpfree_play::Out) -> time::Heard {
        use crate::midi_out::{kit_notes, NoteIs};
        use mpfree_play::Event;
        use time::Heard;
        if self.quiet(o) {
            return Heard::NONE;
        }
        self.note(o);
        // As main.rs's pads: the MIDI file gets what MIDI Out would.
        let is = match o.event {
            Event::NoteOn { note, .. } if note < 16 => NoteIs::Pad(kit_notes(usize::from(note))),
            _ => NoteIs::Pad(&[]),
        };
        self.tapped.push((*o, is));
        match o.event {
            Event::NoteOn { note, velocity } => {
                self.on.push((usize::from(note), velocity));
                self.queued.push((usize::from(note), velocity, o.offset));
                Heard::pad(o.event)
            }
            Event::NoteOff { note } => {
                self.released.push((usize::from(note), o.offset));
                Heard::pad(o.event)
            }
            _ => Heard::NONE,
        }
    }
}

/// The screen and the control side, as on the MPC.
pub struct Session {
    pub screen: Player,
    pub app: App,
    pub mix: mixing::MixHost,
    pub time: time::TimeHost,
    pub panels: modpanels::Panels,
    pub looper: looping::LoopHost,
    /// The one history across the engines (phase 4d.1), as main.rs.
    one_undo: crate::one_undo::OneUndo,
    /// The Play page's Loop group (4e.1), as main.rs keeps it.
    loop_group: crate::loop_group::LoopGroup,
    /// A loop cell's Print under way (audio tracks 5e), as main.rs.
    loop_prints: crate::loop_print::LoopPrints,
    loop_overdubs: crate::loop_overdub::LoopOverdubs,
    /// The tempo a free first loop set, for the app at the next period
    /// (main.rs's `loop_tempo`).
    loop_tempo: Option<f64>,
    /// The audio tracks on the Song view's lanes (a short memory: the
    /// tests record no takes).
    pub tracks: audiotracks::TrackHost,
    /// The waiting cues' needs last handed to the tracks and the looper,
    /// and the loops on keep pitch last handed to the time engine (5d.4d),
    /// as main.rs keeps them. Copy waits are off here unless a test turns
    /// them on (`TimeHost::set_copy_waits`).
    needs_rev: u64,
    loop_keeps: [(u128, f64); mpfree_looper::MAX_LOOPS],
    /// What a snap is told of recorded audio, for a test that needs the
    /// audio tracks to hold recordings without recording one (None: the
    /// audio tracks' own answer).
    pub recorded_audio: Option<bool>,
    pub music: midi_in::MusicIn,
    pub synth: cores::SynthSlot,
    pub level_db: f32,
    /// Every line the control side wrote to the log, in order.
    pub lines: Vec<String>,
    /// Every action the screen sent, in order (short form).
    pub sent: Vec<String>,
    /// The buttons' lights as last sent (by button number).
    pub lights: [u8; 128],
    /// The lights that reach the controller, as main.rs sends them: only
    /// those Akai's app was seen lighting (`akai::app_lights`), so a light
    /// for a made-up button number never shows here.
    pub sent_lights: [u8; 128],
    /// The notes the time engine played.
    pub hits: Hits,
    /// Following another device's clock ([`Session::clock`]), and its
    /// bytes for the next period.
    follow: Option<time::Follow>,
    clock_bytes: Vec<u8>,
    /// A kit that sounds, when a test asks for one ([`Session::make_sounds`]):
    /// the pads then play into the mixer, as main.rs's sampler plays them.
    pub sounds: Option<crate::sampler::Player>,
    /// The sound loop's side of an export (export.rs).
    pub export: crate::export::Host,
    /// Every period's master output, while a test asks for it.
    pub heard: Option<Vec<f32>>,
    /// Controls a walk pressed that did nothing (see `walk.rs`).
    pub dead: Vec<String>,
    /// The kit the pads play: the armed track's (the synth is the last).
    pub kit: usize,
    /// Whether the armed track plays the synth (the pads play it then).
    pub synth_on: bool,
    /// What each track plays, as main.rs keeps it.
    pub track_kits: crate::sampler::TrackKits,
    /// What each instrument plays in, as main.rs hands it over (tunings
    /// step T5).
    tunings_handed: Box<crate::TuningsHanded>,
    /// The project's instruments, as main.rs keeps them.
    pub instrument_list: crate::instrument_list::InstrumentList,
    /// The tracks' own instruments and sends the screen was last told of,
    /// as main.rs keeps them.
    sounds_shown: gui::TrackSounds,
    sends_shown: gui::TrackSends,
    /// Where REC would record the pads' synth, as the screen last heard it.
    plan_shown: Option<crate::app::RecPlan>,
    /// The name of the instrument the host's pads player plays, as the
    /// screen last heard it (step 6, as main.rs).
    pads_host_shown: Option<&'static str>,
    /// What the screen shows the pads play, and their bank's letter (step
    /// 6c), as main.rs.
    pads_shown: (crate::app::PadFocus, Option<usize>),
    /// Each kit's tuning as the Pads tab's Edit pad last showed it.
    kit_tunings_shown: Option<(
        mpfree_tuning::TuningPick,
        [Option<mpfree_tuning::TuningPick>; crate::instrument_list::KITS],
    )>,
    /// Who plays the Synth tab's instrument, as last shown (step 8b).
    who_shown: Option<String>,
    /// The time engine's REDOs seen so far, as player_session keeps them.
    redos_seen: u64,
    /// Messages for the screen that found it gone (none expected).
    pub quit: bool,
    kits: usize,
    /// STEP SEQ's pads held as steps (step_keys.rs).
    step_keys: crate::step_keys::StepKeys,
    /// The pads pressed as TRACK MUTE's keys, so their release is theirs
    /// too.
    mute_pressed: [bool; 16],
    /// The synth chosen for the pads, as main.rs keeps it: the pads play
    /// the shared synth on their own while the armed track plays something
    /// else, the pads held on it, and every hit it played (pad, velocity).
    preview_on: bool,
    preview_held: [bool; 16],
    /// The pads held on the instrument the host's pads player plays (step
    /// 6), as main.rs's.
    host_held: [bool; 16],
    /// The kit chosen for the pads that plays on its own (sampler step
    /// 15), as main.rs's `pads_preview`, and the kit and pad each pad held
    /// on it hit.
    kit_preview: Option<usize>,
    kit_held: [Option<(usize, usize)>; 16],
    /// Keys playing the pads' synth while the pads play it on their own
    /// (step 7b, as main.rs).
    keys_on_pads: crate::KeysOnPads,
    /// The pads' layers beyond the first (step 11a), as main.rs's.
    pub(crate) pad_layers: crate::PadLayers,
    /// The pads' arp (sampler step 15c), as main.rs's, and what the pads
    /// played on their own when it last looked.
    pads_arp: crate::PadsArp,
    arp_preview: Option<crate::PadsPreview>,
    /// The pads' own hits and keys into the track recording what they
    /// play on their own (sampler step 15c), as main.rs.
    pads_rec: crate::PadsRec,
    /// What the pads' arp played: where, the note and its velocity.
    pub arp_played: Vec<(crate::PadsPreview, u8, u8)>,
    /// The synths MIDI routes name (step 11e), as main.rs's.
    pub(crate) route_synths: crate::RouteSynths,
    /// What the pads play with their layers, as the screen last heard it.
    layers_shown: [Option<&'static str>; crate::instruments::PAD_LAYERS],
    pub previewed: Vec<(usize, u8)>,
    /// Loop pads' hits waiting for the launch line (sampler R5.3b), as
    /// player_session keeps them: the pads pressed but not yet sounded,
    /// how many found the table full, and how many STOP dropped.
    awaiting: [bool; 16],
    /// The source bank the screen was last told the pads play (sampler
    /// step 15e), as main.rs.
    kit_source: Option<usize>,
    /// The pads' kit layers the screen was last told of (step 15e's
    /// follow-up), as main.rs.
    layer_kits: Option<[Option<(u8, u8)>; crate::instruments::PAD_LAYERS - 1]>,
    waits_full: u64,
    stop_dropped: usize,
    waiting_shown: u16,
    /// The loop keys held (SHIFT + SAMPLER on the Looper tab).
    keys_held: crate::perform_pads::Held,
    /// Controls learned on the looper (its footswitch), as player_session
    /// keeps them.
    remote: crate::remote::Remote,
    /// Keys learned on the Perform pads (Learn a key), as player_session
    /// keeps them.
    perform_keys: crate::remote::PerformKeys,
    out: Out,
    to_screen: Receiver<ToUi>,
    /// The app's effects waiting for the desk (a test may add some).
    pub fx: Vec<Effect>,
    kit_to: Option<usize>,
    /// The boxes the screen lent the audio thread.
    preview: Option<Box<crate::preview::Preview>>,
    rec_feed: Option<Box<crate::sampler::RecFeed>>,
    /// The line input's sound ([`Session::line_in`]): a sine of this many
    /// Hz, and where it is in its cycle.
    line_tone: Option<f32>,
    line_phase: f32,
    /// The recorder's Gain on the line input, linear, and where the last
    /// period's ramp ended (as main.rs).
    rec_gain: (f32, f32),
    cloud: Option<Box<crate::sampler::Cloud>>,
    /// Simulated time: periods run, and the clock the rate limits read.
    periods: u64,
    t0: Instant,
    /// The screen as last drawn (only what changed is drawn again).
    canvas: mpfree_ui::SoftCanvas,
    /// UNDO on the Synth tab and the mixer: their turns, as the audio loop
    /// keeps them, and whether each had something to undo when last told.
    synth_turns: undo::Turns<u16>,
    /// The presets the tracks' own synths play, and the preset picker's
    /// try (presets.rs), as main.rs keeps them.
    pub presets: crate::presets::TrackPresets,
    mix_turns: crate::mixturns::MixTurns,
    turns_told: (bool, bool, bool),
    /// Your XY layouts in the song, as main.rs keeps them, and whether a
    /// project's layout waits for its mixer to play.
    pub xy_yours: crate::xy_song::XySong,
    xy_opening: bool,
    /// Stay's turns on a layout of yours, for UNDO (main.rs's own).
    xy_turns: crate::xy_song::XyTurns,
    /// The XY pad's gestures recording (`xy_rec.rs`).
    xy_rec: crate::xy_rec::XyRec,
    /// Play's learned controls (Learn's Play card) between periods, as
    /// main.rs keeps them: the XY pad's buttons press once past the
    /// middle.
    play_moves: crate::remote::PlayMoves,
    /// A set's song ending (live shows B1), as main.rs's audio loop runs
    /// it: its fade, and silence once over.
    song_end: crate::song_end::SongEnd,
    /// Soundcheck's Muted (live shows B2b), as main.rs keeps it: nothing
    /// heard once the period is measured.
    muted: bool,
    /// The library the browser saves projects into (`with_library`).
    pub library: Option<mpfree_library::Library>,
    /// A save asked for (SHIFT + BROWSE, Save in the browser), and the
    /// Looper's loops being read for it, as `player_session` keeps them.
    save_asked: bool,
    loops_saving: bool,
    audio_saving: bool,
    collect_now: bool,
    loops_held: Option<mpfree_looper::save::Saved>,
    audio_held: Option<mpfree_audiotracks::save::Saved>,
}

/// Every hardware button with a job, on a number of its own: the measured
/// ones as measured (REC, OVERDUB, UNDO and PLAY START among them, as on a
/// fresh MPC), the rest made up (on the MPC the control mapper finds them).
fn map_every_button(app: &mut App) {
    let mut next = 90u8;
    for c in app::mapper::CONTROLS.iter() {
        if matches!(c.job, app::mapper::Job::None | app::mapper::Job::Fixed(_)) {
            continue;
        }
        if app.map.of(c.job).is_none() {
            app.map.learn(c.job, Some(next));
            next += 1;
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// A session as `player_session` starts one: six kits and the synth, the
    /// app with every button known, and the screen on the Play page.
    pub fn new() -> Session {
        let (tx, to_screen) = sync_channel::<ToUi>(1 << 16);
        let out = Out {
            console: None,
            sink: Some(tx),
            dropped: 0,
            report: None,
            queued: None,
            last_draw: Instant::now(),
        };
        let mut app = App::new(RATE, false);
        map_every_button(&mut app);
        let level_db = MAX_DB - 6.0;
        let synth = cores::SynthSlot::new(synth::Synth::new(RATE));
        let mut kits = gui::sample_kits();
        let n = kits.len();
        kits.push(synth.kit_view());
        let time = time::TimeHost::new(RATE, app.settings.bpm).expect("the time engine starts");
        let mix = mixing::MixHost::new(RATE, level_db, MAX_DB);
        let panels = modpanels::Panels::new();
        let music = midi_in::MusicIn::new();
        let mut s = Session {
            screen: Player::new(Fonts::embedded(), gui::SCREEN, false, None),
            app,
            mix,
            time,
            panels,
            // Room for the looper phases' 4-second loops: three layers,
            // one more Redo can bring back, and what each first pass keeps
            // around it, with one more layer to move.
            looper: looping::LoopHost::new(RATE, 22),
            one_undo: crate::one_undo::OneUndo::default(),
            loop_group: crate::loop_group::LoopGroup::new(RATE),
            loop_prints: crate::loop_print::LoopPrints::default(),
            loop_overdubs: crate::loop_overdub::LoopOverdubs::default(),
            tracks: audiotracks::TrackHost::new(RATE, 2),
            needs_rev: 0,
            loop_keeps: [(0, 0.0); mpfree_looper::MAX_LOOPS],
            recorded_audio: None,
            music,
            synth,
            level_db,
            lines: Vec::new(),
            sent: Vec::new(),
            follow: None,
            clock_bytes: Vec::new(),
            lights: [0; 128],
            sent_lights: [0; 128],
            hits: Hits::default(),
            sounds: None,
            export: crate::export::Host::new(),
            heard: None,
            dead: Vec::new(),
            kit: 0,
            synth_on: false,
            track_kits: crate::sampler::TrackKits::new(n),
            tunings_handed: Box::new(crate::TuningsHanded::new()),
            instrument_list: {
                // Each kit place has its id, as main.rs's (step 14).
                let mut list = crate::instrument_list::InstrumentList::new();
                list.follow_kits(n);
                list
            },
            sounds_shown: [None; crate::instruments::HOLDERS],
            pads_host_shown: None,
            pads_shown: (crate::app::PadFocus::Track, None),
            kit_tunings_shown: None,
            who_shown: None,
            sends_shown: [None; crate::instruments::TRACKS],
            plan_shown: None,
            redos_seen: 0,
            quit: false,
            kits: n,
            step_keys: crate::step_keys::StepKeys::default(),
            mute_pressed: [false; 16],
            preview_on: false,
            preview_held: [false; 16],
            kit_preview: None,
            kit_held: [None; 16],
            host_held: [false; 16],
            keys_on_pads: crate::KeysOnPads::new(),
            pad_layers: crate::PadLayers::new(),
            pads_arp: crate::PadsArp::new(44_100, 120.0),
            arp_preview: None,
            pads_rec: crate::PadsRec::new(),
            arp_played: Vec::new(),
            route_synths: crate::RouteSynths::new(),
            layers_shown: [None; crate::instruments::PAD_LAYERS],
            previewed: Vec::new(),
            awaiting: [false; 16],
            kit_source: None,
            layer_kits: None,
            waits_full: 0,
            stop_dropped: 0,
            waiting_shown: 0,
            keys_held: crate::perform_pads::Held::default(),
            perform_keys: crate::remote::PerformKeys::default(),
            remote: crate::remote::Remote::new(),
            loop_tempo: None,
            out,
            to_screen,
            fx: Vec::new(),
            kit_to: None,
            preview: None,
            rec_feed: None,
            line_tone: None,
            line_phase: 0.0,
            rec_gain: (1.0, 1.0),
            cloud: None,
            periods: 0,
            t0: Instant::now(),
            canvas: mpfree_ui::SoftCanvas::new(gui::SCREEN.0, gui::SCREEN.1),
            xy_yours: crate::xy_song::XySong::default(),
            xy_opening: false,
            xy_turns: undo::Turns::default(),
            xy_rec: crate::xy_rec::XyRec::new(),
            play_moves: crate::remote::PlayMoves::default(),
            song_end: crate::song_end::SongEnd::new(RATE),
            muted: false,
            synth_turns: undo::Turns::default(),
            presets: crate::presets::TrackPresets::default(),
            mix_turns: undo::Turns::default(),
            turns_told: (false, false, false),
            library: None,
            save_asked: false,
            loops_saving: false,
            audio_saving: false,
            collect_now: false,
            loops_held: None,
            audio_held: None,
        };
        // What player_session shows before the sound starts.
        s.out.show(ToUi::Kits(kits));
        s.out.show(ToUi::Synth(s.synth.state()));
        s.out
            .show(ToUi::KitIds(Box::new(s.instrument_list.kit_ids())));
        // Simulated time runs far faster than it plays: smart loop end's
        // finder answers in the period that asks, as its thread would in
        // the time a period plays.
        s.looper.finder.inline = true;
        // Loops record by layers and play on their tracks, as main.rs sets
        // the looper (phase 4e.5: for everyone).
        s.looper.set_recordings(true);
        // The app has the list from the first period, as main.rs's (its
        // `list_changed` starts true), kits and all.
        let fx = s.app.set_instrument_list(&s.instrument_list);
        s.fx.extend(fx);
        let mut projects = vec![mpfree_sampler_ui::sample::project().0];
        projects.resize_with(n, mpfree_sampler::model::Project::new);
        s.out.show(ToUi::SampleKits {
            projects,
            rate: mpfree_sampler_ui::sample::RATE,
        });
        s.out.show(ToUi::Session("Akai session".into(), Tone::Good));
        s.out.show(ToUi::Settings(s.app.settings.clone()));
        s.out
            .show(ToUi::Time(Box::new(crate::time_state(&s.time, &s.tracks))));
        s.out.show(ToUi::Level { db: s.level_db });
        s.out
            .show(ToUi::Macros(Box::new(s.panels.macros_state(&s.mix))));
        s.out.show(ToUi::PlayLevels(s.mix.play_levels()));
        s.out.show(ToUi::IoModel(midi_in::io_model()));
        s.fx = s.app.start();
        s.settle();
        // The first fifth of a second: the built-in inserts (the DJ
        // filters, Perform FX) land, as they do before anyone can reach
        // the screen.
        s.run_for(0.2);
        s
    }

    /// A session with a library in `dir`, as `--data` gives the app one:
    /// BROWSE, Save, Open and New project work, as on the MPC. The
    /// browser's jobs run at once (no worker thread), so a test needs no
    /// waiting.
    pub fn with_library(dir: &std::path::Path) -> Session {
        let mut s = Session::new();
        let lib = mpfree_library::Library::at(dir).expect("a library in the scratch folder");
        s.screen
            .set_browser(mpfree_browser_ui::Browser::inline(lib.clone()), "");
        s.library = Some(lib);
        // What New project goes back to, as player_session sends it once
        // the mixer's own inserts are in.
        let d = s.defaults();
        s.out.show(ToUi::ProjectDefaults(Box::new(d)));
        s.settle();
        s
    }

    /// The engines' parts as they are now, as `player_session` makes New
    /// project's (call it on a fresh session for those).
    pub fn defaults(&self) -> crate::project::Defaults {
        crate::project::Defaults {
            tempo: self.app.settings.bpm,
            mixer: crate::project::mixer_text(&self.mix.mixer, self.mix.pad_mutes()),
            modu: self.mix.modu.save(),
            synth: crate::project::synth_text(&self.app.synth_settings(), &self.synth.sounds()),
        }
    }

    /// How many drum kits there are (the synth comes after them).
    pub fn kits(&self) -> usize {
        self.kits
    }

    /// The Sample page's kits `filled` hold the sample sounds (the
    /// session starts with kit 1's only, the rest empty), as the list's
    /// Kits side reads them.
    pub fn fill_kits(&mut self, filled: &[usize]) -> &mut Session {
        let projects = (0..self.kits)
            .map(|k| {
                if filled.contains(&k) {
                    mpfree_sampler_ui::sample::project().0
                } else {
                    mpfree_sampler::model::Project::new()
                }
            })
            .collect();
        self.out.show(ToUi::SampleKits {
            projects,
            rate: mpfree_sampler_ui::sample::RATE,
        });
        self.settle()
    }

    /// Seconds into the session.
    pub fn t(&self) -> f64 {
        self.periods as f64 * PERIOD_S
    }

    fn now(&self) -> Instant {
        self.t0 + Duration::from_secs_f64(self.t())
    }

    fn desk(&mut self) -> (desk::Desk<'_>, &mut Out) {
        (
            desk::Desk {
                app: &mut self.app,
                mix: &mut self.mix,
                time: &mut self.time,
                panels: &mut self.panels,
                looper: &mut self.looper,
                tracks: &mut self.tracks,
                music: &mut self.music,
                listed: &self.instrument_list,
                level_db: &mut self.level_db,
                max_db: MAX_DB,
                card: 0,
                undo: &mut self.one_undo,
            },
            &mut self.out,
        )
    }

    // ------------------------------------------------------------ the screen

    /// The page the screen shows ("Play", "Sample · Play", ...).
    pub fn page(&self) -> String {
        self.screen.page().to_string()
    }

    pub fn view(&self) -> View {
        self.screen.view()
    }

    /// The controls on the page now, as drawn (some widgets measure their
    /// controls as they paint, so the page is drawn first).
    pub fn controls(&mut self) -> Vec<PageTarget> {
        self.screen.ui.paint(&mut self.canvas);
        self.screen.ui.targets()
    }

    /// The control `widget/id` on the page whose label is `label` (or the
    /// first one, for an empty label).
    pub fn control(&mut self, widget: &str, id: &str, label: &str) -> Option<PageTarget> {
        self.controls().into_iter().find(|o| {
            o.widget == widget && o.target.id == id && (label.is_empty() || o.target.label == label)
        })
    }

    /// Show the steps (`"Beats"`: the Sequencer tab's Steps, which were
    /// Play's Beats view) or Play (`"All"`, its one view since the looper
    /// redesign's step 5), as a musician would: the tab.
    pub fn play_view(&mut self, name: &str) -> &mut Session {
        if name == "Beats" {
            return self.press("header", "tab", "Sequencer");
        }
        if self.view() != View::Play {
            self.press("header", "tab", "Play");
        }
        self
    }

    /// Arm the loop for REC as a musician would on Play: the loop row's
    /// Arm pill (Play's Loop view did it before the looper redesign's step
    /// 5). Already armed, it leaves it.
    pub fn arm_loop(&mut self) -> &mut Session {
        self.play_view("All");
        if self
            .control(crate::loop_row::LOOP_ROW, "arm", "Arm")
            .is_some()
        {
            self.press(crate::loop_row::LOOP_ROW, "arm", "Arm");
        }
        self
    }

    /// Press the control `widget/id` labelled `label` the way its gesture
    /// says (a tap, a drag or a long press), then let the session run a few
    /// periods. Panics, naming what the page has, when it is not there.
    pub fn press(&mut self, widget: &str, id: &str, label: &str) -> &mut Session {
        let Some(c) = self.control(widget, id, label) else {
            let have: Vec<String> = self
                .controls()
                .iter()
                .map(|o| format!("{}/{} \"{}\"", o.widget, o.target.id, o.target.label))
                .collect();
            panic!(
                "no {widget}/{id} \"{label}\" on {}; it has:\n{}",
                self.page(),
                have.join("\n")
            );
        };
        self.press_target(&c.target)
    }

    /// Rest a finger on the control `widget/id` labelled `label` for a
    /// second before lifting it, whatever its gesture (a step held on the
    /// Sequencer's Steps picks it), then let the session run a few
    /// periods. Panics when it is not there.
    pub fn hold_press(&mut self, widget: &str, id: &str, label: &str) -> &mut Session {
        let mut t = self
            .control(widget, id, label)
            .unwrap_or_else(|| panic!("no {widget}/{id} \"{label}\" on {}", self.page()))
            .target;
        t.gesture = mpfree_ui::Gesture::Hold;
        self.press_target(&t)
    }

    /// Press `t` as a finger would, and let the session run a few periods.
    /// Opens the list of kits as a musician would: what the pads play on
    /// Play's transport, or from any other page the Pads tab's Kit (the
    /// top bar's kit chip went in the Play, Pads and Sequencer redesign).
    pub fn open_kits(&mut self) -> &mut Session {
        if let Some(c) = self.control(crate::play_page::TRANSPORT, "pads", "") {
            return self.press_target(&c.target);
        }
        self.press("header", "tab", "Pads");
        let kit = self
            .control(mpfree_sampler_ui::pads_tab::BAR, "kit", "")
            .expect("the Pads tab's Kit")
            .target;
        self.press_target(&kit)
    }

    /// What the pads play, as Play's transport says it ("Track 1 ·
    /// Classic House · A"); empty off Play.
    pub fn pads_play(&mut self) -> String {
        self.control(crate::play_page::TRANSPORT, "pads", "")
            .map(|c| c.target.label)
            .unwrap_or_default()
    }

    /// Track `track` gets its own instrument, a copy of the synth's sound
    /// for `engine`, as the builder thread would put it in (the session
    /// builds none itself), and the app hears of it.
    pub fn give_own(&mut self, track: usize, engine: crate::synth::Engine) -> &mut Session {
        let (id, extras, values) = self.synth.sound_of(engine);
        let plugins = crate::plugins::Plugins::none();
        let made = crate::instruments::make(&plugins, id, &extras, &values, RATE, PERIOD)
            .expect("an engine's copy");
        let pads = self.synth.pads_for(engine);
        let tuning = self.synth.tuning_now();
        assert!(self.mix.instruments.put(track, made, pads, &tuning).is_ok());
        let held = self.mix.instruments.held(track);
        self.app.set_track_sound(track, held);
        self
    }

    /// Picks the synth from the list of kits (its last row) for the armed
    /// track, as taps would ([`Session::open_kits`]).
    pub fn pick_synth(&mut self) -> &mut Session {
        self.open_kits();
        let row = self
            .controls()
            .into_iter()
            .rfind(|c| c.widget == "kits" && c.target.id == "row")
            .expect("the synth's row");
        self.press_target(&row.target).run_for(0.2)
    }

    /// Types `number` ("-6.5") on the number pad showing and presses
    /// Enter, as taps on its keys would.
    pub fn type_number(&mut self, number: &str) -> &mut Session {
        use mpfree_ui::numpad::{NumPad, KEY_ENTER, KEY_MINUS, KEY_POINT};
        let r = self
            .screen
            .ui
            .rect_of(crate::gui::NUMPAD)
            .unwrap_or_else(|| panic!("no number pad on {}", self.page()));
        let keys: Vec<usize> = number
            .chars()
            .map(|c| match c {
                '-' => KEY_MINUS,
                '.' => KEY_POINT,
                d => d.to_digit(10).expect("a digit, a point or a minus") as usize,
            })
            .chain([KEY_ENTER])
            .collect();
        for k in keys {
            let (x, y) = NumPad::key_at(r, k);
            let at = mpfree_ui::Rect::new(x - 1, y - 1, 3, 3);
            self.press_target(&mpfree_ui::Target::tap("key", k, "", at));
        }
        self
    }

    pub fn press_target(&mut self, t: &mpfree_ui::Target) -> &mut Session {
        let acts = super::press(&mut self.screen, t);
        for a in acts {
            self.route(a);
        }
        self.run_periods(4)
    }

    /// The screen as drawn now, as RGB bytes.
    pub fn pixels(&mut self) -> Vec<u8> {
        self.screen.ui.paint(&mut self.canvas);
        self.canvas.to_rgb()
    }

    // ------------------------------------------------------- the hardware

    /// The number of the hardware button the control mapper calls `name`
    /// ("REC", "PLAY", "PAD BANK A/E", ...).
    pub fn button_note(&self, name: &str) -> u8 {
        let c = app::mapper::CONTROLS
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("no hardware control called {name}"));
        self.app.map.of(c.job).unwrap_or_else(|| {
            panic!("{name} has no job yet (the mapper writes its number down only)")
        })
    }

    /// Press and let go of a hardware button.
    pub fn button(&mut self, name: &str) -> &mut Session {
        let note = self.button_note(name);
        let t = self.t();
        let held =
            crate::erase_held_steps(&self.app, &mut self.step_keys, &mut self.time, note, true);
        self.fx.extend(held);
        let fx = self.app.button(note, true, t);
        self.fx.extend(fx);
        self.run_periods(2);
        let t = self.t();
        let fx = self.app.button(note, false, t);
        self.fx.extend(fx);
        self.run_periods(4)
    }

    /// A kit that sounds on the pads: pad `p` a short decaying tone of
    /// its own pitch (220 Hz times 2^(p/12)), so the mixer, the mixdown
    /// and the stems carry what the clips play.
    pub fn make_sounds(&mut self) -> &mut Session {
        let notes = mpfree_controller::mpc_one::PAD_NOTES;
        let tones: Vec<Vec<i16>> = (0..16)
            .map(|p| {
                let hz = 220.0 * 2f64.powf(f64::from(p) / 12.0);
                let n = (RATE / 10) as usize;
                (0..n)
                    .flat_map(|i| {
                        let t = i as f64 / f64::from(RATE);
                        let x = (t * hz * std::f64::consts::TAU).sin() * (-t * 30.0).exp();
                        let v = (x * 12000.0) as i16;
                        [v, v]
                    })
                    .collect()
            })
            .collect();
        let names: Vec<String> = (0..16).map(|p| format!("Tone {}", p + 1)).collect();
        let sounds: Vec<(u8, &str, &[i16])> = (0..16)
            .map(|p| (notes[p], names[p].as_str(), &tones[p][..]))
            .collect();
        let file = crate::kit::build_kits(&[("Tones", crate::kit::build(&sounds))]);
        let mut kits = crate::kit::parse_kits(&file).expect("the tones kit");
        self.sounds = Some(crate::sampler::Player::new(&mut kits, &notes, RATE).expect("a player"));
        // A new player starts in 12-TET: the next period hands it the tuning.
        self.tunings_handed.new_player();
        self
    }

    /// Follows another device's clock with these options (None: not), as
    /// the project's Tempo from does, and hands the time engine `bytes`
    /// from it at the next period's top.
    pub fn clock(&mut self, follow: Option<time::Follow>, bytes: &[u8]) -> &mut Session {
        self.follow = follow;
        self.clock_bytes.extend_from_slice(bytes);
        self.run_periods(1)
    }

    /// Runs the session until the screen says a line starting with
    /// `prefix` (after now), for at most `seconds` of the session's time
    /// and of the wall clock both; the line if it did.
    pub fn until_said_like(&mut self, prefix: &str, seconds: f64) -> Option<String> {
        let from = self.said().len();
        let end = self.t() + seconds;
        let wall = std::time::Instant::now() + Duration::from_secs_f64(seconds);
        loop {
            if let Some(l) = self
                .said()
                .into_iter()
                .skip(from)
                .find(|l| l.starts_with(prefix))
            {
                return Some(l);
            }
            if self.t() >= end && std::time::Instant::now() >= wall {
                return None;
            }
            self.run_periods(8);
        }
    }

    /// What the screen said in its events log (the project's saves and
    /// opens, as a musician reads them), oldest first.
    pub fn said(&self) -> Vec<String> {
        self.screen
            .ui
            .get::<mpfree_ui::widgets::LogPanel>("events")
            .map(|e| e.lines().map(|(l, _)| l.clone()).collect())
            .unwrap_or_default()
    }

    /// Runs the session until the screen says `line`, for at most
    /// `seconds` of the session's time and of the wall clock both (the
    /// library writes on its own thread, in real time); true if it did.
    pub fn until_said(&mut self, line: &str, seconds: f64) -> bool {
        let end = self.t() + seconds;
        let wall = std::time::Instant::now() + Duration::from_secs_f64(seconds);
        while self.t() < end || std::time::Instant::now() < wall {
            if self.said().iter().any(|l| l == line) {
                return true;
            }
            self.run_periods(8);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.said().iter().any(|l| l == line)
    }

    /// Hold `held` (SHIFT, say) while pressing `name`.
    pub fn button_with(&mut self, held: &str, name: &str) -> &mut Session {
        let h = self.button_note(held);
        let t = self.t();
        let fx = self.app.button(h, true, t);
        self.fx.extend(fx);
        self.run_periods(1);
        self.button(name);
        let t = self.t();
        let fx = self.app.button(h, false, t);
        self.fx.extend(fx);
        self.run_periods(4)
    }

    /// Hold a hardware button down for `seconds` (FILL through a bar, say),
    /// the session running meanwhile.
    pub fn hold(&mut self, name: &str, seconds: f64) -> &mut Session {
        let note = self.button_note(name);
        let t = self.t();
        let fx = self.app.button(note, true, t);
        self.fx.extend(fx);
        self.run_for(seconds);
        let t = self.t();
        let fx = self.app.button(note, false, t);
        self.fx.extend(fx);
        self.run_periods(4)
    }

    /// Turn Q-Link `knob` (0 to 3) by `delta` on the controller, routed by
    /// page as player_session routes it (the relative port).
    pub fn qlink(&mut self, knob: usize, delta: i32) -> &mut Session {
        let page = self.app.view();
        if let Some(m) = crate::desk::qlink_to_screen(page, knob, delta)
            .filter(|_| !matches!(page, View::Play | View::Sequencer | View::Arrange))
        {
            self.out.show(m);
        } else if let Some(e) = self.app.qlink(knob, delta, None) {
            self.fx.extend(e);
        } else if let Some(m) = crate::desk::qlink_to_screen(page, knob, delta) {
            self.out.show(m);
        } else if knob == 0 {
            self.level_db = (self.level_db + crate::LEVEL_STEP_DB * delta as f32)
                .clamp(crate::LEVEL_MIN_DB, MAX_DB);
            self.mix.set_level(self.level_db);
            self.out.show(ToUi::Level { db: self.level_db });
        }
        self.run_periods(4)
    }

    /// Turn the data wheel.
    pub fn wheel(&mut self, delta: i32) -> &mut Session {
        let fx = self.app.wheel(delta);
        self.fx.extend(fx);
        self.run_periods(4)
    }

    /// Hold `held` (SHIFT, say) while turning the data wheel.
    pub fn wheel_with(&mut self, held: &str, delta: i32) -> &mut Session {
        let h = self.button_note(held);
        let t = self.t();
        let fx = self.app.button(h, true, t);
        self.fx.extend(fx);
        self.run_periods(1);
        self.wheel(delta);
        let t = self.t();
        let fx = self.app.button(h, false, t);
        self.fx.extend(fx);
        self.run_periods(4)
    }

    /// A hardware button pressed (`down`) or let go, for chords with the
    /// pads (ERASE + a pad).
    pub fn button_edge(&mut self, name: &str, down: bool) -> &mut Session {
        let note = self.button_note(name);
        let t = self.t();
        let held =
            crate::erase_held_steps(&self.app, &mut self.step_keys, &mut self.time, note, down);
        self.fx.extend(held);
        let fx = self.app.button(note, down, t);
        self.fx.extend(fx);
        crate::live_erase_let_go(&self.app, &mut self.time);
        self.run_periods(2)
    }

    /// The synths the project's MIDI routes name, as MIDI in gives them
    /// when the Routing card changes (step 11e, `MusicIn::take_route_synths`),
    /// by the project's instrument number, row by row.
    pub fn name_route_synths(
        &mut self,
        ids: [Option<u32>; crate::instruments::ROUTE_SYNTHS],
    ) -> &mut Session {
        self.app.set_route_synths(ids);
        self.run_periods(1)
    }

    /// A key pressed (`velocity` Some) or let go on a keyboard whose
    /// route names route row `j`'s synth (step 11e), as main.rs plays it:
    /// on the synth, and into the track recording it.
    pub fn route_key(&mut self, j: usize, note: u8, velocity: Option<u8>) -> &mut Session {
        let key = match velocity {
            Some(velocity) => crate::midi_in::Key::Down { note, velocity },
            None => crate::midi_in::Key::Up { note },
        };
        let own = &mut self.mix.instruments;
        self.route_synths.key(j, key, &mut self.synth, own);
        // A route that names a kit plays it (sampler step 15f), as
        // main.rs: a pad by its own sound, a keygroup as a key.
        if let Some(p) = self.sounds.as_mut() {
            use crate::sampler::NoteTo;
            match (self.route_synths.kit_key(j, key, p), velocity) {
                (Some((kit, NoteTo::Pad(pad))), Some(v)) => {
                    p.hit_kit_at(usize::from(kit), pad, v.max(1), 0);
                }
                (Some((kit, NoteTo::Pad(pad))), None) => p.release_kit_at(usize::from(kit), pad, 0),
                (Some((kit, NoteTo::Keys(n))), Some(v)) => {
                    p.key_kit_at(usize::from(kit), n, v.max(1), 0);
                }
                (Some((kit, NoteTo::Keys(n))), None) => p.key_off_kit_at(usize::from(kit), n, 0),
                (None, _) => {}
            }
        }
        let (time, own) = (&mut self.time, &self.mix.instruments);
        self.route_synths.rec_key(j, key, time, own, &self.synth);
        self.run_periods(1)
    }

    /// A USB keyboard's key pressed (`velocity` Some) or let go, as
    /// `player_session` hands it over while the synth has the pads: it
    /// plays the synth by note, and with step pads of the line held it
    /// goes on them.
    pub fn key_edge(&mut self, note: u8, velocity: Option<u8>) -> &mut Session {
        // While the pads play a synth on their own, the keys play it too,
        // as main.rs (step 7b).
        let key = match velocity {
            Some(velocity) => crate::midi_in::Key::Down { note, velocity },
            None => crate::midi_in::Key::Up { note },
        };
        let preview = self.pads_preview();
        let app = &self.app;
        let shape = |v| app.velocity(v);
        let own = &mut self.mix.instruments;
        // The pads' layers play each key too, by note (step 11a).
        self.pad_layers.key(key, shape, &mut self.synth, own);
        // A kit layer plays each key too, as its kit's Keys play sends it
        // (sampler step 15f), as main.rs.
        let armed_kit = self.armed_kit(preview);
        self.play_kit_layer_key(key, armed_kit);
        // And into each track recording a layer (step 11c).
        let rv = velocity.and_then(|v| self.app.layer_rec_velocity(v));
        let (time, own) = (&mut self.time, &self.mix.instruments);
        self.pad_layers.rec_key(key, rv, time, own, &self.synth);
        let app = &self.app;
        let shape = |v| app.velocity(v);
        let own = &mut self.mix.instruments;
        if self
            .keys_on_pads
            .key(key, preview, shape, &mut self.synth, own)
        {
            // Into the track recording what the pads play (sampler step
            // 15c), as main.rs.
            let (time, own) = (&mut self.time, &self.mix.instruments);
            self.pads_rec.key(key, rv, time, own, &self.synth);
            return self.run_periods(2);
        }
        match velocity {
            Some(v) => self.app.key_down(note, v),
            None => self.app.key_up(note),
        }
        if let Some(p) = crate::step_key(
            &self.app,
            &mut self.step_keys,
            &mut self.time,
            note,
            velocity,
        ) {
            if !p.log.is_empty() {
                self.out.note(&p.log);
            }
            if let Some(t) = p.tell {
                self.fx.push(Effect::Tell(t));
            }
        }
        self.run_periods(2)
    }

    /// The kit the armed track's keys play, which the kit layers leave to
    /// it (sampler step 15f), as main.rs: none while the pads' synth
    /// takes the keys.
    fn armed_kit(&self, preview: Option<crate::PadsPreview>) -> Option<usize> {
        use crate::PadsPreview;
        let p = self.sounds.as_ref()?;
        let armed = self.app.track();
        if matches!(preview, Some(PadsPreview::Synth | PadsPreview::Host))
            || self.mix.instruments.plays(armed)
        {
            return None;
        }
        let kit_notes = crate::sampler::KitNotes::of(p);
        let kit_pads = !self.app.keys_play_notes() && !self.synth_on;
        (kit_pads || kit_notes.of_track(&self.track_kits, armed).is_some()).then(|| p.kit())
    }

    /// A key on the kit layers (sampler step 15f), as main.rs's
    /// `play_kit_layer_key`: a pad by its own sound, a keygroup as a key.
    fn play_kit_layer_key(&mut self, key: crate::midi_in::Key, armed_kit: Option<usize>) {
        use crate::midi_in::Key;
        use crate::sampler::NoteTo;
        let Some(p) = self.sounds.as_mut() else {
            return;
        };
        for (kit, to) in self
            .pad_layers
            .kit_key(key, armed_kit, p)
            .into_iter()
            .flatten()
        {
            let kit = usize::from(kit);
            match (to, key) {
                (NoteTo::Pad(pad), Key::Down { velocity, .. }) => {
                    p.hit_kit_at(kit, pad, self.app.velocity(velocity), 0);
                }
                (NoteTo::Pad(pad), Key::Up { .. }) => p.release_kit_at(kit, pad, 0),
                (NoteTo::Keys(n), Key::Down { velocity, .. }) => {
                    p.key_kit_at(kit, n, self.app.velocity(velocity), 0);
                }
                (NoteTo::Keys(n), Key::Up { .. }) => p.key_off_kit_at(kit, n, 0),
                _ => {}
            }
        }
    }

    /// What the pads play on their own, as main.rs's `pads_preview`: the
    /// synth chosen for them while the armed track plays a kit, or the
    /// host's pads player's instrument while the armed track doesn't play
    /// it.
    fn pads_preview(&self) -> Option<crate::PadsPreview> {
        let own = &self.mix.instruments;
        if self.preview_on {
            Some(crate::PadsPreview::Synth)
        } else if own
            .pads_play_at()
            .is_some_and(|h| own.owner(self.app.track()) != Some(h))
        {
            Some(crate::PadsPreview::Host)
        } else {
            self.kit_preview
                .map(|k| crate::PadsPreview::Kit(k.min(usize::from(u8::MAX)) as u8))
        }
    }

    /// How many keys play the pads' synth now (step 7b).
    pub fn keys_on_the_pads(&self) -> usize {
        self.keys_on_pads.held()
    }

    /// Whether a pad or key plays the shared synth as a layer now (step
    /// 11a).
    pub fn layer_synth_held(&self) -> bool {
        self.pad_layers.holds_synth()
    }

    /// Hit a pad on the controller (down, then up after `hold` seconds).
    /// A control learned on looper parameter `id` (a footswitch) moved to
    /// `value` (0 to 1), as player_session takes MIDI Learn's: on any page.
    pub fn footswitch(&mut self, id: u16, value: f32) -> &mut Session {
        let now = crate::desk::looper_now(&self.looper);
        let t = self.t();
        let act = self.remote.looper_write(id, value, now, t);
        let fx =
            crate::desk::looper_remote(&mut self.app, &self.time, &self.looper, &mut self.out, act);
        self.fx.extend(fx);
        self.run_periods(2)
    }

    /// A control learned on Play's own control `id` (the Learn section's
    /// Play card) moved to `value` (0 to 1), as player_session takes MIDI
    /// Learn's: on any page.
    pub fn play_knob(&mut self, id: u16, value: f32) -> &mut Session {
        self.play_moves.set(id, value);
        let (fx, presses) = crate::desk::play_remote(
            &self.time,
            &mut self.mix,
            &mut self.out,
            &mut self.play_moves,
        );
        self.fx.extend(fx);
        if presses != crate::remote::XyPresses::default() {
            let (sounds, kits, listed) = (&self.sounds, &self.track_kits, &self.instrument_list);
            let pads = |owner, id: u16| {
                let (kit, pad) = crate::learned_kit(listed, kits, owner)?;
                crate::pad_describe(sounds.as_ref()?, kit, pad, id)
            };
            let mut xy = crate::XyHere {
                song: &mut self.xy_yours,
                mix: &mut self.mix,
                synth: &self.synth,
                app: &self.app,
                listed,
                pads: &pads,
                time: &self.time,
            };
            let (lines, pick) = xy.pressed(presses);
            let v = xy.view();
            for line in lines {
                self.out.note(&format!("xy: {line}"));
                self.out.show(ToUi::Tell(line));
            }
            self.out.show(v);
            if let Some(e) = pick {
                let fx = self.app.set_xy_effect(e);
                self.fx.extend(fx);
            }
        }
        self.run_periods(2)
    }

    /// A control learned on Next or Previous patch (`id`, the Play card's;
    /// live shows C1) moved to `value` (0 to 1), as player_session takes
    /// MIDI Learn's: on any page, a press stepping the song's patches, and
    /// the hint line saying why when there is nowhere to go.
    pub fn patch_footswitch(&mut self, id: u16, value: f32) -> &mut Session {
        if let Some((d, hands_up)) = self.remote.patch_write(id, value) {
            if let Some(why) = crate::desk::step_patch(&mut self.music, d, hands_up) {
                self.out.show(ToUi::Tell(why));
            }
        }
        self.out.show(ToUi::Keys(Box::new(self.music.keys_now())));
        self.run_periods(2)
    }

    /// A key learned on Perform parameter `id` (Learn a key) moved to
    /// `value` (0 to 1), as player_session takes MIDI Learn's: on any page.
    pub fn perform_key(&mut self, id: u16, value: f32) -> &mut Session {
        let t = self.t();
        let set = self.app.perform_set();
        let act = self
            .perform_keys
            .write(id, value, t, |page, pad| set.page(page).action(pad));
        let fx = crate::desk::perform_remote(
            &mut self.app,
            &self.time,
            &self.looper,
            &mut self.out,
            act,
            0,
        );
        self.fx.extend(fx);
        self.run_periods(2)
    }

    /// The song's Sync settings for MIDI in: other gear's MMC and what a
    /// program change does (the I/O view's Sync section).
    pub fn midi_in_setup(
        &mut self,
        mmc_in: bool,
        program_in: mpfree_midi::setup::ProgramIn,
    ) -> &mut Session {
        let io = std::sync::Arc::new(std::sync::Mutex::new(mpfree_midi_ui::IoModel::default()));
        {
            let mut m = io.lock().unwrap();
            m.setup.mmc_in = mmc_in;
            m.setup.program_in = program_in;
            m.gen += 1;
        }
        let t = self.t();
        self.music.sync(&io, t);
        self
    }

    /// Program change in: Picks a patch (live shows C1), at once or,
    /// `waits`, when every key and pedal is up.
    pub fn program_picks_patches(&mut self, waits: bool) -> &mut Session {
        let io = std::sync::Arc::new(std::sync::Mutex::new(mpfree_midi_ui::IoModel::default()));
        {
            let mut m = io.lock().unwrap();
            m.setup.program_in = mpfree_midi::setup::ProgramIn::Patch;
            m.setup.program_waits = waits;
            m.gen += 1;
        }
        let t = self.t();
        self.music.sync(&io, t);
        self
    }

    /// Bytes from other gear on the 5-pin MIDI In, as the sound loop takes
    /// them: what MMC and program changes do (the Sync section's).
    pub fn midi_from_gear(&mut self, bytes: &[u8]) -> &mut Session {
        let t = self.t();
        let mut keys = Vec::new();
        self.music
            .bytes(crate::midi_in::DIN, bytes, t, &mut keys, &mut |_| {});
        let fx = crate::desk::remote_in(&mut self.music, &self.time, &mut self.app, &mut self.out);
        self.fx.extend(fx);
        self.run_periods(2)
    }

    /// A keyboard on the 5-pin MIDI In played `bytes`, as the sound loop
    /// takes them while the song has patches (live shows C1): what the
    /// patch sent, by track (or route row past `SYNTH_ROUTES`), and the
    /// screen told what the keys do, as main.rs tells it.
    pub fn keys_from_gear(&mut self, bytes: &[u8]) -> Vec<(u8, crate::midi_in::Key)> {
        let t = self.t();
        let mut keys = Vec::new();
        self.music
            .bytes(crate::midi_in::DIN, bytes, t, &mut keys, &mut |_| {});
        let sent: Vec<_> = self.music.take_patched().collect();
        self.out.show(ToUi::Keys(Box::new(self.music.keys_now())));
        self.run_periods(2);
        sent
    }

    /// The controller the Perform pads' learned keys came from went away.
    pub fn unplug_perform_keys(&mut self) -> &mut Session {
        for action in self.perform_keys.let_go() {
            let fx = crate::desk::perform_pad_up(&mut self.app, action);
            self.fx.extend(fx);
        }
        self.run_periods(2)
    }

    pub fn pad(&mut self, pad: usize, velocity: u8, hold: f64) -> &mut Session {
        self.pad_edge(pad, velocity, true);
        self.run_for(hold);
        self.pad_edge(pad, 0, false);
        self.run_periods(2)
    }

    /// A pad pressed or let go on the controller, as `player_session` hands
    /// it over (the step pads, then the mute keys and 16 Levels' Transpose
    /// first).
    /// The kit layers' pads a hit played (`on`: its velocity) or lets go
    /// of (sampler step 15f), as main.rs plays them: on the sounding kit,
    /// when there is one.
    fn play_kit_layers(
        &mut self,
        pads: [Option<(u8, u8)>; crate::instruments::PAD_LAYERS - 1],
        on: Option<u8>,
    ) {
        let Some(p) = self.sounds.as_mut() else {
            return;
        };
        for (kit, kp) in pads.into_iter().flatten() {
            let (kit, kp) = (usize::from(kit), usize::from(kp));
            match on {
                Some(v) => {
                    p.hit_kit_at(kit, kp, v, 0);
                }
                None => p.release_kit_at(kit, kp, 0),
            }
        }
    }

    pub fn pad_edge(&mut self, pad: usize, velocity: u8, down: bool) {
        // The pads' layers (step 11a), as main.rs: a let-go reaches the
        // notes its hit started there, whatever takes it below.
        if !down && pad < 16 {
            let own = &mut self.mix.instruments;
            self.pad_layers.pad_off(pad, &mut self.synth, own);
            self.pad_layers.rec_off(pad, &mut self.time);
            let kit_pads = self.pad_layers.kit_pads_off(pad);
            self.play_kit_layers(kit_pads, None);
        }
        if down && self.app.pads_are_steps() {
            let v = self.app.velocity(velocity);
            let rolling = self.time.info().state.rolling();
            let p = crate::step_press(
                &self.app,
                &mut self.step_keys,
                &mut self.time,
                pad,
                v,
                rolling,
            );
            if !p.log.is_empty() {
                self.out.note(&p.log);
            }
            if let Some(t) = p.tell {
                self.fx.push(Effect::Tell(t));
            }
            return;
        }
        if !down && self.step_keys.held(pad) {
            let r = self.step_keys.release(pad, &mut self.time);
            if !r.log.is_empty() {
                self.out.note(&r.log);
            }
            self.out.show(ToUi::PadUp(pad));
            return;
        }
        if down && pad < 16 && self.app.pads_are_loop_keys() {
            let action = self.app.perform_page().action(pad);
            self.keys_held.press_action(pad, self.t(), action);
            let (fx, line) = crate::desk::perform_pad(
                &mut self.app,
                &self.time,
                &self.looper,
                &mut self.out,
                action,
            );
            self.fx.extend(fx);
            if !line.is_empty() {
                self.out.note(&line);
            }
            return;
        }
        if let Some(action) = (!down)
            .then(|| self.keys_held.release_action(pad))
            .flatten()
        {
            // A held throw lets go with its pad.
            let fx = crate::desk::perform_pad_up(&mut self.app, action);
            self.fx.extend(fx);
            self.out.show(ToUi::PadUp(pad));
            return;
        }
        if down && pad < 16 && self.app.pads_mute() {
            self.mute_pressed[pad] = true;
            let (tap, more) = self.app.mute_tap();
            self.fx.extend(more);
            let notes = self.mix.instruments.note_tracks();
            let why = crate::no_mutes(&self.track_kits, notes, self.app.track());
            let (t, page) = (self.app.track(), self.app.pad_page());
            let line = crate::mute_key(tap, pad, t, page, why, &mut self.time);
            self.out.note(&line);
            return;
        }
        if down && pad < 16 && self.app.pads_transpose() {
            // 16 Levels' Transpose (sequencer S4): the pad moves the armed
            // track; its release plays nothing.
            self.mute_pressed[pad] = true;
            let own = &self.mix.instruments;
            let kits = &self.track_kits;
            let line = crate::transpose_pad(pad, &mut self.time, &self.synth, kits, own);
            self.out.note(&line);
            return;
        }
        // NOTE REPEAT, Latch or the arp on while the pads play on their
        // own (sampler step 15c), as main.rs: the pads' arp takes the hit
        // and plays it there; its let-go goes there too.
        if !down && pad < 16 && self.pads_arp.holds(pad) {
            self.pads_arp.up(pad);
            self.out.show(ToUi::PadUp(pad));
            return;
        }
        let arp_on = self.app.pads_own_mode() != mpfree_arp::Mode::Direct;
        if let (true, true, Some(to)) = (down && pad < 16, arp_on, self.pads_preview()) {
            let v = self.app.velocity(velocity);
            let mut buf = [0u8; mpfree_arp::scale::pads::MAX_PAD_NOTES];
            let n = match to {
                crate::PadsPreview::Host => {
                    buf[0] = pad as u8;
                    1
                }
                crate::PadsPreview::Kit(_) => {
                    buf[0] = self.app.kit_pad(pad) as u8;
                    1
                }
                crate::PadsPreview::Synth => {
                    let notes = self.synth.notes(pad);
                    let n = notes.len().min(buf.len());
                    buf[..n].copy_from_slice(&notes[..n]);
                    n
                }
            };
            let (synth, own) = (&mut *self.synth, &mut self.mix.instruments);
            let (sounds, played) = (&mut self.sounds, &mut self.arp_played);
            let time = &mut self.time;
            self.pads_arp
                .down(pad, &buf[..n], v, to, &mut |to, n, rec| {
                    arp_note(to, n, synth, own, sounds, played);
                    crate::rec_pads_arp(to, n, rec, time);
                });
            let own = &mut self.mix.instruments;
            self.pad_layers.pad_on(pad, v, &mut self.synth, own);
            let kit_pads = self.pad_layers.kit_pads_on(pad);
            self.play_kit_layers(kit_pads, Some(v));
            let rv = self.app.layer_rec_velocity(velocity);
            self.pad_layers.rec_on(pad, rv, &mut self.time);
            self.previewed.push((pad, v));
            self.out.show(ToUi::PadDown { pad, velocity: v });
            return;
        }
        // A synth picked for the pads in the list of synths (step 6), as
        // main.rs: the host's pads player plays the hit while the armed
        // track doesn't play it, before the arp and the recorder.
        let own = &self.mix.instruments;
        let host = own
            .pads_play_at()
            .is_some_and(|h| own.owner(self.app.track()) != Some(h));
        if down && pad < 16 && host && !self.preview_on {
            let v = self.app.velocity(velocity);
            let none = mpfree_arp::scale::Shift::NONE;
            self.mix
                .instruments
                .pad_on_shifted(crate::instruments::THE_PADS, pad, v, 0, &none);
            let own = &mut self.mix.instruments;
            self.pad_layers.pad_on(pad, v, &mut self.synth, own);
            let kit_pads = self.pad_layers.kit_pads_on(pad);
            self.play_kit_layers(kit_pads, Some(v));
            let rv = self.app.layer_rec_velocity(velocity);
            self.pad_layers.rec_on(pad, rv, &mut self.time);
            self.pads_rec.on(pad, pad as u8, rv, &mut self.time);
            self.host_held[pad] = true;
            self.previewed.push((pad, v));
            self.out.show(ToUi::PadDown { pad, velocity: v });
            return;
        }
        if !down && pad < 16 && std::mem::take(&mut self.host_held[pad]) {
            self.mix
                .instruments
                .pad_off(crate::instruments::THE_PADS, pad, 0);
            self.pads_rec.off(pad, &mut self.time);
            self.out.show(ToUi::PadUp(pad));
            return;
        }
        // The synth chosen for the pads, as main.rs: it plays the hit,
        // before the arp and the recorder; the armed track keeps its kit.
        if down && pad < 16 && self.preview_on {
            let v = self.app.velocity(velocity);
            self.synth.note_on(pad, v, 0);
            let own = &mut self.mix.instruments;
            self.pad_layers.pad_on(pad, v, &mut self.synth, own);
            let kit_pads = self.pad_layers.kit_pads_on(pad);
            self.play_kit_layers(kit_pads, Some(v));
            let rv = self.app.layer_rec_velocity(velocity);
            self.pad_layers.rec_on(pad, rv, &mut self.time);
            self.pads_rec.on(pad, pad as u8, rv, &mut self.time);
            self.preview_held[pad] = true;
            self.previewed.push((pad, v));
            self.out.show(ToUi::PadDown { pad, velocity: v });
            return;
        }
        if !down && pad < 16 && std::mem::take(&mut self.preview_held[pad]) {
            self.synth.note_off(pad, 0);
            self.pads_rec.off(pad, &mut self.time);
            self.out.show(ToUi::PadUp(pad));
            return;
        }
        // A kit chosen for the pads (sampler step 15), as main.rs: the pad
        // of its page the pads are on plays on its own, before the arp and
        // the recorder; its let-go reaches the kit and pad it hit.
        if let (true, true, Some(k)) = (down, pad < 16, self.kit_preview) {
            let v = self.app.velocity(velocity);
            let kit_pad = self.app.kit_pad(pad);
            if let Some(p) = self.sounds.as_mut() {
                p.hit_kit_at(k, kit_pad, v, 0);
            }
            let own = &mut self.mix.instruments;
            self.pad_layers.pad_on(pad, v, &mut self.synth, own);
            let kit_pads = self.pad_layers.kit_pads_on(pad);
            self.play_kit_layers(kit_pads, Some(v));
            let rv = self.app.layer_rec_velocity(velocity);
            self.pad_layers.rec_on(pad, rv, &mut self.time);
            self.pads_rec.on(pad, kit_pad as u8, rv, &mut self.time);
            self.kit_held[pad] = Some((k, kit_pad));
            self.previewed.push((pad, v));
            self.out.show(ToUi::PadDown { pad, velocity: v });
            return;
        }
        if let Some((k, kit_pad)) = self.kit_held.get_mut(pad).and_then(Option::take) {
            if let Some(p) = self.sounds.as_mut() {
                p.release_kit_at(k, kit_pad, 0);
            }
            self.pads_rec.off(pad, &mut self.time);
            self.out.show(ToUi::PadUp(pad));
            return;
        }
        if !down && pad < 16 && std::mem::take(&mut self.mute_pressed[pad]) {
            self.out.show(ToUi::PadUp(pad));
            return;
        }
        // Live erase: ERASE held while recording.
        if down && crate::live_erase_starts(&self.app, &self.time) {
            let tell = crate::live_erase(&mut self.time, self.app.kit_pad(pad));
            self.fx.extend(tell);
            return;
        }
        let kit_pad = self.app.kit_pad(pad) as u8;
        if !down && self.time.erases(kit_pad) {
            self.time.erase_sound(kit_pad, false);
            self.out.show(ToUi::PadUp(pad));
            return;
        }
        let take = self
            .app
            .rec
            .ready
            .map(|take| take == crate::rec_arm::Take::Add);
        if down {
            let exporting = self.export.running();
            let said = crate::pad_starts_loop(&mut self.looper, &mut self.time, take, exporting);
            self.out.loop_start(said);
        }
        // A Loop pad's hit waits for the launch line (sampler R5.3b), as
        // player_session: the sounding kit says which pads start on it.
        if let Some(p) = self.sounds.as_ref() {
            let w = time::PadWait {
                from: time::PadFrom::Pad(pad as u8),
                down,
                velocity,
                kit_pad: self.app.kit_pad(pad) as u8,
            };
            let (so, full) = (self.synth_on, &mut self.waits_full);
            if crate::waits_for_line(&mut self.time, p, &self.app, so, w, full, &mut self.out) {
                return;
            }
        }
        if let Some(ev) = self.app.pressed_event(pad, velocity, down) {
            self.time.pad_pressed(0, ev);
        }
        if down {
            // The pads' layers play the hit too (step 11a).
            if pad < 16 {
                let v = self.app.velocity(velocity);
                let own = &mut self.mix.instruments;
                self.pad_layers.pad_on(pad, v, &mut self.synth, own);
                let kit_pads = self.pad_layers.kit_pads_on(pad);
                self.play_kit_layers(kit_pads, Some(v));
                let rv = self.app.layer_rec_velocity(velocity);
                self.pad_layers.rec_on(pad, rv, &mut self.time);
            }
            let fx = self.app.pad_down(pad, velocity);
            self.fx.extend(fx);
        } else {
            let fx = self.app.pad_up(pad);
            self.fx.extend(fx);
            self.out.show(ToUi::PadUp(pad));
        }
    }

    // ------------------------------------------------------------ running

    /// Run for `seconds` of simulated time.
    pub fn run_for(&mut self, seconds: f64) -> &mut Session {
        let n = (seconds / PERIOD_S).ceil() as u64;
        self.run_periods(n)
    }

    /// Run `n` periods: what the screen sent, the app's effects, the time
    /// engine, and the screen taking what came back.
    /// The line input on, with a sine of `hz` on it at half scale (the
    /// session has no audio in), or off with None. The sampler's input
    /// takes it every period, with the bar lines, as main.rs feeds it.
    pub fn line_in(&mut self, hz: Option<f32>) -> &mut Session {
        self.line_tone = hz;
        self.app.settings.line_input = hz.is_some();
        self.out.show(ToUi::Settings(self.app.settings.clone()));
        self.settle()
    }

    pub fn run_periods(&mut self, n: u64) -> &mut Session {
        for _ in 0..n {
            self.period();
        }
        self
    }

    /// The screen's actions and the app's effects until both are done
    /// (no time passes).
    pub fn settle(&mut self) -> &mut Session {
        for _ in 0..16 {
            let acts = self.screen.take_actions();
            let busy = !acts.is_empty() || !self.fx.is_empty();
            for a in acts {
                self.route(a);
            }
            self.effects();
            self.tell_turns();
            self.feed_screen();
            if !busy {
                break;
            }
        }
        self
    }

    /// The screen hears of a synth's and a pad's own settings the XY pad
    /// kept (Stay, or its UNDO), as main.rs tells it.
    fn own_told(
        &mut self,
        pads: Vec<(usize, u8, crate::sampler::PadParam, f32)>,
        synth_turned: bool,
    ) {
        if !pads.is_empty() {
            self.out.show(ToUi::PadsLearned(pads));
        }
        if synth_turned {
            self.out.show(ToUi::SynthValues(self.synth.values()));
        }
    }

    fn period(&mut self) {
        self.settle();
        self.mix.set_xy_track(self.app.track());
        if self.xy_opening && !self.mix.opening() {
            self.xy_opening = false;
            if let Some(c) = self.xy_yours.opening() {
                self.mix.xy_done(crate::xy_song::Done {
                    load: Some(Some(c)),
                    hold: None,
                });
            }
            self.xy_show();
        }
        // The XY pad's hand on a synth's, a pad's and an arp's own
        // settings, as main.rs: to their owners before they play.
        if self.mix.xy_own().holding() > 0 {
            let mut hands = self.mix.take_xy_own();
            let (mut kept, mut pads_learned, mut turned) = (Vec::new(), Vec::new(), false);
            let mut side = crate::OwnReach {
                synth: &mut self.synth,
                own: &mut self.mix.instruments,
                player: self.sounds.as_mut(),
                kits: &self.track_kits,
                listed: &self.instrument_list,
                pads_learned: &mut pads_learned,
                synth_turned: &mut turned,
                app: Some(&mut self.app),
                arp_fx: Vec::new(),
            };
            hands.apply(PERIOD as u32, &mut side, |a, before, after| {
                kept.push((a, before, after))
            });
            let arp_fx = side.arp_fx;
            self.mix.put_xy_own(hands, &kept);
            self.fx.extend(arp_fx);
            self.own_told(pads_learned, turned);
        }
        // The XY pad's Stay: the settings it kept at a lift, one UNDO step.
        if let Some((key, from, to)) = crate::xy_song::kept_turn(self.mix.take_xy_kept()) {
            let now = self.now();
            self.xy_turns.turned(key, from, to, now);
        }
        // The XY pad's Set moves record where `xy_rec.rs` says, as main.rs.
        {
            let (sounds, kits, listed) = (&self.sounds, &self.track_kits, &self.instrument_list);
            let pads = |owner, id: u16| {
                let (kit, pad) = crate::learned_kit(listed, kits, owner)?;
                crate::pad_describe(sounds.as_ref()?, kit, pad, id)
            };
            crate::xy_record(
                &mut self.xy_rec,
                &mut self.mix,
                &self.synth,
                &self.app,
                listed,
                &pads,
                &mut self.time,
            );
        }
        // The list of instruments follows the tracks' own and the free
        // places' (step 6), as main.rs's period does: the app hears of it,
        // a free place nothing plays is put away, and the pads play the
        // instrument chosen for them by the host's pads player.
        let changed = self
            .instrument_list
            .follow(self.mix.instruments.held_tracks())
            | self
                .instrument_list
                .follow_free(self.mix.instruments.held_free());
        if changed {
            let fx = self.app.set_instrument_list(&self.instrument_list);
            self.fx.extend(fx);
        }
        let tracks = self.time.project().tracks.len();
        let fx = self.app.add_sound_follow(tracks);
        self.fx.extend(fx);
        let fx = self.app.put_away_free();
        self.fx.extend(fx);
        let pads_at = self
            .app
            .pads_holder()
            .filter(|&h| self.mix.instruments.holds(h));
        if self.mix.instruments.pads_play_at() != pads_at {
            self.mix.instruments.pads_play(pads_at);
        }
        self.pad_layers.follow(
            self.app.pads_layer_holders(),
            self.app.pads_layer_synth(),
            &mut self.synth,
            &mut self.mix.instruments,
        );
        let recs = self.app.pads_layer_recs(self.time.also());
        let sounds = &self.sounds;
        let keys = |kit| {
            sounds
                .as_ref()
                .map_or(mpfree_sampler::engine::KitKeys::PADS, |p| p.kit_keys(kit))
        };
        self.pad_layers.rec_to(recs, keys);
        let gone = self.pad_layers.kits_to(self.app.pads_layer_kits());
        if let Some(p) = self.sounds.as_mut() {
            for kit in gone.into_iter().flatten() {
                p.bend_kit(usize::from(kit), 0.0);
            }
        }
        // What the pads play on their own, the pads' arp's notes too, as
        // main.rs (sampler step 15c).
        let own_rec = self.app.pads_own_rec(self.time.also());
        self.pads_rec.rec_to(own_rec);
        let arp_rec = own_rec.filter(|_| self.app.layer_rec_velocity(1).is_some());
        self.pads_arp.rec_to(arp_rec);
        self.route_synths.follow(
            self.app.route_synth_holders(),
            self.app.route_synth_shared(),
            &mut self.synth,
            &mut self.mix.instruments,
        );
        let gone = self.route_synths.kits_to(self.app.route_synth_kits());
        if let Some(p) = self.sounds.as_mut() {
            for kit in gone.into_iter().flatten() {
                p.bend_kit(usize::from(kit), 0.0);
            }
        }
        let recs = self.app.route_recs(self.time.also());
        let sounds = &self.sounds;
        let keys = |kit| {
            sounds
                .as_ref()
                .map_or(mpfree_sampler::engine::KitKeys::PADS, |p| p.kit_keys(kit))
        };
        self.route_synths.rec_to(recs, keys);
        let host_name = pads_at
            .and_then(|h| self.mix.instruments.held(h))
            .map(|h| h.name);
        if host_name != self.pads_host_shown {
            self.pads_host_shown = host_name;
            self.out.show(ToUi::PadsHost(host_name));
        }
        let layers_now = self.app.pads_layer_list();
        if layers_now != self.layers_shown {
            self.layers_shown = layers_now;
            let names = crate::app::layer_names(&layers_now);
            self.out.show(ToUi::PadsLayers(names));
        }
        // What the pads play now and their bank's letter (step 6c), as
        // main.rs.
        let pads_now = (self.app.pads_focus(), self.app.pads_bank());
        if pads_now != self.pads_shown {
            if pads_now.0 != self.pads_shown.0 {
                self.out.show(ToUi::PadsFocus(pads_now.0));
            }
            if pads_now.1 != self.pads_shown.1 {
                self.out.show(ToUi::PadsBank(pads_now.1));
            }
            self.pads_shown = pads_now;
        }
        // Each kit's tuning for the Pads tab's Edit pad, as main.rs.
        let kit_tunings_now = Some(self.app.kit_tunings_key());
        if kit_tunings_now != self.kit_tunings_shown {
            self.kit_tunings_shown = kit_tunings_now;
            self.out.show(ToUi::KitTunings(self.app.kit_tunings()));
        }
        // Who plays the Synth tab's instrument (step 8b), as main.rs.
        if self.app.view() == crate::app::View::Synth {
            let who = crate::who_plays(
                &self.app,
                &self.mix.instruments,
                &self.track_kits,
                &self.time.project().tracks,
                self.synth.engine_name(),
            );
            if who != self.who_shown {
                self.who_shown.clone_from(&who);
                self.out.show(ToUi::WhoPlays(who));
            }
        }
        // The selected track's line over the Instrument row (step 11d), as
        // main.rs.
        if self.app.view() == crate::app::View::Options {
            let t = self.app.track();
            let homes = self.track_kits.homes(|t| !self.mix.instruments.plays(t));
            let name = self.synth.engine_name();
            let kits = &self.track_kits;
            let line = crate::track_line(t, &self.mix, kits, &homes, name, false);
            let fx = self.app.set_track_line(line);
            self.fx.extend(fx);
        }
        let t = self.t();
        // A loop key held for a second clears its loop, as player_session.
        for pad in self.keys_held.holds(t) {
            if self.app.pads_are_loop_keys() {
                let action = self.app.perform_page().action(pad);
                let (fx, line) = crate::desk::perform_pad_held(action);
                self.fx.extend(fx);
                if !line.is_empty() {
                    self.out.note(&line);
                }
            }
        }
        // And a learned loop key (a footswitch), on any page.
        for n in self.remote.loop_holds(t, crate::perform_pads::CLEAR_HOLD_S) {
            let key = crate::perform_pads::PadAction::LoopKey(n as u8);
            let (fx, line) = crate::desk::perform_pad_held(key);
            self.fx.extend(fx);
            self.out.note(&format!("{line}, from a learned control"));
        }
        // And a key learned on a Perform pad that is a loop key.
        for key in self
            .perform_keys
            .holds(t, crate::perform_pads::CLEAR_HOLD_S)
        {
            let (fx, line) = crate::desk::perform_pad_held(key);
            self.fx.extend(fx);
            if !line.is_empty() {
                self.out.note(&format!("{line}, from a learned key"));
            }
        }
        if let Some(e) = self.app.tick(t) {
            self.fx.push(e);
        }
        if let Some(bpm) = self.loop_tempo.take() {
            self.fx.extend(self.app.set_tempo(bpm));
            self.app.tempo_by_hand = false;
        }
        self.effects();
        self.change_kit();
        // The time engine, as player_session runs it.
        self.app.set_rolling(self.time.info().state.rolling());
        if self.app.set_perform(self.time.perform()) {
            self.out.show(ToUi::Rec(self.app.rec));
        }
        let taking = crate::desk::rec_now(&self.time, &self.looper).taking();
        if let Some(line) = self.time.take_follows(taking) {
            self.out.note(&format!("time: {line}"));
        }
        self.app.set_track_count(self.time.track_count());
        // Knob owners, as main.rs.
        let ranks = crate::track_ranks(self.time.project());
        self.mix.instruments.set_ranks(&ranks);
        self.synth.set_ranks(&ranks);
        // A track UNDO took away sets its kit aside, and REDO gives it back
        // (as player_session).
        let (redos, can_redo) = self.time.redos();
        let redone = redos != self.redos_seen;
        self.redos_seen = redos;
        if self
            .track_kits
            .follow(self.time.track_count(), redone, can_redo)
        {
            self.out
                .show(ToUi::TrackKits(Box::new(self.track_kits.clone())));
        }
        // What each track plays of the instruments, as main.rs tells the
        // screen (it does so a few times a second; here each period).
        let sounds: gui::TrackSounds = std::array::from_fn(|t| self.mix.instruments.held(t));
        if sounds != self.sounds_shown {
            self.sounds_shown = sounds;
            self.out.show(ToUi::TrackSounds(Box::new(sounds)));
        }
        let sends = crate::sends_now(&self.mix.instruments);
        if sends != self.sends_shown {
            self.sends_shown = sends;
            self.out.show(ToUi::TrackSends(Box::new(sends)));
        }
        let plan = crate::desk::rec_plan(&self.app, &self.time, &self.mix);
        if plan != self.plan_shown {
            self.plan_shown = plan;
            self.out.show(ToUi::RecPlan(plan.map(Box::new)));
        }
        let (loop_rec, loop_dub) = self.looper.recording();
        let info = self.time.info();
        let lights = self.app.transport_lights(
            app::TransportLights {
                rolling: info.state.rolling(),
                recording: loop_rec
                    || matches!(
                        info.state,
                        mpfree_transport::State::Recording | mpfree_transport::State::CountIn
                    ),
                overdub: loop_dub || info.overdub,
            },
            t,
        );
        self.fx.extend(lights);
        // Another device's clock, as main.rs gives it to the time engine.
        self.time.set_leader(self.music.leader_name());
        self.time.take_waits(
            self.app
                .rec
                .ready
                .map(|take| take == crate::rec_arm::Take::Add),
        );
        self.time.follow(self.follow);
        if !self.clock_bytes.is_empty() {
            let bytes = std::mem::take(&mut self.clock_bytes);
            let frame = self.time.next_frame();
            if let Some(line) = self.time.clock_in(frame, &bytes) {
                self.out.note(&line);
            }
        }
        self.time.follow_tempo(self.app.settings.bpm);
        self.time.advance(PERIOD as u32);
        if self.app.rec.ready.is_some()
            && self.time.info().state == mpfree_transport::State::Recording
        {
            self.app.rec.ready = None;
            self.out.show(ToUi::Rec(self.app.rec));
        }
        let rolled =
            crate::desk::pad_rolled(&mut self.app, &self.time, &self.looper, &mut self.out);
        self.fx.extend(rolled);
        // As main.rs: the pads follow the selected track.
        let selected = self.time.selected().unwrap_or(0);
        if selected != self.app.track() {
            let fx = self.app.set_track(selected);
            self.fx.extend(fx);
            // The pads play what the newly selected track plays.
            self.kit_to = Some(self.track_kits.entry(selected));
        }
        if let Some(Effect::Arp(v)) = self.app.arp_poll() {
            self.out.show(ToUi::Arp(Box::new(v)));
        }
        // The Loop pads' hits that waited play on their line (STOP drops
        // those still waiting), and the screen outlines those waiting.
        let mut due = time::DuePads::default();
        let dropped = self.time.due_pads(&mut due);
        crate::note_stop_dropped(dropped, &mut self.stop_dropped, &mut self.out);
        let waiting = self.time.hits_waiting(self.app.kit_page());
        if self.waiting_shown != waiting {
            self.waiting_shown = waiting;
            self.out.show(ToUi::PadsWaiting(waiting));
        }
        for &(w, offset) in due.as_slice() {
            let fx = crate::play_waited(
                &mut self.app,
                &mut self.time,
                &mut self.awaiting,
                w,
                offset,
                &mut self.out,
            );
            self.fx.extend(fx);
        }
        self.hits.base = t;
        self.hits.only = self.export.only();
        // Tempo follows: Free loops, as main.rs.
        self.time.set_lead(
            if self.app.settings.tempo_follows_free && !self.export.running() {
                self.looper.tempo_lead()
            } else {
                None
            },
        );
        self.time
            .period_arps(PERIOD as u32, &mut self.hits, &mut self.app.arps);
        // The pads' arp (sampler step 15c), as main.rs: on the clips' arps'
        // period, where the pads play on their own.
        let synth = matches!(self.pads_preview(), Some(crate::PadsPreview::Synth));
        self.app.set_pads_own(synth, self.pads_arp.phrase_at());
        let (mode, own_swing) = (self.app.pads_own_mode(), self.app.arp_own_swing());
        self.pads_arp
            .follow(self.app.arps.engine_at(self.app.track()), mode, own_swing);
        {
            let (synth, own) = (&mut *self.synth, &mut self.mix.instruments);
            let (sounds, played) = (&mut self.sounds, &mut self.arp_played);
            let block = self.time.tempo_block().clone();
            let time = &mut self.time;
            self.pads_arp.period(&block, &mut |to, n, rec| {
                arp_note(to, n, synth, own, sounds, played);
                crate::rec_pads_arp(to, n, rec, time);
            });
        }
        for (o, is) in std::mem::take(&mut self.hits.tapped) {
            self.export.tap.send(&o, is);
        }
        // The pads' hits into the sounding kit, when there is one.
        let (queued, released, locks) = (
            std::mem::take(&mut self.hits.queued),
            std::mem::take(&mut self.hits.released),
            std::mem::take(&mut self.hits.lock_queue),
        );
        if let Some(p) = self.sounds.as_mut() {
            // Locks first, so a note on a lock's frame starts with it.
            for (addr, value, offset) in locks {
                time::Pads::lock_at(p, addr, value, offset);
            }
            for (pad, velocity, offset) in queued {
                p.hit_at(pad, velocity, offset);
            }
            for (pad, offset) in released {
                p.release_at(pad, offset);
            }
        }
        for &(offset, addr, value) in self.time.locks() {
            self.mix.lock(offset, addr, value);
        }
        for &(offset, addr, value) in self.time.lanes() {
            self.mix.lane(offset, addr, value);
        }
        self.time.clear_locks();
        for h in self.time.hits() {
            self.out.show(ToUi::Hit(*h));
        }
        self.time.clear_hits();
        if self.time.take_steps_changed() {
            self.out.show(ToUi::Steps(Box::new(self.time.steps())));
        }
        if !self.app.copy_held() {
            self.step_keys.forget_copy();
        }
        if let Some(held) = self.step_keys.held_news() {
            self.out.show(ToUi::StepsHeld(held));
        }
        if let Some(line) = self.time.take_later_note() {
            self.out.note(&format!("time: {line}"));
        }
        // The waiting cues' tempo copies, the loops' among them, and the
        // loops on keep pitch (5b.4, 5d.4d), as main.rs.
        let (time, looper) = (&mut self.time, &self.looper);
        self.tracks.copy_answers(
            |id| looper.loop_ready(id),
            |key, ready| {
                time.copies_ready(key, ready);
            },
        );
        let keeps = self.looper.keeps();
        if keeps != self.loop_keeps {
            self.loop_keeps = keeps;
            self.time
                .set_loop_keeps(keeps.iter().copied().filter(|k| k.0 != 0).collect());
        }
        // A loop cell's Print (audio tracks 5e): its pass to its track,
        // then into its cell, held while the time engine records, as
        // main.rs.
        let recording = matches!(
            self.time.info().state,
            mpfree_transport::State::Recording | mpfree_transport::State::CountIn
        );
        if let Some(line) = self.loop_prints.tend(
            &mut self.out,
            &mut self.time,
            &mut self.tracks,
            &mut self.looper,
            recording,
        ) {
            self.out.show(ToUi::Tell(line));
        }
        // A take clip's Overdub (6.2), as main.rs.
        if let Some(line) = self.loop_overdubs.tend(
            &mut self.out,
            &mut self.time,
            &mut self.tracks,
            &mut self.looper,
            recording,
        ) {
            self.out.show(ToUi::Tell(line));
        }
        // `|`, not `||`: both flags are taken.
        if self.time.take_changed() | self.tracks.take_changed() {
            self.tracks.keep_named(self.time.recordings());
            let st = crate::time_state(&self.time, &self.tracks);
            if st.audio_waits.needs_rev != self.needs_rev {
                self.needs_rev = st.audio_waits.needs_rev;
                let loops = self.time.loop_needs();
                self.tracks
                    .hold_copies(&self.time.copy_needs(), &loops, self.time.project());
                self.looper.launch_waits(loops.iter().map(|l| l.id));
            }
            self.out.show(ToUi::Time(Box::new(st)));
        } else {
            self.out.show(ToUi::Transport(self.time.info()));
        }
        if let Some(c) = self.cloud.take() {
            self.out.show(ToUi::SampleGrains(c));
        }
        // The line input's sine, when it is on: the sampler's input, and
        // the audio tracks' (as main.rs gives them the looper's input).
        let mut line = [0f32; PERIOD];
        if let Some(hz) = self.line_tone {
            let step = hz / RATE as f32;
            for x in line.iter_mut() {
                *x = 0.5 * (self.line_phase * std::f32::consts::TAU).sin();
                self.line_phase = (self.line_phase + step).fract();
            }
        }
        if let (Some(feed), Some(_)) = (self.rec_feed.as_mut(), self.line_tone) {
            feed.period_gain(self.time.block(), &line, &line, 0, self.rec_gain);
        }
        self.rec_gain.0 = self.rec_gain.1;
        // The looper's period, as main.rs runs it (`crate::loop_input`):
        // what the pads play (no MIDI out here), from the last period's
        // mix, a take's source held to its end; and the loop out to the
        // mixer's Loop track. It reads the loops for a save and lets an
        // open's clears land.
        let (mut pl, mut pr) = ([0f32; PERIOD], [0f32; PERIOD]);
        let homes = self.track_kits.homes(|t| !self.mix.instruments.plays(t));
        let pads = crate::pads_instrument(&self.app, &self.mix, &self.track_kits, false);
        let said = crate::loop_input(
            &mut self.looper,
            &mut self.mix,
            pads,
            &homes,
            &mut pl,
            &mut pr,
        );
        for (line, tell) in said.into_iter().flatten() {
            self.out.note(&line);
            if tell {
                self.out.show(ToUi::Tell(crate::looper_says(&line)));
            }
        }
        let (mut ll, mut lr) = ([0f32; PERIOD], [0f32; PERIOD]);
        for line in self.looper.follow_untracked() {
            self.out.note(&line);
        }
        self.looper
            .set_tempo_from_loop(crate::tempo_from_loop_allowed(
                self.app.settings.loop_tempo,
                &self.time,
                self.export.running(),
            ));
        self.looper.set_tempo_meant(self.app.tempo_by_hand);
        self.looper.set_smart_end(self.app.settings.smart_end);
        // The period's notes, for smart loop end, as main.rs gives them.
        if let Some(at) = self
            .time
            .take_notes(|frame, track, key, velocity| self.looper.note(frame, track, key, velocity))
        {
            self.looper.notes_lost(at);
        }
        let audio = self
            .recorded_audio
            .unwrap_or_else(|| self.tracks.host.tracks.has_regions());
        let said = self.looper.tend_snap(&mut self.time, audio);
        self.out.loop_start(said);
        let (said, song_tempo) = self.looper.tend_song(&mut self.time, self.export.running());
        self.out.loop_start(said);
        // Loops on audio tracks (phase 4b, for everyone since 4e.5), as
        // main.rs: the track player plans each track's loops, and each
        // loop a cell names is told its runs before the looper runs.
        {
            self.tracks
                .sync(self.time.project(), self.time.silenced(), false);
            self.tracks.loops_moving(&self.looper.moving_ids());
            let time = &self.time;
            self.tracks.plan_loops(time.block(), &|p| time.audio(p));
            let tracks = &mut self.tracks;
            self.looper.give_loop_id(|| tracks.fresh_loop_id());
            self.looper.give_layer_recs(|| tracks.fresh_recording_id());
            if let Some(line) = self.looper.write_layers(&mut self.tracks, PERIOD) {
                self.out.note(&line);
            }
            self.looper
                .tell_tracks(self.time.project(), self.tracks.loop_player());
            for line in self.looper.follow_free(&self.time.free_plan()) {
                self.out.note(&line);
            }
        }
        if let Some(line) = self.looper.run(self.time.block(), &mut ll, &mut lr) {
            self.out.note(&line);
        }
        let take = self
            .app
            .rec
            .ready
            .map(|take| take == crate::rec_arm::Take::Add);
        let exporting = self.export.running();
        let said = crate::loop_starts_song(&mut self.looper, &mut self.time, take, exporting);
        self.out.loop_start(said);
        let (said, tempo) =
            crate::loop_sets_tempo(&mut self.looper, &mut self.time, take, exporting);
        self.out.loop_start(said);
        self.out.smart_end(self.looper.take_smart());
        self.out.loop_start(self.looper.take_asks());
        let (said, snapped) = self.looper.take_snap();
        self.out.loop_start(said);
        self.out.loop_start(self.looper.take_song());
        self.loop_tempo = tempo.or(snapped).or(song_tempo).or(self.loop_tempo);
        // The Looper tab and the Play page's strip follow the loop, as
        // main.rs shows them: its wave a slice at a time, its changes in
        // the log, and the loop's view about as often as the transport card
        // (every 11 periods, 32 ms).
        if let Some(wave) = self
            .looper
            .wave_step(self.periods, crate::LOOP_WAVE_PERIODS)
        {
            self.out.show(ToUi::LoopWave(wave));
        }
        for line in self.looper.changes(|| self.time.position_text()) {
            self.out.note(&line);
        }
        // A loop recorded lands in a cell, as main.rs: on an audio track
        // (4e.4), the hint saying where; its cells follow it.
        if let Some(now) = self.looper.grid_now() {
            let before = self.time.project().tracks.len();
            let room = self.tracks.free_slot().is_some();
            let lines = self.time.loops_are_on(&now, &self.looper.loop_ids(), room);
            if !lines.is_empty() {
                self.looper.look_again();
                self.tracks
                    .sync(self.time.project(), self.time.silenced(), true);
                let pads = crate::pads_source(self.time.project(), &self.looper, &self.mix);
                for p in before..self.time.project().tracks.len() {
                    let source = self.looper.takes_from().0;
                    match self.tracks.records_as(p, source, pads.clone()) {
                        Ok(line) if !line.is_empty() => self.out.note(&format!("audio: {line}")),
                        Ok(_) => {}
                        Err(why) => self.out.note(&format!("audio: track {}: {why}", p + 1)),
                    }
                }
            }
            for line in lines {
                self.out.note(&format!("time: {line}"));
                self.out.show(ToUi::Tell(line));
            }
        }
        // The one UNDO follows the engines' steps (4d.1) and asks them to
        // forget what it can't reach (4d.3), as main.rs.
        {
            if let Some(next) = self.one_undo.follow(&self.time, &self.tracks, &self.looper) {
                self.out.show(ToUi::OneUndo(next));
            }
            let fx = self.one_undo.tend(
                &mut self.out,
                &mut self.time,
                &mut self.tracks,
                &mut self.looper,
            );
            self.fx.extend(fx);
            let fx = crate::follow_loop_target(
                &self.time,
                &self.tracks,
                &self.looper,
                &self.mix,
                &mut self.app,
            );
            self.fx.extend(fx);
        }
        if let Some(end) = self.looper.copy_ended() {
            let fx = crate::desk::copy_ended(&mut self.time, end);
            self.fx.extend(fx);
        }
        if self.periods.is_multiple_of(11) {
            let view = self.looper.view(self.app.settings.bpm);
            self.out.show(ToUi::Looper(Box::new(view)));
        }
        self.save_period();
        // The mixer's period (silence in): edits to its chains land here,
        // as they do in player_session's.
        if let Some(line) = self.mix.poll_built() {
            self.out.note(line);
        }
        // A Perform FX the Perform set put on came in, or one came off:
        // said, and the Perform view's Q-Links follow, as in main.rs.
        if crate::desk::tell_throw_said(&mut self.mix, &mut self.out) {
            self.out
                .show(crate::desk::throw_knobs(&self.mix, self.app.perform_set()));
        }
        // A switch of mode that came in: Q-Links and MIDI controls learned
        // on the insert's controls follow them, as in main.rs.
        for landed in self.mix.modes.take_landed() {
            self.music.retarget(&landed);
            self.out.show(ToUi::ParamsMoved(Box::new(landed)));
        }
        // The song's context and the mixer's, as main.rs.
        let song = mixing::ctx(
            RATE,
            self.periods * PERIOD as u64,
            self.app.settings.bpm,
            self.time.block(),
        );
        let ctx = mixing::ctx(
            RATE,
            self.periods * PERIOD as u64,
            self.app.settings.bpm,
            self.time.tempo_block(),
        );
        self.mix
            .mixer
            .set_song_clock(self.time.lead_bpm().map(|_| mixing::song_clock(&song)));
        let z = [0f32; PERIOD];
        let (mut l, mut r) = ([0f32; PERIOD], [0f32; PERIOD]);
        let silenced = self.time.silenced();
        self.tracks.sync(self.time.project(), silenced, false);
        self.tracks.feed_inside(&mut self.mix);
        {
            // Listen and the free cells through their tracks (4e.2, 4e.4),
            // the Loop group on each loop (4e.1), each loop on a track into
            // its track (4b), as main.rs.
            self.tracks.loop_listen(self.looper.listen_track());
            self.tracks.loop_free(&self.looper.free_cells());
            let (set, armed) = (self.loop_group.set(), self.time.audio_armed());
            let looper = &self.looper;
            self.loop_group.run(
                PERIOD,
                |n| looper.slot_out(n),
                |n| crate::loop_group::reaches(&set, armed, looper.slot_track(n)),
            );
            let (time, group) = (&self.time, &self.loop_group);
            self.tracks.period_with_loops(
                time.block(),
                time.tempo_map(),
                time.song_on(),
                // The line as the session plays it (main.rs: the looper's
                // copy of the capture).
                (&line, &line),
                &|p| time.audio(p),
                &|id| {
                    looper
                        .slot_of(id)
                        .and_then(|n| group.out(n))
                        .or_else(|| looper.track_loop(id))
                },
            );
            let tracks = &self.tracks;
            let plays: [Option<(usize, bool)>; mpfree_audiotracks::MAX_TRACKS] =
                std::array::from_fn(|s| {
                    let p = tracks.place(s)?;
                    let on = !tracks.loop_player().runs(s).is_empty();
                    Some((
                        self.mix.track_channel(p),
                        on && crate::loop_group::reaches(&set, armed, Some(p)),
                    ))
                });
            self.loop_group.sends(&mut self.mix.mixer, |s| plays[s]);
        }
        self.tracks.play_into(&mut self.mix);
        let mut played = 0;
        // A kit no track plays on a kit strip of its own (sampler step
        // 15d, part 2), as main.rs.
        let homes = self.track_kits.homes(|t| !self.mix.instruments.plays(t));
        self.mix.strip_kits(&self.app.named_kits(), &homes);
        if let Some(p) = self.sounds.as_mut() {
            p.set_tempo(self.time.lead_bpm().unwrap_or(self.time.info().bpm));
        }
        // Each instrument plays its own tuning or the song's, as main.rs
        // hands them over.
        for line in self.tunings_handed.follow(
            self.app.tunings(),
            &self.instrument_list,
            &self.synth,
            &mut self.mix,
            self.sounds.as_mut(),
        ) {
            self.out.note(&line);
        }
        if let Some(p) = self.sounds.as_mut() {
            let mut pads = self.mix.pads();
            p.render_routed(PERIOD, &mut pads);
            played = pads.played();
        }
        self.mix.drums(played, &mut l, &mut r);
        let (peak, _) = self
            .mix
            .period(&ctx, (&z, &z), (&ll, &lr), (&z, &z), &mut l, &mut r);
        // A set's song ending, as main.rs: its fade, and silence once over.
        if self.song_end.active() {
            if let Some(n) = self.song_end.period(peak, &mut l, &mut r) {
                self.out.show(ToUi::SongEnd(n));
            }
        }
        // Soundcheck's Muted, as main.rs: nothing leaves the outputs.
        if self.muted {
            l.fill(0.0);
            r.fill(0.0);
        }
        // The kit's pads whose mute or solo came due, as main.rs lands them.
        if let Some(h) = self.heard.as_mut() {
            h.extend(l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]));
        }
        // A capture of an effect's memory that has ended, as in main.rs.
        if let Some((held, end)) = self.mix.take_captured() {
            if let Err(ToUi::Captured(held, end)) = self.out.try_show(ToUi::Captured(held, end)) {
                self.mix.keep_captured(held, end);
            }
        }
        // An export takes this period's capture points and notes, as in
        // main.rs; a fast one waits for its files' room in place of the
        // card's write.
        if self.export.running() {
            self.export.notes(self.time.block());
            if let Some(run) = self.export.period(&mut self.mix.mixer, &mut self.time) {
                self.out.show(ToUi::ExportOver(run));
            }
        }
        if self.export.fast() {
            self.export.wait_for_room(self.periods);
        }
        // Freeze and Print, as player_session runs them.
        let n_tracks = self.time.project().tracks.len();
        let time = &self.time;
        match self
            .mix
            .takes_period(&song, n_tracks, &|t| time.now_playing(t))
        {
            Some(crate::takes::Said::Note(l)) => {
                let l = format!("mixer: {l}");
                self.out.note(&l);
                self.out.show(ToUi::Tell(l));
            }
            Some(crate::takes::Said::Printed(name, p)) => self.out.show(ToUi::Printed(name, p)),
            None => {}
        }
        let now = self.now();
        if let Some(mut st) = self.mix.poll_state(now) {
            // As main.rs dresses them: the audio tracks' strips, and every
            // track's strip's M and S its track's (one mute per track).
            let (project, silenced) = (self.time.project(), self.time.silenced());
            self.tracks
                .dress_strips(&mut st, project, silenced, &self.mix);
            crate::desk::dress_track_strips(&mut st, &self.time, &self.mix);
            self.out.show(ToUi::Mixer(Box::new(st)));
        }
        let (view, bpm) = (self.app.view(), self.time.info().bpm);
        let Session {
            panels,
            mix,
            out,
            app,
            time,
            ..
        } = self;
        let notes = |t| crate::modpanels::NotesSource::of(app, time, t);
        panels.poll(view, mix, &notes, bpm, now, &mut |m| out.show(m));
        self.out.show(ToUi::PlayLevels(self.mix.play_levels()));
        self.periods += 1;
        self.feed_screen();
        self.screen.tick(PERIOD_S as f32);
        // The library here runs inline (no worker thread), so the browser
        // is never busy and the screen's tick doesn't step it: a save's
        // answer (ProjectSaved) waits for it, as the worker's would.
        self.screen.step_browser();
        self.settle();
    }

    /// A save, as `player_session` makes one: the Looper's loops are read
    /// first (as they play), then what every engine holds is copied for
    /// the screen, which writes the parts into the library.
    fn save_period(&mut self) {
        // An open going in: the mixer's swap and the loops, a few edits a
        // period, as player_session tends them.
        if self.mix.opening() {
            if let Some(line) = self.mix.tend_open() {
                self.out.note(&line);
            }
        }
        if self.looper.opening() {
            if let Some(line) = self.looper.tend_open() {
                self.out.note(&line);
            }
        }
        if let Some(line) = self.tracks.take_note() {
            self.out.note(&line);
        }
        if let Some(line) = self.tracks.take_file_line() {
            self.out.note(&line);
        }
        // As main.rs: a take made whole is unsaved work, and the SD card's
        // spare copy of its part can go.
        if self.tracks.take_joined() {
            self.out.show(ToUi::TakeJoined);
        }
        if let Some(what) = self.tracks.take_left_out() {
            self.out.left_out(what);
        }
        if std::mem::take(&mut self.save_asked) {
            if self.mix.opening() || self.looper.opening() || self.tracks.opening() {
                self.out
                    .note("project: not saved, a project is still opening (try again in a moment)");
            } else if self.collect_now {
                self.out.note("project: already saving");
            } else {
                let line = self.looper.save();
                self.loops_saving = self.looper.saving().is_some();
                if !self.loops_saving {
                    self.out
                        .note(&format!("project: saving without the loops ({line})"));
                }
                self.audio_saving = self.tracks.host.save();
                if !self.audio_saving {
                    self.out.note(
                        "project: saving without the audio tracks (their worker did not start)",
                    );
                }
                self.collect_now = true;
            }
        }
        if self.loops_saving {
            self.loops_held = self.looper.take_saved();
            self.loops_saving = self.loops_held.is_none();
        }
        if self.audio_saving {
            self.audio_held = self.tracks.take_saved(self.time.project());
            self.audio_saving = self.audio_held.is_none();
        }
        if self.collect_now && !self.loops_saving && !self.audio_saving {
            self.collect_now = false;
            let (loops, audio) = (self.loops_held.take(), self.audio_held.take());
            self.collect(loops, audio);
        }
    }

    fn collect(
        &mut self,
        loops: Option<mpfree_looper::save::Saved>,
        audio: Option<mpfree_audiotracks::save::Saved>,
    ) {
        let c = crate::project::Collected {
            tempo: self.app.settings.bpm,
            swing: self.time.info().swing,
            clips: self.time.project().clone(),
            mixer: crate::project::mixer_text(&self.mix.mixer, self.mix.pad_mutes()),
            modu: self.mix.modu.save(),
            synth: crate::project::synth_text(&self.app.synth_settings(), &self.synth.sounds()),
            arp: self.app.arp_part(),
            perform: self.app.perform_set().text(),
            xy: self.xy_yours.text(),
            instruments: crate::project::instruments_text(&self.mix.instruments),
            track_kits: crate::project::track_kits_text(
                &self.track_kits,
                &self.mix.instruments,
                &self.instrument_list,
                self.time.project().tracks.len(),
            ),
            instrument_list: self.instrument_list.text(),
            pads: self.app.pads_part(),
            tunings: self.app.tunings_part(),
            loops,
            audio,
        };
        self.out.show(ToUi::ProjectParts(Box::new(c)));
    }

    /// An opened project (or New) swapped in between two periods, as
    /// `player_session` swaps it.
    fn open_project(&mut self, mut o: Box<crate::project::Opening>) {
        use mpfree_time_ui::TimeAction;
        use mpfree_transport::Command;
        self.fx
            .push(Effect::Time(TimeAction::Transport(Command::Stop)));
        self.fx.push(Effect::StopSounds);
        // A set's song ended into silence: the new one sounds, as main.rs.
        self.song_end.reset();
        // A new or opened project arms the notes (rec_arm.rs).
        self.app.rec = crate::rec_arm::RecArm::default();
        self.out.show(ToUi::Rec(self.app.rec));
        // A save under way stops: the project changes under it.
        if self.collect_now {
            self.looper.cancel_save();
            self.tracks.host.cancel_save();
            if let Some(l) = self.loops_held.take() {
                self.looper.drop_saved(l);
            }
            if let Some(a) = self.audio_held.take() {
                self.tracks.host.drop_saved(a);
            }
            (self.loops_saving, self.audio_saving, self.collect_now) = (false, false, false);
            self.out
                .note("project: the save stopped, a project is opening");
        }
        if let Some(bpm) = o.tempo {
            let fx = self.app.set_tempo(bpm);
            self.fx.extend(fx);
        }
        self.app.tempo_by_hand = false;
        if let Some(mut t) = o.time.take() {
            (t.metronome, t.click_gain) = (self.time.metronome, self.time.click_gain);
            std::mem::swap(&mut self.time, &mut *t);
            // Told the waits' needs and the loops on keep pitch afresh,
            // as main.rs (its copy waits stay off here, as they were).
            self.needs_rev = 0;
            self.loop_keeps = [(0, 0.0); mpfree_looper::MAX_LOOPS];
            o.time = Some(t);
            self.out.show(ToUi::Time(Box::new(self.time.state())));
        }
        if let Some(sw) = o.swing {
            self.fx
                .push(Effect::Time(TimeAction::Transport(Command::SetSwing(sw))));
        }
        // Your XY layouts, as main.rs: the one playing lets go before the
        // mixer changes, and the project's plays once its mixer is in.
        self.mix.xy_yours(None);
        let (song, notes) = crate::xy_song::XySong::parse(o.xy.as_deref().unwrap_or(""));
        for line in notes {
            self.out.note(&format!("project: {line}"));
        }
        self.xy_yours = song;
        self.xy_turns.clear();
        self.xy_opening = true;
        if let Some(m) = o.mix.take() {
            self.mix.open(m);
        }
        // Its patches, and the keys play its patch 1, as main.rs (live
        // shows C1).
        self.music.patches_stopped();
        if let Some(p) = o.patches.as_mut() {
            self.music.swap_patches(p);
        }
        if !self
            .music
            .pick_patch(Some(0), mpfree_patch::keys::When::Now)
        {
            self.music.pick_patch(None, mpfree_patch::keys::When::Now);
        }
        if let Some((options, sounds)) = o.synth.take() {
            for line in self.synth.set_sounds(&sounds) {
                self.out.note(&line);
            }
            let (notes, fx) = self.app.open_synth(&options);
            for line in notes {
                self.out.note(&format!("project: {line}"));
            }
            self.fx.extend(fx);
            self.out.show(ToUi::Synth(self.synth.state()));
            o.synth = Some((options, sounds));
        }
        // The sends, as main.rs sets them (the session builds no own
        // instruments, so only those to instruments already here play).
        self.mix.instruments.clear_sends();
        for line in crate::open_sends(&mut self.mix.instruments, &o.sends) {
            self.out.note(&line);
        }
        self.app
            .set_track_sends(&crate::sends_now(&self.mix.instruments));
        // What each track plays, as main.rs takes it.
        self.track_kits = crate::sampler::TrackKits::new(self.kits);
        for &(track, kit) in &o.track_kits {
            if kit.is_some_and(|k| k >= self.kits)
                || !self.track_kits.set(track, kit.unwrap_or(self.kits))
            {
                self.out
                    .note(&format!("project: track {} plays kit 1", track + 1));
            }
        }
        self.kit_to = Some(self.track_kits.entry(self.app.track()));
        // An old project's kit 1 pad mutes, each kit 1 track's (step 10).
        if let Some(line) = crate::carry_pad_mutes(&mut self.mix, &self.track_kits, &mut self.time)
        {
            self.out.note(&line);
        }
        std::mem::swap(&mut self.instrument_list, &mut o.instrument_list);
        // Every kit place here has an id, as main.rs gives them.
        let gone = self.instrument_list.kit_ids().listed_from(self.kits);
        if gone > 0 {
            self.out.note(&format!(
                "project: {gone} of its kits aren't here ({} kits), so they are gone from its list of instruments",
                self.kits
            ));
        }
        self.instrument_list.follow_kits(self.kits);
        self.out
            .show(ToUi::KitIds(Box::new(self.instrument_list.kit_ids())));
        // As main.rs: the app has the list before the pads part names one.
        self.app.open_list(&self.instrument_list);
        let (notes, fx) = self.app.open_arp(o.arp.as_deref());
        for line in notes {
            self.out.note(&line);
        }
        self.fx.extend(fx);
        let (notes, fx) = self.app.open_perform(o.perform.as_deref());
        for line in notes {
            self.out.note(&line);
        }
        self.fx.extend(fx);
        self.app.forget_copies();
        let (notes, fx) = self.app.open_pads(o.pads.as_deref());
        for line in notes {
            self.out.note(&line);
        }
        self.fx.extend(fx);
        let (notes, fx) = self.app.open_tunings(o.tunings.as_deref());
        for line in notes {
            self.out.note(&line);
        }
        self.fx.extend(fx);
        if o.clear_loops {
            let line = self.looper.clear_all();
            self.out.note(&line);
        }
        if o.clear_audio {
            // Recordings end; the tracks empty once they have.
            self.tracks.bind(o.audio_slots);
            self.tracks.clear();
        }
        for line in o.notes.drain(..) {
            self.out.note(&line);
        }
        self.out.note(&format!("project: {} is in", o.what));
        self.out.show(ToUi::ProjectBack(o));
    }

    /// An action from the screen: the control side's through the desk, the
    /// rest as the audio loop takes it.
    pub fn route(&mut self, a: FromUi) {
        self.sent.push(super::short(&a));
        let t = self.t();
        let now = self.now();
        let mix_turn = crate::mixturns::before_ui(&a, &self.mix, self.app.view() == View::Mixer);
        if crate::step_turn(&a) {
            self.step_keys.turned();
        }
        crate::record_knob(&a, &self.app, &self.mix, &mut self.time);
        let mut fx = std::mem::take(&mut self.fx);
        // A ready-made layout picked on the XY pad's list: none of yours
        // plays from now (as main.rs).
        let xy_picked = matches!(a, FromUi::PlayFx(mixing::PlayFx::XyEffect(_)));
        let rest = {
            let (mut d, out) = self.desk();
            d.screen(a, t, out, &mut fx)
        };
        self.fx = fx;
        if xy_picked && self.xy_yours.playing.take().is_some() {
            self.xy_show();
        }
        // As the audio loop does: a mixer turn, from its value before the
        // desk set it.
        if let Some(turn) = mix_turn {
            crate::mixturns::record(&mut self.mix_turns, turn, self.level_db, now);
        }
        let Some(a) = rest else { return };
        match a {
            FromUi::Pad { pad, down } if pad < 16 => {
                let v = self.app.settings.screen_velocity;
                self.pad_edge(pad, v, down);
            }
            FromUi::Pad { .. } => {}
            FromUi::LoopGroup(set) => self.loop_group.set_to(set),
            // A scale row's note: no sound is rendered here.
            FromUi::Audition { .. } => {}
            // The Pads tab's strip, as main.rs turns the page.
            FromUi::PadBank(b) if b < app::KIT_PAGES && !self.synth_on => {
                let fx = self.app.set_pad_page(b);
                self.fx.extend(fx);
                self.out.note(&format!(
                    "pad bank {}: pads {}-{}",
                    app::bank_letter(b),
                    app::kit_pad_name(b * 16),
                    app::kit_pad_name(b * 16 + 15)
                ));
                self.out.show(ToUi::PadPage(b));
            }
            FromUi::PadBank(_) => {}
            FromUi::Kit(k) => {
                self.kit_to = Some(k.min(self.kits));
            }
            FromUi::Synth(mpfree_synth_ui::SynthAction::Set { id, value }) => {
                let from = self.synth.value(id);
                self.synth.set(id, value);
                let to = self.synth.value(id);
                self.synth_turns.turned(id, from, to, now);
            }
            // The Synth tab's preset picker, as main.rs.
            FromUi::Preset(ask) => {
                let track = self.app.track();
                if !self.mix.instruments.plays(track) && ask.changes_sound() {
                    self.synth_turns.clear();
                }
                let track = crate::instrument_track(&self.mix.instruments, track);
                self.presets
                    .act(ask, track, &mut self.synth, &mut self.mix, &mut self.out);
            }
            // As main.rs (step 4c).
            FromUi::NewTrackSound {
                track,
                engine,
                give,
            } => {
                let made = self.presets.give(
                    track,
                    &engine,
                    give,
                    &self.synth,
                    &mut self.mix,
                    &mut self.out,
                );
                if let Some(held) = made {
                    self.app.set_track_sound(track, Some(held));
                    self.app.mark_project_edit();
                    // What main.rs's loop does with what the builder made,
                    // on its next period.
                    while self.mix.poll_instruments().is_some() {}
                    self.app
                        .set_track_sound(track, self.mix.instruments.held(track));
                }
            }
            FromUi::Synth(mpfree_synth_ui::SynthAction::Preset(k)) => {
                self.synth_turns.clear();
                if let Some(name) = self.synth.load_preset(k).map(str::to_string) {
                    self.out.note(&format!(
                        "synth: preset {} of {}, {name}",
                        k + 1,
                        self.synth.preset_count()
                    ));
                    self.out.show(ToUi::SynthValues(self.synth.values()));
                }
            }
            // The kit's view goes back at once (the sampler would swap it in).
            FromUi::SampleView(swap) => self.out.show(ToUi::SampleViewBack(swap)),
            FromUi::Preview(p) => {
                if let Some(old) = self.preview.replace(p) {
                    self.out.show(ToUi::PreviewBack(old));
                }
            }
            FromUi::PreviewStop => {
                if let Some(p) = self.preview.as_mut() {
                    p.stop();
                }
            }
            FromUi::SampleInput(feed) => {
                let old = match feed {
                    Some(f) => self.rec_feed.replace(f),
                    None => self.rec_feed.take(),
                };
                if let Some(old) = old {
                    self.out.show(ToUi::SampleInputBack(old));
                }
            }
            FromUi::SampleSource(src) => {
                self.mix.set_rec_source(src);
            }
            FromUi::SampleGain(db) => self.rec_gain.1 = 10f32.powf(db / 20.0),
            FromUi::SampleGrains(c) => self.cloud = Some(c),
            // A tap on a track's sound line on Arrange, as main.rs: the
            // track is picked and the Synth tab's MENU opens on its
            // Instrument row, showing that track's instrument.
            FromUi::TrackInstrument(track) if track < self.time.project().tracks.len() => {
                if self.time.selected() != Some(track) {
                    let pick = mpfree_time_ui::TimeAction::Pick(track);
                    self.fx.push(Effect::Time(pick));
                }
                let e = self.app.open_track_instrument(track);
                self.fx.extend(e);
                let tab = crate::synth_tab(&self.synth, &self.mix, track, &self.presets);
                self.out.show(ToUi::Synth(tab));
            }
            FromUi::TrackInstrument(track) => {
                self.out.note(&format!("arrange: no track {}", track + 1))
            }
            // A MIDI file from BROWSE, as main.rs.
            FromUi::MidiFile(m) => {
                let (synth, kits) = (&*self.synth, &self.track_kits);
                let own = &self.mix.instruments;
                let kit_notes = self.sounds.as_ref().map(crate::sampler::KitNotes::of);
                let kit_notes = kit_notes.unwrap_or_default();
                let n = self.time.track_count();
                let notes = crate::notes_tracks(own, kits, synth, &kit_notes, n);
                let notes_on = |t: usize| t < 128 && notes >> t & 1 == 1;
                let r = crate::midi_file::put(&mut self.time, &m, notes_on, |t, n| {
                    let synth_has = kits.plays_synth(t).then_some(synth);
                    crate::midi_file::pad_on_track(own, synth_has, t, n)
                });
                let (Ok(line) | Err(line)) = r;
                self.out.note(&line);
                self.out.show(ToUi::Tell(line));
            }
            // Your XY layouts, as main.rs.
            FromUi::Xy(act) => {
                let (sounds, kits, listed) =
                    (&self.sounds, &self.track_kits, &self.instrument_list);
                let pads = |owner, id: u16| {
                    let (kit, pad) = crate::learned_kit(listed, kits, owner)?;
                    crate::pad_describe(sounds.as_ref()?, kit, pad, id)
                };
                let mut xy = crate::XyHere {
                    song: &mut self.xy_yours,
                    mix: &mut self.mix,
                    synth: &self.synth,
                    app: &self.app,
                    listed,
                    pads: &pads,
                    time: &self.time,
                };
                let lines = xy.act(act);
                let v = xy.view();
                for line in lines {
                    self.out.note(&format!("xy: {line}"));
                    self.out.show(ToUi::Tell(line));
                }
                self.out.show(v);
                if let Some((name, text)) = self.xy_yours.saving.take() {
                    self.out.show(ToUi::XyLayoutText { name, text });
                }
            }
            FromUi::SaveProject => self.save_asked = true,
            FromUi::OpenProject(o) => self.open_project(o),
            // A set's song ends as main.rs ends it: no new notes first (the
            // transport's STOP), then its ending.
            FromUi::SongEnd(end) => {
                use mpfree_time_ui::TimeAction;
                use mpfree_transport::Command;
                if end != crate::song_end::End::Now
                    && !self.song_end.active()
                    && self.time.info().state.rolling()
                {
                    self.fx
                        .push(Effect::Time(TimeAction::Transport(Command::Stop)));
                }
                self.song_end.start(end);
                self.out.note(&format!("show: the song ends: {end:?}"));
            }
            FromUi::SongEndReset => self.song_end.reset(),
            FromUi::Muted(m) => self.muted = m,
            FromUi::OpenLoops(l) => self.looper.open(*l),
            FromUi::OpenAudio(a) => self.tracks.open(*a),
            FromUi::AudioFiles(dir) => self.tracks.record_to(dir),
            FromUi::LayerDir(dir) => self.tracks.layer_dir(dir),
            FromUi::AudioDrive(lease) => self.tracks.own_drive(lease),
            FromUi::AudioJoin(mark, places) => self.tracks.join_card(mark, places),
            FromUi::CardUse => self.out.show(ToUi::CardUse(self.tracks.card_use())),
            FromUi::StorageAsk => self
                .out
                .show(ToUi::StorageUse(Box::new(self.tracks.storage_use()))),
            FromUi::AudioSavedInto(dir) => self.tracks.saved_into(dir),
            FromUi::ExportAsk => {
                // Nothing plays outside here, and every track plays the
                // pads: the drum kit's strip or the synth's.
                let pads = mpfree_fx::StripId::Track(if self.synth_on {
                    mixing::SYNTH
                } else {
                    mixing::DRUMS
                });
                let f = crate::export::Facts::gather(
                    &self.time,
                    &self.mix,
                    mpfree_export::Rig::default(),
                    &|_| false,
                    &|_| pads,
                    &self
                        .tracks
                        .heard(self.time.project(), self.time.silenced(), &self.mix),
                );
                self.out.show(ToUi::ExportFacts(Box::new(f)));
            }
            FromUi::Export(run) => {
                match self.export.begin(run, &mut self.mix.mixer, &mut self.time) {
                    // With replays, the arps' random notes start the same
                    // in every pass, as in main.rs.
                    Ok(()) if self.export.replays() => self.app.arps.reseed(),
                    Ok(()) => {}
                    Err(run) => self.out.show(ToUi::ExportOver(run)),
                }
            }
            // The sampler's and the store's: nothing to check here.
            // The song's patches (live shows C1), as main.rs takes them:
            // the old ones go back to the screen.
            FromUi::Patches(mut p) => {
                self.music.swap_patches(&mut p);
                self.out.show(ToUi::PatchesBack(p));
            }
            FromUi::PickPatch(to) => {
                self.music.pick_patch(to, mpfree_patch::keys::When::Now);
            }
            FromUi::SaveTouch(_)
            | FromUi::Slice { .. }
            | FromUi::SampleLiveChop { .. }
            | FromUi::SampleHit { .. }
            | FromUi::SampleTake { .. }
            | FromUi::SampleKey { .. }
            | FromUi::SamplePadLive { .. }
            | FromUi::SaveBrowserLists(_)
            | FromUi::SaveCardTests(_)
            | FromUi::SaveReport(_) => {}
            FromUi::UndoHistory(on) => {
                let (rows, now) = match on {
                    gui::UndoOn::Synth => self
                        .synth_turns
                        .rows("Start: the sound before these turns", |t| {
                            crate::synth_turn_row(&self.synth, t.key, t.to)
                        }),
                    gui::UndoOn::Mixer => self
                        .mix_turns
                        .rows("Start: the mix before these turns", |t| {
                            crate::mixturns::row(t)
                        }),
                    gui::UndoOn::Xy => self.xy_turns.rows("Start: before these lifts", |t| {
                        crate::xy_turn_row(
                            &self.mix,
                            &self.synth,
                            &self.time,
                            &self.instrument_list,
                            t,
                        )
                    }),
                };
                self.out.show(ToUi::UndoHistory { on, rows, now });
            }
            FromUi::UndoOn { on, redo } => {
                let line = match on {
                    gui::UndoOn::Synth => {
                        let turn = if redo {
                            self.synth_turns.redo()
                        } else {
                            self.synth_turns.undo()
                        };
                        turn.map(|t| {
                            self.synth.set(t.key, if redo { t.to } else { t.from });
                            self.out.show(ToUi::SynthValues(self.synth.values()));
                            crate::synth_turn_said(&self.synth, t.key, redo)
                        })
                    }
                    gui::UndoOn::Mixer => {
                        let turn = if redo {
                            self.mix_turns.redo()
                        } else {
                            self.mix_turns.undo()
                        };
                        turn.map(|t| {
                            let (line, level) = crate::mixturns::apply(&mut self.mix, &t, redo);
                            if let Some(db) = level {
                                self.level_db = db;
                                self.out.show(ToUi::Level { db });
                            }
                            line
                        })
                    }
                    gui::UndoOn::Xy => {
                        let turn = if redo {
                            self.xy_turns.redo()
                        } else {
                            self.xy_turns.undo()
                        };
                        turn.map(|t| {
                            let (mut pads_learned, mut turned) = (Vec::new(), false);
                            for (addr, v) in crate::xy_song::turn_values(&t, redo) {
                                if crate::xy_own::is_own(addr) {
                                    let mut side = crate::OwnReach {
                                        synth: &mut self.synth,
                                        own: &mut self.mix.instruments,
                                        player: self.sounds.as_mut(),
                                        kits: &self.track_kits,
                                        listed: &self.instrument_list,
                                        pads_learned: &mut pads_learned,
                                        synth_turned: &mut turned,
                                        app: Some(&mut self.app),
                                        arp_fx: Vec::new(),
                                    };
                                    crate::xy_own::OwnSide::keep(&mut side, addr, v);
                                    self.fx.extend(side.arp_fx);
                                } else {
                                    self.panels.set_param(&mut self.mix, addr, v, false);
                                }
                            }
                            self.own_told(pads_learned, turned);
                            format!(
                                "{}: {}",
                                if redo { "redo" } else { "undo" },
                                crate::xy_turn_row(
                                    &self.mix,
                                    &self.synth,
                                    &self.time,
                                    &self.instrument_list,
                                    &t
                                )
                            )
                        })
                    }
                };
                let line = line.unwrap_or_else(|| {
                    format!(
                        "Nothing to {} on this page",
                        if redo { "redo" } else { "undo" }
                    )
                });
                self.fx.push(Effect::Tell(line));
            }
            other => panic!("the desk handed back {}", super::short(&other)),
        }
    }

    /// Your XY layouts to the screen, as main.rs's `xy_view`.
    fn xy_show(&mut self) {
        let (sounds, kits, listed) = (&self.sounds, &self.track_kits, &self.instrument_list);
        let pads = |owner, id: u16| {
            let (kit, pad) = crate::learned_kit(listed, kits, owner)?;
            crate::pad_describe(sounds.as_ref()?, kit, pad, id)
        };
        let v = crate::xy_view(
            &mut self.xy_yours,
            &self.mix,
            &self.synth,
            &self.app,
            &self.instrument_list,
            &pads,
            &self.time,
        );
        self.out.show(v);
    }

    /// Whether the Synth tab's and the mixer's turns have something to
    /// undo, when that changes (as the audio loop tells the screen).
    fn tell_turns(&mut self) {
        let ready = (
            !self.synth_turns.done().is_empty(),
            !self.mix_turns.done().is_empty(),
            !self.xy_turns.done().is_empty(),
        );
        if ready != self.turns_told {
            self.turns_told = ready;
            self.out.show(ToUi::TurnsReady {
                synth: ready.0,
                mixer: ready.1,
                xy: ready.2,
            });
        }
    }

    /// The app's effects: the control side's through the desk, the rest as
    /// the audio loop takes them.
    fn effects(&mut self) {
        // What REC leaves alone with the synth chosen for the pads, as
        // main.rs: kits picked (the session has no MIDI out), and where it
        // records the pads as they are.
        self.app.set_configured(self.track_kits.picked());
        self.app.set_synth_tracks(self.track_kits.on_synth());
        let kits = &self.track_kits;
        self.app.set_kit_tracks(|k| kits.on_kit(k));
        for _ in 0..8 {
            if self.fx.is_empty() {
                return;
            }
            let mut later = Vec::new();
            for e in std::mem::take(&mut self.fx) {
                let rest = {
                    let (mut d, out) = self.desk();
                    d.effect(e, out, &mut later)
                };
                let Some(e) = rest else { continue };
                match e {
                    Effect::Light(note, value) => {
                        self.lights[usize::from(note & 0x7F)] = value;
                        if crate::akai::app_lights(note) {
                            self.sent_lights[usize::from(note & 0x7F)] = value;
                        }
                    }
                    Effect::Octave(d) if self.synth_on => {
                        if self.synth.shift_octave(d) {
                            self.app.set_pad_layout(Some(self.synth.pad_layout()));
                            self.out.show(ToUi::KitChanged {
                                kit: self.kits,
                                view: self.synth.kit_view(),
                            });
                        }
                    }
                    Effect::Octave(d) => {
                        let now = self.kit_to.unwrap_or(self.kit) as i64;
                        self.kit_to =
                            Some((now + d as i64).rem_euclid(self.kits as i64 + 1) as usize);
                    }
                    Effect::SynthPads(p) => {
                        if self.synth.set_settings(p) {
                            self.out.show(ToUi::Synth(self.synth.state()));
                        }
                        self.out.show(ToUi::KitChanged {
                            kit: self.kits,
                            view: self.synth.kit_view(),
                        });
                        if self.synth_on {
                            self.app.set_pad_layout(Some(self.synth.pad_layout()));
                        }
                    }
                    // As main.rs: the screen lets go of every finger too.
                    Effect::StopSounds => {
                        self.synth.stop();
                        self.out.show(ToUi::LetGo);
                    }
                    // What the pads play, as main.rs: the screen names it;
                    // the pads follow once the kit has (change_kit).
                    Effect::PadsFocus(f) => {
                        self.out.show(ToUi::PadsFocus(f));
                        self.pads_shown.0 = f;
                    }
                    // REC with the synth chosen for the pads, as main.rs:
                    // the track plays the same synth from now on, as a pick
                    // of Synth.
                    Effect::SynthOnTrack(t) => {
                        if self.track_kits.set(t, self.track_kits.synth()) {
                            self.out
                                .show(ToUi::TrackKits(Box::new(self.track_kits.clone())));
                        }
                        if t == self.app.track() {
                            self.kit_to = Some(self.track_kits.synth());
                        }
                    }
                    // As main.rs (sampler step 15).
                    Effect::KitOnTrack { track, kit } => {
                        if self.track_kits.set(track, kit) {
                            self.out
                                .show(ToUi::TrackKits(Box::new(self.track_kits.clone())));
                        }
                        if track == self.app.track() {
                            self.kit_to = Some(kit);
                        }
                    }
                    // As main.rs: opening a page changes what no track plays.
                    Effect::Show(v) => {
                        if v == View::Synth
                            && !self.kit_to.map_or(self.synth_on, |k| k == self.kits)
                            && !self.mix.instruments.plays(self.app.track())
                        {
                            self.out
                                .show(ToUi::Tell(crate::synth_tab_hint(self.app.track())));
                        }
                        self.out.show(ToUi::Show(v));
                    }
                    Effect::ProgEdit => {
                        let synth_now = self.kit_to.map_or(self.synth_on, |k| k == self.kits);
                        if synth_now {
                            later.extend(self.app.open_tab(View::Synth));
                        } else {
                            later.extend(self.app.open_tab(View::Pads));
                        }
                    }
                    Effect::Bank { button, shift } if button < 4 => {
                        let now = self.kit_to.unwrap_or(self.kit);
                        if now == self.kits {
                            let target =
                                app::bank_target(self.synth.settings().bank % 8, button, shift);
                            later.extend(self.app.synth_bank(target));
                        } else {
                            // The kit's page, as main.rs turns it.
                            let page = app::bank_target(self.app.pad_page(), button, shift);
                            later.extend(self.app.set_pad_page(page));
                            self.out.note(&format!(
                                "pad bank {}: pads {}-{}",
                                app::bank_letter(page),
                                app::kit_pad_name(page * 16),
                                app::kit_pad_name(page * 16 + 15)
                            ));
                            self.out.show(ToUi::PadPage(page));
                        }
                    }
                    Effect::Bank { .. } => {}
                    // The bank buttons' lights (TRACK MUTE's bank): the
                    // session keeps no bank lights of its own.
                    Effect::BankLights => {}
                    Effect::Audio(p) => self.out.note(&format!("audio buffer: {p} periods")),
                    Effect::Quit => self.quit = true,
                    Effect::SavePatterns(_) | Effect::SavePhrases(_) => {}
                    Effect::SaveProject => self.save_asked = true,
                    // 16 LEVEL, as main.rs: the synth's pads open Transpose;
                    // the Drums engine's have neither.
                    Effect::SixteenLevels
                        if (self.synth_on || self.kit_to == Some(self.kits))
                            && !self.synth.plays_notes() =>
                    {
                        self.out.note(crate::DRUMS_NO_LEVELS)
                    }
                    Effect::SixteenLevels => self.out.show(ToUi::SixteenLevels),
                    // As main.rs: an empty kit pad held + REC arms a pad
                    // take; with no sampler in the session, REC as alone.
                    Effect::PadRec(held) => later.push(crate::desk::pad_rec(
                        &held,
                        self.track_kits.kit_of(self.app.track()),
                        |k, p| self.sounds.as_ref().is_none_or(|s| s.has_sound(k, p)),
                    )),
                    // A track's own instrument is built beside the audio
                    // thread, which the session leaves out: the track keeps
                    // what it had, and the screen hears so.
                    // As main.rs: Kit takes the track's own instrument out
                    // (or ends its send), and the tracks that played it
                    // play their kits again.
                    Effect::TrackSound { track, id: None } => {
                        let senders = self.mix.instruments.senders(track);
                        if self.mix.instruments.take_out(track) {
                            self.out
                                .note(&format!("track {}: plays the kit", track + 1));
                            if let Some(s) = crate::sends_ended(senders, track) {
                                self.out.note(&s);
                                self.out.show(ToUi::Tell(s));
                            }
                        }
                        let held = self.mix.instruments.held(track);
                        self.app.set_track_sound(track, held);
                        self.app
                            .set_track_sends(&crate::sends_now(&self.mix.instruments));
                    }
                    // A synth picked in the list of synths for the pads
                    // (step 6): made at once, as the builder thread would,
                    // in its free place.
                    Effect::TrackSound {
                        track,
                        id: Some(id),
                    } if track >= crate::instruments::TRACKS => {
                        let engine = crate::synth::Engine::from_node_id(id)
                            .unwrap_or(crate::synth::Engine::Poly);
                        let (id, extras, values) = self.synth.sound_of(engine);
                        let plugins = crate::plugins::Plugins::none();
                        let made =
                            crate::instruments::make(&plugins, id, &extras, &values, RATE, PERIOD)
                                .expect("an engine's copy");
                        let pads = self.synth.pads_for(engine);
                        let tuning = self.synth.tuning_now();
                        if self
                            .mix
                            .instruments
                            .put(track, made, pads, &tuning)
                            .is_err()
                        {
                            self.out.note("the pads' synth: not put in");
                        }
                        let held = self.mix.instruments.held(track);
                        self.app.set_track_sound(track, held);
                    }
                    Effect::TrackSound { track, .. } => {
                        self.out.note(&format!(
                            "track {}: own instruments are not built in the test session",
                            track + 1
                        ));
                        let held = self.mix.instruments.held(track);
                        self.app.set_track_sound(track, held);
                    }
                    // As main.rs (step 4).
                    Effect::TrackSend { track, to } => {
                        let (lines, tell) = crate::send_track(&mut self.mix.instruments, track, to);
                        for line in &lines {
                            self.out.note(line);
                        }
                        if let Some(s) = tell {
                            self.out.show(ToUi::Tell(s));
                        }
                        let held = self.mix.instruments.held(track);
                        self.app.set_track_sound(track, held);
                        self.app
                            .set_track_sends(&crate::sends_now(&self.mix.instruments));
                    }
                    // As main.rs (step 4c), the copy made at once, as the
                    // builder thread would.
                    Effect::TrackCopy { track, from } => {
                        let name = self
                            .mix
                            .instruments
                            .held(from)
                            .map_or("instrument", |h| h.name);
                        if let Some((id, (extras, values))) =
                            crate::sound_of_track(&self.mix.instruments, from)
                        {
                            let plugins = crate::plugins::Plugins::none();
                            let made = crate::instruments::make(
                                &plugins, id, &extras, &values, RATE, PERIOD,
                            )
                            .expect("a copy of an engine");
                            let engine = crate::synth::Engine::from_node_id(id)
                                .unwrap_or(crate::synth::Engine::Poly);
                            let pads = self.synth.pads_for(engine);
                            let tuning = self.synth.tuning_now();
                            if self.mix.instruments.put(track, made, pads, &tuning).is_ok() {
                                let s = crate::copied_note(track, from, name);
                                self.out.note(&s);
                                self.out.show(ToUi::Tell(s));
                            }
                        }
                        let held = self.mix.instruments.held(track);
                        self.app.set_track_sound(track, held);
                        self.app
                            .set_track_sends(&crate::sends_now(&self.mix.instruments));
                    }
                    other => panic!("the desk handed back {other:?}"),
                }
            }
            self.fx.extend(later);
            self.change_kit();
        }
    }

    /// A kit (or the synth) picked this period for the armed track, or
    /// the pads following the armed track, as main.rs takes it; then what
    /// the pads play (app/pads_focus.rs).
    fn change_kit(&mut self) {
        // As main.rs: a kit picked leaves the pads' own choice alone
        // (sampler step 15b), and so does the arp (step 15c).
        let playing = if self.synth_on { self.kits } else { self.kit };
        if let Some(k) = self.kit_to.take().filter(|&k| k != playing) {
            if self.track_kits.set(self.app.track(), k) {
                self.out
                    .show(ToUi::TrackKits(Box::new(self.track_kits.clone())));
            }
            if k == self.kits {
                self.synth_on = true;
            } else {
                self.synth_on = false;
                self.kit = k;
            }
            self.app
                .set_pad_layout(self.synth_on.then(|| self.synth.pad_layout()));
            self.out.show(ToUi::Kit(k));
        }
        // As main.rs: the synth chosen for the pads plays on its own while
        // the track plays something else, through the track while it plays
        // the synth; a pad still held on it ends its note as the pads leave
        // it, and its let-go is taken quietly.
        let preview_now = self.app.pads_chose_synth() && !self.synth_on;
        if preview_now != self.preview_on {
            if !preview_now {
                for pad in (0..16).filter(|&p| self.preview_held[p]) {
                    self.synth.note_off(pad, 0);
                }
            }
            self.preview_on = preview_now;
        }
        // A kit chosen for the pads (sampler step 15), as main.rs: on its
        // own while the selected track doesn't play it itself. The pads
        // held on a kit they leave let go there; their let-go is taken
        // quietly.
        let host = self.mix.instruments.pads_play_at().is_some();
        let t = self.app.track();
        let kit_now = self.app.pads_kit().filter(|&k| {
            let through = !self.mix.instruments.plays(t);
            !preview_now && !host && !(through && self.track_kits.kit_of(t) == Some(k))
        });
        if kit_now != self.kit_preview {
            for held in self.kit_held.iter().flatten() {
                if Some(held.0) != kit_now {
                    if let Some(p) = self.sounds.as_mut() {
                        p.release_kit_at(held.0, held.1, 0);
                    }
                }
            }
            self.kit_preview = kit_now;
            // The Sample page follows a hit there (sampler step 15d).
            self.out.show(ToUi::PadsKit(kit_now));
        }
        // A bank's own kit from another of its banks (step 15e), as
        // main.rs: the screen edits the pads of that bank.
        let source_now = Some(self.app.kit_page()).filter(|&p| p != self.app.pad_page());
        if source_now != self.kit_source {
            self.kit_source = source_now;
            self.out.show(ToUi::KitSource(source_now));
        }
        let layer_kits = self.app.pads_layer_kits();
        if self.layer_kits != Some(layer_kits) {
            self.layer_kits = Some(layer_kits);
            self.out.show(ToUi::PadsLayerKits(layer_kits));
        }
        // The pads' arp's notes end where they played as the pads move on
        // (sampler step 15c), as main.rs.
        let now = self.pads_preview();
        if now != self.arp_preview {
            let (synth, own) = (&mut *self.synth, &mut self.mix.instruments);
            let (sounds, played) = (&mut self.sounds, &mut self.arp_played);
            let time = &mut self.time;
            self.pads_arp.leave(&mut |to, n, rec| {
                arp_note(to, n, synth, own, sounds, played);
                crate::rec_pads_arp(to, n, rec, time);
            });
            self.arp_preview = now;
        }
    }

    /// The notes the pads' arp has sounding now (sampler step 15c).
    pub fn pads_arp_sounding(&self) -> u32 {
        self.pads_arp.sounding()
    }

    /// Everything the control side sent the screen, taken as the screen
    /// thread takes it.
    fn feed_screen(&mut self) {
        while let Ok(m) = self.to_screen.try_recv() {
            match &m {
                ToUi::Line(l) | ToUi::Midi(l) => self.lines.push(l.clone()),
                ToUi::Quit => self.quit = true,
                _ => {}
            }
            self.screen.apply(m);
        }
        assert_eq!(self.out.dropped, 0, "the screen's queue overflowed");
    }

    // ------------------------------------------------------------- checks

    /// The hint line at the foot of the screen (where a control says in
    /// place why it can't work now).
    pub fn hint(&self) -> String {
        self.screen
            .ui
            .get::<mpfree_ui::widgets::Label>("hint")
            .map_or(String::new(), |l| l.text.clone())
    }
}

/// A note of the pads' arp (sampler step 15c) where the pads play on
/// their own, as main.rs's `play_pads_arp` plays it with what the session
/// has: the synth by note, the host's pads player, the sounding kit's pad;
/// each note-on is kept in `played`.
fn arp_note(
    to: crate::PadsPreview,
    n: crate::ArpNote,
    synth: &mut crate::synth::Synth,
    own: &mut crate::instruments::Instruments,
    sounds: &mut Option<crate::sampler::Player>,
    played: &mut Vec<(crate::PadsPreview, u8, u8)>,
) {
    use crate::{ArpNote, PadsPreview};
    let pads = crate::instruments::THE_PADS;
    match (to, n) {
        (
            PadsPreview::Synth,
            ArpNote::On {
                note,
                velocity,
                offset,
            },
        ) => {
            synth.note_on_note(note, velocity, offset);
        }
        (PadsPreview::Synth, ArpNote::Off { note, offset }) => synth.note_off_note(note, offset),
        (
            PadsPreview::Host,
            ArpNote::On {
                note,
                velocity,
                offset,
            },
        ) => {
            let none = mpfree_arp::scale::Shift::NONE;
            own.pad_on_shifted(pads, usize::from(note), velocity, offset, &none);
        }
        (PadsPreview::Host, ArpNote::Off { note, offset }) => {
            own.pad_off(pads, usize::from(note), offset);
        }
        (
            PadsPreview::Kit(k),
            ArpNote::On {
                note,
                velocity,
                offset,
            },
        ) => {
            if let Some(p) = sounds.as_mut() {
                p.hit_kit_at(usize::from(k), usize::from(note), velocity, offset);
            }
        }
        (PadsPreview::Kit(k), ArpNote::Off { note, offset }) => {
            if let Some(p) = sounds.as_mut() {
                p.release_kit_at(usize::from(k), usize::from(note), offset);
            }
        }
    }
    if let ArpNote::On { note, velocity, .. } = n {
        played.push((to, note, velocity));
    }
}
