//! The time engine's model as text: the `clips` part of a saved project
//! (`parts/clips.txt` in the project folder, docs/dev/design/browser.md).
//!
//! One record a line, a word saying what it is first, then numbers, and
//! a name (when there is one) as the rest of the line. A track's clips,
//! a scene's values and a song clip's body follow the line that opens
//! them; `end` closes a clip. Lines this build doesn't know are skipped,
//! so a newer build's file still opens.
//!
//! ```text
//! mpfree-clips 2
//! perform
//! launch bars 2
//! nexttrack 3
//! nextclip 5
//! track Drums
//! dest 0
//! swing 240 58
//! solo
//! notefx 0 1 on chord shape=m7 voicing=close inv=0 below=- vel=90 strum=8 scale=-
//! notefx 1 2 off echo time=480t repeats=3 fb=70 pitch=0
//! notearp 1
//! transpose 5 key
//! follows
//! clip 0 7680 Beat 1
//! id 3
//! speed 1 1
//! launch ticks 960
//! legato
//! once
//! program 4 bank 2
//! direction pingpong
//! holds notes
//! step 1/8T
//! scale D 0 2 3 5 7 9 10
//! madefor mpfree.poly Poly
//! madename 3 Cutoff
//! touch 0:10 50:40
//! note 0 240 36 100 100 - 1 0 2
//! note 240 240 38 90 100 - 4 0 0 ramp:-40 slide
//! note 480 240 38 90 100 - 1 0 0 off tie
//! lock 480 36 pad36.4 0.25
//! lane t:mix.0 -60 6 0 n
//! point 0 0.5 r
//! original 7680 3
//! original note 0 240 36 100 100 - 1 0 2
//! original lock 480 36 pad36.4 0.25
//! original lane t:mix.0 -60 6 0 n
//! original point 0 0.5 r
//! end
//! scene 0 Verse
//! mutes 5
//! value t1.mix.0 -3
//! program 1 12 bank 0
//! songclip 3840 Beat (own)
//! id 4
//! note 0 240 36 100 100 - 1 0 2
//! end
//! place 0 0 7680 0 clip 3
//! place 0 7680 3840 0 clip 4
//! marker 0 Intro
//! tempo 0 92
//! tempo 15360 140 ramp
//! tempo 19200 100
//! morph 0 0 1
//! list 0 2
//! list 1 4
//! listloop
//! ```
//!
//! A clip's `id` line, first in its body, is its lasting id
//! ([`crate::ClipId`], the Arrange refactor's 1.1), and `nextclip` the
//! id the project gives next; a clip without one has none yet (an older
//! build's file), and the host gives it one as the project opens
//! ([`Project::give_clip_ids`]).
//!
//! Song blocks name their clip by its id (the Arrange refactor's 1.3):
//! `place <track> <start> <length> <offset> clip <id>`, wherever the
//! clip lives. The song's own clips ([`crate::SongClips`]) come before
//! the blocks, each once as `songclip <length> <name>` with its body
//! (its `id` line first) and `end`. That is `mpfree-clips 2`, which an
//! older build doesn't open (decision 7). An `mpfree-clips 1` part, from
//! before, still opens: its blocks named a row of their track
//! (`... slot <row>`) or carried a clip of their own (`... own <length>
//! <name>` and a body), so as it opens its clips get ids in track and
//! row order, each `slot` block names its cell's clip (none for an empty
//! cell: it plays nothing, as it did), and each `own` block's clip
//! becomes a song clip with an id of its own, in order.
//!
//! A track's `audio` line makes it an audio track (the audio tracks
//! rethink, phase 1, [`TrackKind::Audio`]): its recordings and regions
//! are in the audio tracks part, found by the track's `id`, and it holds
//! no clip or song block. A part with one starts `mpfree-clips 3`
//! ([`FORMAT_3`]), which an older build doesn't open, since it would
//! skip the line and open the track as an empty note track; a part with
//! none is still `mpfree-clips 2`.
//!
//! An audio track's clip (phase 2, [`crate::audio`]) has an `audioclip`
//! line (the tempo it was made at, its gain and its last frame) and a
//! `region` line a region: start and end ticks, the recording's lasting
//! id (32 hex digits), its first frame, gain, fade in, fade out, `into`
//! and `left`, then where between frames it starts when not on one. A
//! project with one needs `audio-clips` (the app's project gate), so a
//! build from before refuses it before reading this part. A region that
//! follows the tempo (phase 5) ends its line with `follow=repitch` or
//! `follow=stretch`, `keep=pitch`, and `bpm=` when it has a tempo of its
//! own, each only when not the default; the project then needs
//! `audio-tempo`, so a build from before phase 5 refuses it instead of
//! playing the clip at its recorded rate and dropping the words. A region
//! slipped (phase 6.1) ends with `slip=`, the total in its recording's
//! frames; its `src` has the slip, so it needs no needs word. One played
//! backwards ends with `reverse` (its frames are its recording reversed),
//! and the project then needs `audio-reverse`.
//!
//! A loop cell on an audio track (phase 4, step 4b) has a `loopclip` line
//! instead: the loop's lasting id, 32 hex digits, not 0. Its audio and
//! layers are in the looper's part. A project with one needs
//! `audio-loops` (the app's project gate), so a build from before phase 4
//! refuses it instead of opening the cell as an empty clip.
//!
//! A Loop track's `loops` line, and its cells' `loop` lines, from before
//! loops played on audio tracks (phase 4e.5), are refused with
//! [`LOOP_TRACKS`]: old projects aren't converted.
//!
//! A marker's `section <passes>[ scene <row> pass <ticks>[ changed]]`
//! line, right after its `marker` line, is what the marker says when the
//! song list is linked to the song (the Arrange refactor's phase 4b,
//! [`crate::arrange::FromScene`]): how many passes its section plays,
//! the scene it was made from with how long a pass of it was then, and
//! whether it has been changed in the song since; a plain marker (one
//! pass, no scene) has none. A linked
//! list is a `listlinked` line, with no `list` steps. A part with either
//! starts `mpfree-clips 4` ([`FORMAT_4`]), which an older build doesn't
//! open, since it would skip them and show the list as empty; a part
//! with neither is still 2 or 3.
//!
//! A `tempo` line is a song's tempo point (tempo ramps): its tick, its
//! tempo, and `ramp` when it glides to the next point. An older build
//! skips them and plays the project's tempo.
//!
//! A note's words after its pressure are the step's own settings, written
//! only when set (sequencer S6): `off` (the step is off), `ramp:<n>` (its
//! ratchet's velocity ramp), `tie` or `slide` ([`crate::Join`]), and
//! `group:<n>`, its trigger group in a clip of notes ([`crate::groups`]),
//! and `heard` when it plays as heard ([`crate::Note::heard`]: what a live
//! tool played, which skips the track's arp). An older build reads the
//! note and skips them. A clip whose trigger has
//! two chances, conditions or on states, or a clip of pad hits with a
//! group, is refused (`ModelError::BadGroup`, from the clip's check).
//!
//! A clip's `direction` line is its play direction (sequencer S6:
//! `reverse`, `pingpong` or `random`; none for forward); an older build
//! skips it, and a word it doesn't know, and plays the clip forward.
//!
//! A clip's `step` line is the step size its step grid shows (step
//! sequencer refactor D1: `1/4`, `1/8`, `1/8T`, `1/16T` or `1/32`; none
//! for 1/16). It changes only what the Steps show, so an older build
//! skips it, and this one a size it doesn't know, and shows 1/16 steps;
//! the notes play the same either way.
//!
//! A clip's `scale` line is the scale the Notes view lights (piano roll
//! plan 2B.1): its root's name (`C` to `B`, with sharps), then the notes
//! going up as semitones above it, rising from 0 to at most 11, and `/`
//! and the notes coming down the same way when they differ (`scale D 0 2
//! 3 5 7 9 10`, `mpfree_scale::scale_text`); none for Off, and none on a
//! clip of pad hits, which takes no scale. It changes no note and
//! nothing that plays, so an older build skips it, and this one reads a
//! root it doesn't name (a newer build's word, a flat) as Off, as it
//! does a step size it doesn't know, and a line on a clip of pad hits.
//! A line with no words, or a root this build names with notes that
//! aren't written that way (none, past 11, falling, a degree such as
//! `b3`), refuses the part, as a value out of range does.
//!
//! A clip's `holds notes` line says its notes are MIDI notes, each
//! number a pitch (the instrument redesign's step 5c, [`crate::Holds`]);
//! a clip without it holds pad hits, as every clip saved before did. An
//! older build skips it, and a word it doesn't know, and plays the notes
//! as pads.
//!
//! A clip's `madefor <node> <name>` line, and a `madename <id> <name>`
//! line for each control, say what instrument its instrument locks were
//! made for (step sequencer refactor F1, [`crate::inst`]): written only
//! while it has some. An older build skips them and plays its locks; this
//! one plays them only on that kind of instrument.
//!
//! A mutated clip's `original` lines (sequencer S6, [`crate::mutate`])
//! are the clip as it was before its first Mutate, which Restore puts
//! back: `original <length> <variation>` first, then its notes, locks,
//! lanes and points, each line as the clip's own with `original` before
//! it (their pressure is the clip's). An older build skips them all and
//! keeps the variation playing; a broken original refuses the part.
//!
//! A scene's `program <track> <program>[ bank <bank>]` lines are the
//! program changes it sends as it starts (sequencer S5), one a track, in
//! order of track; an older build skips them.
//!
//! A scene's `keep <tracks>` line (the Arrange refactor's phase 5.2,
//! [`crate::Scene::keep`]) is the tracks, a bit each as `mutes`, whose
//! empty cell keeps playing when it starts; none written, every empty
//! cell stops there, as before. A build from before would skip it and
//! stop them, so a project with one says it needs `scene-keep` (the
//! app's project gate) and such a build refuses it first.
//!
//! A scene's `bpm <tempo>` line (the Arrange refactor's 5.2b,
//! [`crate::Scene::tempo`]) is the tempo it sets on its line, to 0.1 BPM,
//! after its `keep` line; none written, it leaves the tempo as it is. (Not
//! `tempo`, which is the song's tempo point after the scenes.) A build
//! from before would skip it and play on at the tempo before, so a project
//! with one needs `scene-tempo`.
//!
//! A scene's `chord <length> <root> <quality> <source>` lines are its
//! row's Harmony line (composing tools S2.5), one span each from the
//! row's start: the root a pitch class (0 is C), the quality a chord's
//! word (`maj`, `m`, `7`, `m7`, `maj7`, `m7b5`, `dim`, `dim7`, `sus4`,
//! `m6`, `6`, `5`) and the source `heard`, `suggested` or `set`; a span
//! with no clear chord is `chord <length> none <source>`. An older build
//! skips them, and a newer word after them is skipped.
//!
//! Reading is careful: every number is checked, every clip and the whole
//! project go through [`Project::check`]-level checks, and a part that
//! doesn't hold together is refused whole (the engine keeps what it had).
//! Floats are written so they read back the same (Rust's shortest form).

use std::fmt::Write as _;
use std::str::FromStr;

use mpfree_context::chord::{Chord, ChordAnswer, ChordSpan, ChordTimeline, Heard, Quality};
use mpfree_moves::{By, Kind, Map, Moves, Point, Steps, Target};
use mpfree_notefx::{Slot, MAX_FX};
use mpfree_param::{ParamAddr, RelAddr};
use mpfree_transport::time::{Swing, Tick};

use crate::arrange::{FromScene, Marker, MorphRows, Placement, TempoPoint};
use crate::scenes::{
    Follow, FollowAction, ListStep, Scene, MAX_LIST_STEPS, MAX_ROW_CHORDS, SCENES,
};
use crate::{
    Clip, ClipId, Cond, Join, LaunchGrid, Lock, Note, Original, Project, Quantise, Speed, Touch,
    TouchPoint, Track, TrackKind, MAX_CLIP_TICKS, MAX_TRACKS, ROWS,
};

/// The first line.
pub const FORMAT: &str = "mpfree-clips 2";
/// The first line of a part with an audio track (the audio tracks
/// rethink, phase 1): an older build would skip the track's `audio` line
/// and open it as an empty note track, so it must not open the part. A
/// part with no audio track is still [`FORMAT`].
pub const FORMAT_3: &str = "mpfree-clips 3";
/// The first line of a part with a linked song list or a marker with its
/// section's passes or scene (the Arrange refactor's phase 4b): an older
/// build would skip their lines and show the list empty, so it must not
/// open the part. A part with an audio track is 4 then too (a build that
/// opens 4 opens 3).
pub const FORMAT_4: &str = "mpfree-clips 4";
/// The first line of a part saved before song blocks named their clip by
/// its id (Arrange 1.3), which still opens.
pub const FORMAT_1: &str = "mpfree-clips 1";
/// What [`from_text`] says of a part with a Loop track (a `loops` line,
/// or a cell's `loop` line): loops play on audio tracks now (the audio
/// tracks rethink's phase 4e.5), and an old project isn't converted.
pub const LOOP_TRACKS: &str = "a Loop track, from before loops played on audio tracks";
/// Pressure points a `touch` line holds (more go on more lines).
const TOUCH_PER_LINE: usize = 64;

/// The project as text.
pub fn to_text(p: &Project) -> String {
    let mut s = String::with_capacity(4096);
    let a = &p.arrangement;
    s.push_str(if a.uses_sections() {
        FORMAT_4
    } else if p.tracks.iter().any(Track::is_audio) {
        FORMAT_3
    } else {
        FORMAT
    });
    s.push('\n');
    if p.perform {
        s.push_str("perform\n");
    }
    if p.record_open {
        s.push_str("recordopen\n");
    }
    if p.launch != LaunchGrid::default() {
        let _ = writeln!(s, "launch {}", launch_text(p.launch));
    }
    if p.next_track != 0 {
        let _ = writeln!(s, "nexttrack {}", p.next_track);
    }
    if p.next_clip != 0 {
        let _ = writeln!(s, "nextclip {}", p.next_clip);
    }
    for st in p.styles.iter().take(crate::MAX_STYLES) {
        let _ = writeln!(s, "style {}", one_line(st));
    }
    for t in &p.tracks {
        let _ = writeln!(s, "track {}", one_line(&t.name));
        if t.id.is_given() {
            let _ = writeln!(s, "id {}", t.id.0);
        }
        let _ = writeln!(s, "dest {}", t.dest);
        if let Some(sw) = t.swing {
            let _ = writeln!(s, "swing {} {}", sw.grid, sw.amount);
        }
        let _ = writeln!(s, "mute {}", u8::from(t.mute));
        if t.solo {
            let _ = writeln!(s, "solo");
        }
        let _ = writeln!(s, "arp {}", u8::from(t.through_arp));
        let _ = writeln!(s, "rectouch {}", u8::from(t.record_touch));
        if let Some(grid) = t.record_quantise {
            let _ = writeln!(s, "recquant {grid}");
        }
        // The track's MIDI effects, each in its place with its id, then
        // the arp's place.
        for (place, slot) in t.note_fx.slots.iter().enumerate() {
            if let Some(slot) = slot {
                let id = t.note_fx.ids[place];
                let _ = writeln!(s, "notefx {place} {id} {}", slot.to_words());
            }
        }
        if !t.note_fx.is_empty() || t.note_fx.arp_at != 0 {
            let _ = writeln!(s, "notearp {}", t.note_fx.arp_at);
        }
        if t.is_audio() {
            s.push_str("audio\n");
        }
        if !t.transpose.is_none() {
            let key = if t.transpose.in_key { " key" } else { "" };
            let _ = writeln!(s, "transpose {}{key}", t.transpose.by);
        }
        if t.follows {
            let _ = writeln!(s, "follows");
        }
        // Its pad mutes and solos (step 10), by Akai's pad names: written
        // only when it has any, and skipped by builds before them.
        for (word, pads) in [("padmutes", t.pad_mutes), ("padsolos", t.pad_solos)] {
            if pads != 0 {
                let _ = writeln!(s, "{word}{}", pad_names(pads));
            }
        }
        for (row, c) in t.slots.iter() {
            let _ = writeln!(s, "clip {row} {} {}", c.length, one_line(&c.name));
            clip_body(&mut s, c);
        }
    }
    for (row, sc) in p.scenes.iter().enumerate() {
        let _ = writeln!(s, "scene {row} {}", one_line(&sc.name));
        if let Some(m) = sc.mutes {
            let _ = writeln!(s, "mutes {m}");
        }
        if sc.keep != 0 {
            let _ = writeln!(s, "keep {}", sc.keep);
        }
        if let Some(t) = sc.tempo {
            let _ = writeln!(s, "bpm {}.{}", t / 10, t % 10);
        }
        if let Some(f) = sc.follow {
            let _ = writeln!(s, "follow {}", follow_text(f));
        }
        for (a, v) in &sc.values {
            let _ = writeln!(s, "value {a} {v}");
        }
        for tp in &sc.programs {
            let _ = writeln!(s, "program {} {}", tp.track, program_text(tp.program));
        }
        for c in sc.chords.spans() {
            let _ = match c.answer {
                ChordAnswer::Chord(ch) => writeln!(
                    s,
                    "chord {} {} {} {}",
                    c.len,
                    ch.root,
                    ch.quality.token(),
                    c.heard.token()
                ),
                ChordAnswer::NoClearChord => {
                    writeln!(s, "chord {} none {}", c.len, c.heard.token())
                }
            };
        }
    }
    for c in a.clips.iter() {
        let _ = writeln!(s, "songclip {} {}", c.length, one_line(&c.name));
        clip_body(&mut s, c);
    }
    for pl in &a.placements {
        let _ = writeln!(
            s,
            "place {} {} {} {} clip {}",
            pl.track, pl.start, pl.length, pl.offset, pl.clip.0
        );
    }
    for m in &a.markers {
        let _ = writeln!(s, "marker {} {}", m.at, one_line(&m.name));
        if !m.is_plain() {
            let _ = write!(s, "section {}", m.passes);
            if let Some(from) = m.scene {
                let _ = write!(s, " scene {} pass {}", from.row, from.pass);
                if from.changed {
                    s.push_str(" changed");
                }
            }
            s.push('\n');
        }
    }
    for t in &a.tempo {
        let ramp = if t.ramp { " ramp" } else { "" };
        let _ = writeln!(s, "tempo {} {}{ramp}", t.at, t.bpm);
    }
    for m in &a.morphs {
        let _ = writeln!(s, "morph {} {} {}", m.at, m.a, m.b);
    }
    for step in &a.list.steps {
        let _ = writeln!(s, "list {} {}", step.row, step.times);
    }
    if a.list.looped {
        s.push_str("listloop\n");
    }
    if a.list.linked {
        s.push_str("listlinked\n");
    }
    if !a.lanes.is_empty() {
        s.push_str("songlanes\n");
        lanes_text(&mut s, "", &a.lanes);
        s.push_str("end\n");
    }
    s
}

fn clip_body(s: &mut String, c: &Clip) {
    if c.id.is_given() {
        let _ = writeln!(s, "id {}", c.id.0);
    }
    if c.speed != Speed::NORMAL {
        let _ = writeln!(s, "speed {} {}", c.speed.num, c.speed.den);
    }
    if let Some(sw) = c.swing {
        let _ = writeln!(s, "swing {} {}", sw.grid, sw.amount);
    }
    if let Some(q) = c.quantise {
        let _ = writeln!(s, "quant {} {}", q.grid, q.strength);
    }
    if let Some(f) = c.follow {
        let _ = writeln!(s, "follow {}", follow_text(f));
    }
    if let Some(g) = c.launch {
        let _ = writeln!(s, "launch {}", launch_text(g));
    }
    if c.legato {
        s.push_str("legato\n");
    }
    if c.once {
        s.push_str("once\n");
    }
    if let Some(p) = c.program {
        let _ = writeln!(s, "program {}", program_text(p));
    }
    if c.direction != crate::Direction::Forward {
        let _ = writeln!(s, "direction {}", c.direction.word());
    }
    if c.holds != crate::Holds::Hits {
        let _ = writeln!(s, "holds {}", c.holds.word());
    }
    if c.step != crate::steps::DEFAULT_SIZE {
        if let Some(name) = crate::steps::size_name(c.step) {
            let _ = writeln!(s, "step {name}");
        }
    }
    if let Some(a) = &c.audio {
        let _ = writeln!(s, "audioclip {} {} {}", a.bpm, a.gain, a.last_frame);
        for r in &a.regions {
            let _ = write!(
                s,
                "region {} {} {:032x} {} {} {} {} {} {}",
                r.start, r.end, r.rec.0, r.src, r.gain, r.fade_in, r.fade_out, r.into, r.left
            );
            // Where between frames it starts, when not on a frame.
            if r.phase != 0.0 {
                let _ = write!(s, " {}", r.phase);
            }
            // How it follows the tempo (phase 5), when it does.
            if r.follow != crate::FollowTempo::Off {
                let _ = write!(s, " follow={}", r.follow.word());
            }
            if r.keep_pitch {
                s.push_str(" keep=pitch");
            }
            if r.bpm != 0.0 {
                let _ = write!(s, " bpm={}", r.bpm);
            }
            // How far its audio was slipped (phase 6.1), when it was: its
            // `src` has it, so a build from before plays it right.
            if r.slip != 0.0 {
                let _ = write!(s, " slip={}", r.slip);
            }
            // Played backwards (phase 6.1): its frames are its recording
            // reversed, so the project needs `audio-reverse`.
            if r.reverse {
                s.push_str(" reverse");
            }
            s.push('\n');
        }
    }
    // A scale no scale could be, or one on a clip of pad hits, is not
    // written, as a step size with no name isn't.
    if let Some(k) = c.scale.filter(|&k| crate::scale_ok(k) && c.takes_scale()) {
        let _ = writeln!(s, "scale {}", scale_text(k));
    }
    // A loop cell on an audio track (phase 4): the loop it plays.
    if let Some(l) = &c.loop_clip {
        let _ = writeln!(s, "loopclip {:032x}", l.id.0);
    }
    // What its instrument locks were made for (refactor F1). A node id is
    // one word; one that isn't is not written, and its locks play.
    if let Some(m) = c.made_for.as_ref().filter(|m| is_word(&m.node)) {
        let _ = writeln!(s, "madefor {} {}", m.node, m.name);
        for (id, name) in &m.params {
            let _ = writeln!(s, "madename {id} {name}");
        }
    }
    // Pressure first: the notes name runs of it. Only what the notes and
    // the original's notes name is written, each run renumbered (B4a):
    // values a note took out no longer names stay out of the file.
    let originals = c.original.iter().flat_map(|o| &o.notes);
    let keep = crate::TouchKeep::of(
        c.touch.len(),
        c.notes.iter().chain(originals).map(|n| n.touch),
    );
    let kept: Vec<TouchPoint> = keep.kept_of(&c.touch).collect();
    for chunk in kept.chunks(TOUCH_PER_LINE) {
        s.push_str("touch");
        for p in chunk {
            let _ = write!(s, " {}:{}", p.at, p.value);
        }
        s.push('\n');
    }
    notes_text(s, "", &c.notes, &keep);
    locks_text(s, "", &c.locks);
    lanes_text(s, "", &c.moves);
    // What Restore puts back (S6's mutate): after everything else, each
    // line marked, so an older build skips them all.
    if let Some(o) = &c.original {
        let _ = writeln!(s, "original {} {}", o.length, o.variation);
        notes_text(s, "original ", &o.notes, &keep);
        locks_text(s, "original ", &o.locks);
        lanes_text(s, "original ", &o.moves);
    }
    s.push_str("end\n");
}

/// A clip's notes, a line each, every line starting with `prefix`, each
/// pressure run as `keep` renumbers it.
fn notes_text(s: &mut String, prefix: &str, notes: &[Note], keep: &crate::TouchKeep) {
    for n in notes {
        let touch = keep.run(n.touch);
        let _ = write!(
            s,
            "{prefix}note {} {} {} {} {} {} {} {} {}",
            n.tick,
            n.len,
            n.note,
            n.velocity,
            n.chance,
            cond_text(n.cond),
            n.ratchet,
            touch.first,
            touch.len
        );
        if !n.on {
            s.push_str(" off");
        }
        if n.ramp != 0 {
            let _ = write!(s, " ramp:{}", n.ramp);
        }
        if n.join != Join::Attack {
            let _ = write!(s, " {}", n.join.word());
        }
        if n.group != 0 {
            let _ = write!(s, " group:{}", n.group);
        }
        if n.heard {
            s.push_str(" heard");
        }
        s.push('\n');
    }
}

/// A clip's locks, a line each, every line starting with `prefix`.
fn locks_text(s: &mut String, prefix: &str, locks: &[Lock]) {
    for l in locks {
        let sound = l.sound.map_or("-".to_string(), |x| x.to_string());
        let _ = writeln!(s, "{prefix}lock {} {sound} {} {}", l.tick, l.addr, l.value);
    }
}

/// Lanes and their points, every line starting with `prefix`.
fn lanes_text(s: &mut String, prefix: &str, moves: &Moves) {
    for lane in moves.lanes() {
        let target = match lane.target {
            Target::Track(r) => format!("t:{r}"),
            Target::Fixed(a) => format!("f:{a}"),
        };
        let steps = match lane.map.steps {
            Steps::None => "n",
            Steps::Whole => "w",
            Steps::Toggle => "t",
        };
        // Continue's (composing tools S3): on or off, and the knob it was
        // written against. An older build reads the lane as yours.
        let by = match lane.by {
            By::Hand => String::new(),
            By::Continue { on, base } => format!(" c {} {base}", u8::from(on)),
        };
        let _ = writeln!(
            s,
            "{prefix}lane {target} {} {} {} {steps}{by}",
            lane.map.min,
            lane.map.max,
            u8::from(lane.map.log)
        );
        for p in &lane.points {
            let kind = match p.kind {
                Kind::Ramp => "r",
                Kind::Step => "s",
                Kind::End => "e",
            };
            let _ = writeln!(s, "{prefix}point {} {} {kind}", p.tick, p.u);
        }
    }
}

fn cond_text(c: Cond) -> String {
    match c {
        Cond::Always => "-".to_string(),
        c => c.to_string(),
    }
}

fn parse_cond(w: &str) -> Option<Cond> {
    Some(match w {
        "-" => Cond::Always,
        "FILL" => Cond::Fill,
        "!FILL" => Cond::NotFill,
        "PRE" => Cond::Pre,
        "!PRE" => Cond::NotPre,
        "NEI" => Cond::Nei,
        "!NEI" => Cond::NotNei,
        "1ST" => Cond::First,
        "!1ST" => Cond::NotFirst,
        _ => {
            let (a, b) = w.split_once(':')?;
            let c = Cond::Every {
                a: a.parse().ok()?,
                b: b.parse().ok()?,
            };
            return c.ok().then_some(c);
        }
    })
}

const ACTIONS: [(FollowAction, &str); 9] = [
    (FollowAction::Stay, "stay"),
    (FollowAction::Again, "again"),
    (FollowAction::Next, "next"),
    (FollowAction::Previous, "previous"),
    (FollowAction::First, "first"),
    (FollowAction::Last, "last"),
    (FollowAction::Any, "any"),
    (FollowAction::Other, "other"),
    (FollowAction::Stop, "stop"),
];

fn action_text(a: FollowAction) -> &'static str {
    ACTIONS.iter().find(|x| x.0 == a).map_or("stay", |x| x.1)
}

fn parse_action(w: &str) -> Option<FollowAction> {
    ACTIONS.iter().find(|x| x.1 == w).map(|x| x.0)
}

/// A launch quantise as a line's words: `now`, `ticks 240`, `bars 2`.
fn launch_text(g: LaunchGrid) -> String {
    match g {
        LaunchGrid::Now => "now".to_string(),
        LaunchGrid::Ticks(t) => format!("ticks {t}"),
        LaunchGrid::Bars(n) => format!("bars {n}"),
        // Never a setting (`LaunchGrid::ok` refuses it): written as at
        // once, should one ever reach here.
        LaunchGrid::At(_) => "now".to_string(),
    }
}

fn launch<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<LaunchGrid> {
    let g = match w.next()? {
        "now" => LaunchGrid::Now,
        "ticks" => LaunchGrid::Ticks(num(w.next())?),
        "bars" => LaunchGrid::Bars(num(w.next())?),
        _ => return None,
    };
    g.ok().then_some(g)
}

/// `program 4`, or `program 4 bank 2`: the rest of a clip's `program`
/// line (after the track on a scene's), in range
/// ([`crate::ClipProgram::ok`]).
fn program<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<crate::ClipProgram> {
    let program = num(w.next())?;
    let bank = match w.next() {
        None => None,
        Some("bank") => Some(num(w.next())?),
        Some(_) => return None,
    };
    let p = crate::ClipProgram { program, bank };
    p.ok().then_some(p)
}

/// The words after `chord`: a span of the row's Harmony line, from tick 0
/// (the reader places it after the one before). Its length is 1 to
/// [`MAX_CLIP_TICKS`].
fn chord_span<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<ChordSpan> {
    let len: Tick = num(w.next())?;
    if !(1..=MAX_CLIP_TICKS).contains(&len) {
        return None;
    }
    let answer = match w.next()? {
        "none" => ChordAnswer::NoClearChord,
        root => {
            let root: u8 = root.parse().ok().filter(|r| *r < 12)?;
            let quality = Quality::from_token(w.next()?)?;
            ChordAnswer::Chord(Chord::new(root, quality))
        }
    };
    let heard = Heard::from_token(w.next()?)?;
    Some(ChordSpan::new(0, len, answer, heard))
}

/// The words after `program` (and a scene's track): `4`, or `4 bank 2`.
fn program_text(p: crate::ClipProgram) -> String {
    match p.bank {
        Some(b) => format!("{} bank {b}", p.program),
        None => p.program.to_string(),
    }
}

/// A clip's scale as its line's words: `D 0 2 3 5 7 9 10`, or with the
/// notes coming down after a `/` when they differ.
fn scale_text(k: crate::Scale) -> String {
    let root = mpfree_scale::NOTE_NAMES[usize::from(k.root % 12)];
    format!("{root} {}", mpfree_scale::scale_text(k.mask, k.down))
}

/// A `scale` line's notes after its root, read only as [`scale_text`]
/// writes them: semitones above the root, each once, rising from 0 to at
/// most 11, and after one `/` the notes coming down the same way. None
/// for anything else: no notes, a first note not 0, a note past 11, out
/// of order or twice, a number written another way (`03`, `+3`), a
/// degree (`b3`), a `/` with no notes on a side, or two of them.
fn scale_steps<'a>(root: u8, words: impl Iterator<Item = &'a str>) -> Option<crate::Scale> {
    let mut masks = [0u16; 2];
    let mut side = 0;
    let mut last: Option<u8> = None;
    for word in words {
        if word == "/" {
            if side == 1 || last.is_none() {
                return None;
            }
            side = 1;
            last = None;
            continue;
        }
        let n: u8 = word.parse().ok().filter(|n: &u8| n.to_string() == word)?;
        let next = match last {
            None => n == 0,
            Some(l) => n > l && n < 12,
        };
        if !next {
            return None;
        }
        masks[side] |= 1 << n;
        last = Some(n);
    }
    // No notes after the root or the `/`.
    last?;
    let down = if side == 1 { masks[1] } else { masks[0] };
    let k = crate::Scale::with_down(root, masks[0], down);
    crate::scale_ok(k).then_some(k)
}

fn follow_text(f: Follow) -> String {
    format!(
        "{} {} {} {}",
        f.bars,
        action_text(f.action),
        action_text(f.other),
        f.chance
    )
}

/// One line of text: line breaks become spaces.
fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

/// Where the lines being read go.
enum At {
    /// Before any track, or after a scene's or a placement's lines.
    Top,
    /// The last track's settings and clips.
    Track,
    /// A clip's body: into the last track's slot, or a placement's own.
    Clip(Box<Clip>, ClipHome),
    Scene,
    /// The song's own lanes, until `end`.
    SongLanes(Moves),
}

enum ClipHome {
    Slot(usize),
    /// The song's own clips.
    Song,
    /// An `mpfree-clips 1` block's own clip: the block waiting for it.
    Own(usize, Tick, Tick, Tick),
}

/// An `mpfree-clips 1` part's blocks, by their place in the song's list,
/// to name their clips once every clip is read.
#[derive(Default)]
struct OldBlocks {
    /// A block of row `.1` of its track.
    rows: Vec<(usize, usize)>,
    /// A block with a clip of its own.
    own: Vec<(usize, Clip)>,
}

/// The lanes being read: the lane open now.
struct LaneAt {
    target: Target,
    map: Map,
    points: Vec<Point>,
    by: By,
}

/// Reads a project from text [`to_text`] made (or a newer build's).
pub fn from_text(text: &str) -> Result<Project, String> {
    let mut lines = text.lines().enumerate();
    match lines.next() {
        Some((_, l)) if [FORMAT, FORMAT_1, FORMAT_3, FORMAT_4].contains(&l.trim()) => {}
        _ => return Err(format!("not an {FORMAT} part")),
    }
    let mut p = Project::new();
    let mut old = OldBlocks::default();
    let mut at = At::Top;
    let mut lane: Option<LaneAt> = None;
    // The lane open in a clip's original.
    let mut orig_lane: Option<LaneAt> = None;
    // The line before was a marker's: its `section` line may follow.
    let mut marked = false;
    for (i, raw) in lines {
        let line = raw.trim_end();
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let after_marker = std::mem::take(&mut marked);
        let bad = |what: &str| format!("line {}: {what}: {line}", i + 1);
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let mut w = rest.split_whitespace();
        // Lane points belong to the lane open now, in a clip or the song.
        if word == "point" {
            let l = lane.as_mut().ok_or_else(|| bad("a point outside a lane"))?;
            point(l, &mut w).map_err(bad)?;
            continue;
        }
        // A clip's original (S6's mutate) closes its last lane at the
        // clip's end.
        if word == "end" {
            if let (Some(l), At::Clip(c, _)) = (orig_lane.take(), &mut at) {
                let o = c
                    .original
                    .as_mut()
                    .ok_or_else(|| bad("a lane outside a clip"))?;
                put_lane(&mut o.moves, l).map_err(|e| bad(&e))?;
            }
        }
        if word == "lane" || word == "end" {
            if let Some(l) = lane.take() {
                let moves = match &mut at {
                    At::Clip(c, _) => &mut c.moves,
                    At::SongLanes(m) => m,
                    _ => return Err(bad("a lane outside a clip")),
                };
                put_lane(moves, l).map_err(|e| bad(&e))?;
            }
        }
        match (word, &mut at) {
            ("track", _) => {
                close(&mut p, &mut at).map_err(|e| bad(&e))?;
                if p.tracks.len() >= MAX_TRACKS {
                    return Err(bad("too many tracks"));
                }
                let dest = p.tracks.len() as u16;
                p.tracks.push(Track::new(rest, dest));
                at = At::Track;
            }
            ("dest", At::Track) => last(&mut p).dest = num(w.next()).ok_or_else(|| bad("dest"))?,
            ("id", At::Track) => {
                let id: u32 = num(w.next()).filter(|&n| n >= 1).ok_or_else(|| bad("id"))?;
                last(&mut p).id = crate::TrackId(id);
            }
            ("nexttrack", At::Top) => {
                p.next_track = num(w.next())
                    .filter(|&n| n >= 1)
                    .ok_or_else(|| bad("nexttrack"))?
            }
            ("id", At::Clip(c, _)) => {
                let id: u32 = num(w.next()).filter(|&n| n >= 1).ok_or_else(|| bad("id"))?;
                c.id = crate::ClipId(id);
            }
            // A style made from a clip, as the composer wrote it; past
            // the most a project keeps, skipped.
            ("style", At::Top) => {
                if p.styles.len() < crate::MAX_STYLES && !rest.trim().is_empty() {
                    p.styles.push(rest.trim().to_string());
                }
            }
            ("nextclip", At::Top) => {
                p.next_clip = num(w.next())
                    .filter(|&n| n >= 1)
                    .ok_or_else(|| bad("nextclip"))?
            }
            ("swing", At::Track) => {
                last(&mut p).swing = Some(swing(&mut w).ok_or_else(|| bad("swing"))?)
            }
            ("mute", At::Track) => last(&mut p).mute = flag(w.next()).ok_or_else(|| bad("mute"))?,
            ("solo", At::Track) => last(&mut p).solo = true,
            ("transpose", At::Track) => {
                let by: i8 = num(w.next()).ok_or_else(|| bad("transpose"))?;
                let in_key = match w.next() {
                    None => false,
                    Some("key") => true,
                    Some(_) => return Err(bad("transpose")),
                };
                let t = crate::Transpose { by, in_key };
                if !t.ok() {
                    return Err(bad("transpose"));
                }
                last(&mut p).transpose = t
            }
            ("follows", At::Track) => last(&mut p).follows = true,
            ("padmutes", At::Track) => {
                last(&mut p).pad_mutes = read_pads(w).ok_or_else(|| bad("padmutes"))?
            }
            ("padsolos", At::Track) => {
                last(&mut p).pad_solos = read_pads(w).ok_or_else(|| bad("padsolos"))?
            }
            ("arp", At::Track) => {
                last(&mut p).through_arp = flag(w.next()).ok_or_else(|| bad("arp"))?
            }
            ("rectouch", At::Track) => {
                last(&mut p).record_touch = flag(w.next()).ok_or_else(|| bad("rectouch"))?
            }
            ("recquant", At::Track) => {
                let grid: u32 = num(w.next()).ok_or_else(|| bad("recquant"))?;
                if Quantise::new(grid, 100).is_none() {
                    return Err(bad("recquant"));
                }
                last(&mut p).record_quantise = Some(grid)
            }
            ("notefx", At::Track) => {
                let place: usize = num(w.next()).ok_or_else(|| bad("place"))?;
                let id: u16 = num(w.next()).ok_or_else(|| bad("notefx id"))?;
                let fx = &mut last(&mut p).note_fx;
                if place >= MAX_FX || fx.slots[place].is_some() {
                    return Err(bad("place"));
                }
                // Each effect's id is its own on the track.
                if id == 0 || fx.place_of(id).is_some() {
                    return Err(bad("notefx id"));
                }
                let slot = Slot::from_words(nth_rest(rest, 2)).map_err(|e| bad(&e))?;
                fx.slots[place] = Some(slot);
                fx.ids[place] = id;
            }
            ("notearp", At::Track) => {
                let at: u8 = num(w.next()).ok_or_else(|| bad("notearp"))?;
                if usize::from(at) > MAX_FX {
                    return Err(bad("notearp"));
                }
                last(&mut p).note_fx.arp_at = at;
            }
            ("loops", At::Track) | ("loop", At::Clip(..)) => return Err(LOOP_TRACKS.to_string()),
            ("audio", At::Track) => last(&mut p).kind = TrackKind::Audio,
            ("clip", At::Track) => {
                let slot: usize = num(w.next()).ok_or_else(|| bad("slot"))?;
                let length: Tick = num(w.next()).ok_or_else(|| bad("length"))?;
                if slot >= ROWS || last(&mut p).slots[slot].is_some() {
                    return Err(bad("slot"));
                }
                let name = nth_rest(rest, 2);
                at = At::Clip(Box::new(Clip::new(name, length)), ClipHome::Slot(slot));
            }
            ("speed", At::Clip(c, _)) => {
                let (a, b) = (num(w.next()), num(w.next()));
                c.speed = a
                    .zip(b)
                    .and_then(|(a, b)| Speed::new(a, b))
                    .ok_or_else(|| bad("speed"))?;
            }
            ("swing", At::Clip(c, _)) => c.swing = Some(swing(&mut w).ok_or_else(|| bad("swing"))?),
            ("quant", At::Clip(c, _)) => {
                let (g, s) = (num(w.next()), num(w.next()));
                c.quantise = Some(
                    g.zip(s)
                        .and_then(|(g, s)| Quantise::new(g, s))
                        .ok_or_else(|| bad("quantise"))?,
                );
            }
            ("follow", At::Clip(c, _)) => {
                c.follow = Some(follow(&mut w).ok_or_else(|| bad("follow"))?)
            }
            ("launch", At::Clip(c, _)) => {
                c.launch = Some(launch(&mut w).ok_or_else(|| bad("launch"))?)
            }
            ("legato", At::Clip(c, _)) => c.legato = true,
            ("once", At::Clip(c, _)) => c.once = true,
            ("program", At::Clip(c, _)) => {
                c.program = Some(program(&mut w).ok_or_else(|| bad("program"))?)
            }
            // A newer build's direction plays forward here.
            ("direction", At::Clip(c, _)) => {
                let word = w.next().ok_or_else(|| bad("direction"))?;
                c.direction = crate::Direction::from_word(word).unwrap_or_default();
            }
            // A step size this build doesn't know shows 1/16 steps.
            ("step", At::Clip(c, _)) => {
                let word = w.next().ok_or_else(|| bad("step"))?;
                c.step = crate::steps::size_named(word).unwrap_or(crate::steps::DEFAULT_SIZE);
            }
            // A root this build doesn't name (a newer build's) reads as
            // Off; one it does with notes not written as it writes them
            // refuses the part, as a value out of range does.
            ("scale", At::Clip(c, _)) => {
                let root = w.next().ok_or_else(|| bad("scale"))?;
                c.scale = match mpfree_scale::NOTE_NAMES.iter().position(|n| *n == root) {
                    Some(r) => Some(scale_steps(r as u8, w).ok_or_else(|| bad("scale"))?),
                    None => None,
                };
            }
            // A newer build's kind of notes plays as pad hits here.
            ("holds", At::Clip(c, _)) => {
                let word = w.next().ok_or_else(|| bad("holds"))?;
                c.holds = crate::Holds::from_word(word).unwrap_or_default();
            }
            // An audio clip (phase 2): its tempo, gain and last frame, then
            // a line a region, checked with the clip at its end.
            ("audioclip", At::Clip(c, _)) => {
                let (bpm, gain, last_frame) = (num(w.next()), num(w.next()), num(w.next()));
                let (Some(bpm), Some(gain), Some(last_frame)) = (bpm, gain, last_frame) else {
                    return Err(bad("audioclip"));
                };
                if c.audio.is_some() {
                    return Err(bad("audioclip"));
                }
                c.audio = Some(crate::AudioClip {
                    regions: Vec::new(),
                    bpm,
                    gain,
                    last_frame,
                });
            }
            ("region", At::Clip(c, _)) => {
                let a = c.audio.as_mut().ok_or_else(|| bad("region"))?;
                if a.regions.len() >= crate::MAX_CLIP_REGIONS {
                    return Err(bad("too many regions"));
                }
                a.regions
                    .push(clip_region(&mut w).ok_or_else(|| bad("region"))?);
            }
            // A loop cell on an audio track (phase 4): the loop it plays,
            // by its lasting id.
            ("loopclip", At::Clip(c, _)) => {
                let id = w
                    .next()
                    .filter(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|h| u128::from_str_radix(h, 16).ok())
                    .map(crate::LoopId)
                    .filter(|id| id.is_given())
                    .ok_or_else(|| bad("loopclip"))?;
                if c.loop_clip.is_some() {
                    return Err(bad("loopclip"));
                }
                c.loop_clip = Some(crate::LoopClip { id });
            }
            // What its instrument locks were made for (refactor F1).
            ("madefor", At::Clip(c, _)) => {
                let node = w.next().ok_or_else(|| bad("madefor"))?;
                c.made_for = Some(crate::inst::Inst {
                    node: node.to_string(),
                    name: nth_rest(rest, 1).to_string(),
                    params: Vec::new(),
                });
            }
            ("madename", At::Clip(c, _)) => {
                let id: u16 = num(w.next()).ok_or_else(|| bad("madename"))?;
                let m = c.made_for.as_mut().ok_or_else(|| bad("madename"))?;
                if m.param_name(id).is_none() {
                    m.params.push((id, nth_rest(rest, 1).to_string()));
                }
            }
            ("launch", At::Top) => p.launch = launch(&mut w).ok_or_else(|| bad("launch"))?,
            ("touch", At::Clip(c, _)) => {
                for x in w {
                    let (a, v) = x.split_once(':').ok_or_else(|| bad("touch"))?;
                    let point = TouchPoint {
                        at: a.parse().map_err(|_| bad("touch"))?,
                        value: v.parse().map_err(|_| bad("touch"))?,
                    };
                    if c.touch.len() >= crate::MAX_TOUCH_POINTS || point.value > 127 {
                        return Err(bad("touch"));
                    }
                    c.touch.push(point);
                }
            }
            ("note", At::Clip(c, _)) => {
                let n = note(&mut w).ok_or_else(|| bad("note"))?;
                c.add_note(n).map_err(|e| bad(&format!("{e:?}")))?;
            }
            ("lock", At::Clip(c, _)) => {
                let l = lock(&mut w).ok_or_else(|| bad("lock"))?;
                c.add_lock(l).map_err(|e| bad(&format!("{e:?}")))?;
            }
            // The clip as it was before its first Mutate (S6): its length
            // and variation open it, then its notes, locks and lanes,
            // checked with the clip at its end.
            ("original", At::Clip(c, _)) => match w.next() {
                Some("note") => {
                    let n = note(&mut w).ok_or_else(|| bad("note"))?;
                    let o = c.original.as_mut().ok_or_else(|| bad("original"))?;
                    if o.notes.len() >= crate::MAX_NOTES {
                        return Err(bad("too many notes"));
                    }
                    o.notes.push(n);
                }
                Some("lock") => {
                    let l = lock(&mut w).ok_or_else(|| bad("lock"))?;
                    let o = c.original.as_mut().ok_or_else(|| bad("original"))?;
                    if o.locks.len() >= crate::MAX_LOCKS {
                        return Err(bad("too many locks"));
                    }
                    o.locks.push(l);
                }
                Some("lane") => {
                    let o = c.original.as_mut().ok_or_else(|| bad("original"))?;
                    if let Some(l) = orig_lane.take() {
                        put_lane(&mut o.moves, l).map_err(|e| bad(&e))?;
                    }
                    orig_lane = Some(lane_head(&mut w).ok_or_else(|| bad("lane"))?);
                }
                Some("point") => {
                    let l = orig_lane
                        .as_mut()
                        .ok_or_else(|| bad("a point outside a lane"))?;
                    point(l, &mut w).map_err(bad)?;
                }
                Some(x) => {
                    let length: Tick = x.parse().map_err(|_| bad("length"))?;
                    let variation: u32 = num(w.next()).ok_or_else(|| bad("variation"))?;
                    if c.original.is_some() {
                        return Err(bad("a second original"));
                    }
                    c.original = Some(Box::new(Original {
                        length,
                        notes: Vec::new(),
                        locks: Vec::new(),
                        moves: Moves::new(),
                        variation,
                    }));
                }
                None => return Err(bad("original")),
            },
            ("lane", At::Clip(..) | At::SongLanes(_)) => {
                lane = Some(lane_head(&mut w).ok_or_else(|| bad("lane"))?);
            }
            ("end", At::Clip(..)) => {
                let At::Clip(mut c, home) = std::mem::replace(&mut at, At::Top) else {
                    unreachable!()
                };
                // A clip of pad hits takes no scale: a line on one (a hand
                // edit) reads as Off, wherever its `holds` line was.
                if !c.takes_scale() {
                    c.scale = None;
                }
                c.check().map_err(|e| bad(&format!("clip {e:?}")))?;
                at = match home {
                    ClipHome::Slot(slot) => {
                        last(&mut p).slots[slot] = Some(*c);
                        At::Track
                    }
                    ClipHome::Song => {
                        p.arrangement
                            .clips
                            .keep(*c)
                            .map_err(|_| bad("a song clip with no id, or one taken"))?;
                        At::Top
                    }
                    ClipHome::Own(track, start, length, offset) => {
                        let mut pl = Placement::new(track, ClipId::NONE, start, length);
                        pl.offset = offset;
                        old.own.push((p.arrangement.placements.len(), *c));
                        p.arrangement.placements.push(pl);
                        At::Top
                    }
                };
            }
            ("end", At::SongLanes(_)) => {
                let At::SongLanes(m) = std::mem::replace(&mut at, At::Top) else {
                    unreachable!()
                };
                p.arrangement.lanes = m;
            }
            ("scene", At::Top | At::Track | At::Scene) => {
                let row: usize = num(w.next()).ok_or_else(|| bad("row"))?;
                if row >= SCENES {
                    return Err(bad("row"));
                }
                p.scene_mut(row).ok_or_else(|| bad("row"))?.name = nth_rest(rest, 1).to_string();
                at = At::Scene;
            }
            ("mutes", At::Scene) => {
                last_scene(&mut p).mutes = Some(num(w.next()).ok_or_else(|| bad("mutes"))?)
            }
            ("keep", At::Scene) => {
                last_scene(&mut p).keep = num(w.next()).ok_or_else(|| bad("keep"))?
            }
            ("bpm", At::Scene) => {
                let tenths = num::<f64>(w.next())
                    .map(|b| b * 10.0)
                    .filter(|t| (t - t.round()).abs() < 1e-6)
                    .and_then(|t| crate::scenes::scene_tempo(t / 10.0));
                last_scene(&mut p).tempo = Some(tenths.ok_or_else(|| bad("bpm"))?);
            }
            ("follow", At::Scene) => {
                last_scene(&mut p).follow = Some(follow(&mut w).ok_or_else(|| bad("follow"))?)
            }
            ("value", At::Scene) => {
                let a = w.next().and_then(|x| ParamAddr::from_str(x).ok());
                let v: Option<f32> = num(w.next());
                let (a, v) = a.zip(v).ok_or_else(|| bad("value"))?;
                last_scene(&mut p)
                    .set_value(a, v)
                    .map_err(|e| bad(&format!("{e:?}")))?;
            }
            ("program", At::Scene) => {
                let track: usize = num(w.next()).ok_or_else(|| bad("program"))?;
                let to = program(&mut w).ok_or_else(|| bad("program"))?;
                let sc = last_scene(&mut p);
                if sc.program(track).is_some() {
                    return Err(bad("program"));
                }
                sc.set_program(track, Some(to))
                    .map_err(|_| bad("program"))?;
            }
            ("chord", At::Scene) => {
                let span = chord_span(&mut w).ok_or_else(|| bad("chord"))?;
                let sc = last_scene(&mut p);
                if sc.chords.spans().len() >= MAX_ROW_CHORDS {
                    return Err(bad("chord"));
                }
                let mut spans = sc.chords.spans().to_vec();
                spans.push(ChordSpan {
                    start: sc.chords.len(),
                    ..span
                });
                sc.chords = ChordTimeline::new(spans).map_err(|_| bad("chord"))?;
            }
            ("place", At::Top | At::Track | At::Scene) => {
                let track: usize = num(w.next()).ok_or_else(|| bad("track"))?;
                let start: Tick = num(w.next()).ok_or_else(|| bad("start"))?;
                let length: Tick = num(w.next()).ok_or_else(|| bad("length"))?;
                let offset: Tick = num(w.next()).ok_or_else(|| bad("offset"))?;
                let mut pl = Placement::new(track, ClipId::NONE, start, length);
                pl.offset = offset;
                match w.next() {
                    Some("clip") => {
                        pl.clip = ClipId(num(w.next()).ok_or_else(|| bad("clip"))?);
                        p.arrangement.placements.push(pl);
                        at = At::Top;
                    }
                    Some("slot") => {
                        let slot: usize = num(w.next()).ok_or_else(|| bad("slot"))?;
                        if slot >= ROWS {
                            return Err(bad("slot"));
                        }
                        old.rows.push((p.arrangement.placements.len(), slot));
                        p.arrangement.placements.push(pl);
                        at = At::Top;
                    }
                    Some("own") => {
                        let clip_len: Tick = num(w.next()).ok_or_else(|| bad("length"))?;
                        let name = nth_rest(rest, 6);
                        at = At::Clip(
                            Box::new(Clip::new(name, clip_len)),
                            ClipHome::Own(track, start, length, offset),
                        );
                    }
                    _ => return Err(bad("source")),
                }
            }
            ("marker", At::Top | At::Track | At::Scene) => {
                let at_tick: Tick = num(w.next()).ok_or_else(|| bad("tick"))?;
                p.arrangement
                    .markers
                    .push(Marker::new(at_tick, nth_rest(rest, 1)));
                at = At::Top;
                marked = true;
            }
            ("section", At::Top) if after_marker => {
                let m = p.arrangement.markers.last_mut().expect("just read");
                m.passes = num(w.next()).ok_or_else(|| bad("passes"))?;
                while let Some(x) = w.next() {
                    match x {
                        "scene" => {
                            let row = num(w.next()).ok_or_else(|| bad("scene"))?;
                            m.scene = Some(FromScene::following(row, 0));
                        }
                        "pass" => {
                            let pass = num(w.next()).ok_or_else(|| bad("pass"))?;
                            m.scene.as_mut().ok_or_else(|| bad("pass"))?.pass = pass;
                        }
                        "changed" => {
                            m.scene.as_mut().ok_or_else(|| bad("changed"))?.changed = true;
                        }
                        // Words a newer build adds are skipped.
                        _ => {}
                    }
                }
                if m.scene.is_some_and(|from| from.pass <= 0) {
                    return Err(bad("a section's scene without its pass"));
                }
            }
            ("section", _) => return Err(bad("a section line not after its marker")),
            ("tempo", At::Top | At::Track | At::Scene) => {
                let t = (|| {
                    let at: Tick = num(w.next())?;
                    let bpm: f64 = num(w.next())?;
                    // Words a newer build adds after it are skipped.
                    let ramp = w.any(|x| x == "ramp");
                    Some(TempoPoint { at, bpm, ramp })
                })()
                .ok_or_else(|| bad("tempo"))?;
                p.arrangement.tempo.push(t);
                at = At::Top;
            }
            ("morph", At::Top | At::Track | At::Scene) => {
                let m = (|| {
                    Some(MorphRows {
                        at: num(w.next())?,
                        a: num(w.next())?,
                        b: num(w.next())?,
                    })
                })()
                .ok_or_else(|| bad("morph"))?;
                p.arrangement.morphs.push(m);
                at = At::Top;
            }
            ("list", At::Top | At::Track | At::Scene) => {
                let step = (|| {
                    Some(ListStep {
                        row: num(w.next())?,
                        times: num(w.next())?,
                    })
                })()
                .ok_or_else(|| bad("list"))?;
                if p.arrangement.list.steps.len() >= MAX_LIST_STEPS {
                    return Err(bad("list"));
                }
                p.arrangement.list.steps.push(step);
                at = At::Top;
            }
            ("listloop", At::Top | At::Track | At::Scene) => {
                p.arrangement.list.looped = true;
                at = At::Top;
            }
            ("listlinked", At::Top | At::Track | At::Scene) => {
                p.arrangement.list.linked = true;
                at = At::Top;
            }
            ("songclip", At::Top | At::Track | At::Scene) => {
                let length: Tick = num(w.next()).ok_or_else(|| bad("length"))?;
                let name = nth_rest(rest, 1);
                at = At::Clip(Box::new(Clip::new(name, length)), ClipHome::Song);
            }
            ("songlanes", At::Top | At::Track | At::Scene) => at = At::SongLanes(Moves::new()),
            ("perform", At::Top) => p.perform = true,
            ("recordopen", At::Top) => p.record_open = true,
            // A newer build's line: skipped.
            _ if !matches!(word, "end" | "lane") => {}
            _ => return Err(bad("out of place")),
        }
    }
    if lane.is_some() || matches!(at, At::Clip(..) | At::SongLanes(_)) {
        return Err("the part ends inside a clip".to_string());
    }
    name_old_blocks(&mut p, old)?;
    p.check()
        .map_err(|e| format!("the clips don't hold together: {e:?}"))?;
    Ok(p)
}

/// An `mpfree-clips 1` part's blocks name their clips by id: the clips
/// get ids first (in track and row order), then each block of a row names
/// its cell's clip (none for an empty cell: it plays nothing, as it did)
/// and each block's own clip becomes a song clip with the next id, in
/// order of the blocks.
fn name_old_blocks(p: &mut Project, old: OldBlocks) -> Result<(), String> {
    if old.rows.is_empty() && old.own.is_empty() {
        return Ok(());
    }
    p.give_clip_ids();
    for (k, row) in old.rows {
        let track = p.arrangement.placements[k].track;
        p.arrangement.placements[k].clip = p.clip(track, row).map_or(ClipId::NONE, |c| c.id);
    }
    for (k, mut c) in old.own {
        c.id = p.new_clip_id();
        p.arrangement.placements[k].clip = c.id;
        p.arrangement
            .clips
            .keep(c)
            .map_err(|e| format!("a block's own clip: {e:?}"))?;
    }
    Ok(())
}

/// Nothing to close at a track line but a scene (scenes come after
/// tracks, so a track after one is out of order).
fn close(p: &mut Project, at: &mut At) -> Result<(), String> {
    match at {
        At::Top | At::Track => Ok(()),
        _ if p.scenes.is_empty() && p.arrangement.placements.is_empty() => Ok(()),
        _ => Err("a track after the scenes or the song".to_string()),
    }
}

/// The kit pads of `pads` (a bit each, A1 = bit 0) by Akai's names, each
/// after a space: " A3 B5 H16".
fn pad_names(pads: u128) -> String {
    let mut s = String::new();
    for p in (0..128u32).filter(|&p| pads >> p & 1 == 1) {
        let bank = char::from(b'A' + (p / 16) as u8);
        let _ = write!(s, " {bank}{}", p % 16 + 1);
    }
    s
}

/// The kit pads named by `words` ("A3", "H16"), a bit each; None if one
/// isn't a pad's name.
fn read_pads<'a>(words: impl Iterator<Item = &'a str>) -> Option<u128> {
    let mut pads = 0u128;
    for w in words {
        let mut chars = w.chars();
        let bank = chars.next()?;
        let n: u32 = chars.as_str().parse().ok()?;
        if !('A'..='H').contains(&bank) || !(1..=16).contains(&n) {
            return None;
        }
        pads |= 1u128 << ((bank as u32 - 'A' as u32) * 16 + n - 1);
    }
    Some(pads)
}

fn last(p: &mut Project) -> &mut Track {
    p.tracks.last_mut().expect("a track line came first")
}

fn last_scene(p: &mut Project) -> &mut Scene {
    let row = p.scenes.len() - 1;
    &mut p.scenes[row]
}

fn put_lane(moves: &mut Moves, l: LaneAt) -> Result<(), String> {
    if l.points.is_empty() {
        return Ok(());
    }
    moves
        .reserve(l.target, l.map, l.points.len())
        .and_then(|_| moves.restore(l.target, l.map, 0, u32::MAX, &l.points))
        .map_err(|e| format!("lane {e:?}"))?;
    moves.set_by(l.target, l.by);
    Ok(())
}

fn lane_head<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<LaneAt> {
    let t = w.next()?;
    let target = if let Some(r) = t.strip_prefix("t:") {
        Target::Track(RelAddr::from_str(r).ok()?)
    } else {
        Target::Fixed(ParamAddr::from_str(t.strip_prefix("f:")?).ok()?)
    };
    let min: f32 = num(w.next())?;
    let max: f32 = num(w.next())?;
    let log = flag(w.next())?;
    let steps = match w.next()? {
        "n" => Steps::None,
        "w" => Steps::Whole,
        "t" => Steps::Toggle,
        _ => return None,
    };
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    // `c <on> <base>`: Continue's (S3). Anything else after is a newer
    // build's, and the lane is read as yours.
    let by = match (w.next(), flag(w.next()), num::<f32>(w.next())) {
        (Some("c"), Some(on), Some(base)) if base.is_finite() => By::Continue { on, base },
        _ => By::Hand,
    };
    Some(LaneAt {
        target,
        map: Map {
            min,
            max,
            log,
            steps,
        },
        points: Vec::new(),
        by,
    })
}

fn swing<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<Swing> {
    Swing::new(num(w.next())?, num(w.next())?)
}

fn follow<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<Follow> {
    let f = Follow {
        bars: num(w.next())?,
        action: parse_action(w.next()?)?,
        other: parse_action(w.next()?)?,
        chance: num(w.next())?,
    };
    f.check().ok().map(|_| f)
}

/// A note line's words after its pressure: the step's own settings
/// (`off`, `ramp:<n>`, `tie`, `slide`), its trigger group (`group:<n>`)
/// and `heard`. A ramp or group out of range or not a number refuses
/// the line (None); a word this build doesn't know is
/// skipped, as unknown lines are, so a newer build's notes still open.
/// A `note` line's words after `note`.
fn note<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<Note> {
    let n = Note {
        tick: num(w.next())?,
        len: num(w.next())?,
        note: num(w.next())?,
        velocity: num(w.next())?,
        chance: num(w.next())?,
        cond: parse_cond(w.next()?)?,
        ratchet: num(w.next())?,
        touch: Touch {
            first: num(w.next())?,
            len: num(w.next())?,
        },
        on: true,
        ramp: 0,
        join: Join::Attack,
        group: 0,
        heard: false,
    };
    step_words(n, w)
}

/// A `lock` line's words after `lock`.
fn lock<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<Lock> {
    let tick = num(w.next())?;
    let sound = match w.next()? {
        "-" => None,
        x => Some(x.parse().ok()?),
    };
    let addr = RelAddr::from_str(w.next()?).ok()?;
    Some(Lock::new(tick, sound, addr, num(w.next())?))
}

/// A `point` line's words after `point`, onto lane `l`; what is wrong
/// with them if they don't hold.
fn point<'a>(l: &mut LaneAt, w: &mut impl Iterator<Item = &'a str>) -> Result<(), &'static str> {
    let tick: u32 = num(w.next()).ok_or("tick")?;
    let u: f32 = num(w.next()).ok_or("value")?;
    let kind = match w.next() {
        Some("r") => Kind::Ramp,
        Some("s") => Kind::Step,
        Some("e") => Kind::End,
        _ => return Err("kind"),
    };
    if !u.is_finite() || l.points.last().is_some_and(|q| q.tick >= tick) {
        return Err("point out of order");
    }
    l.points.push(Point { tick, u, kind });
    Ok(())
}

fn step_words<'a>(mut n: Note, w: impl Iterator<Item = &'a str>) -> Option<Note> {
    for word in w {
        match word {
            "off" => n.on = false,
            "tie" => n.join = Join::Tie,
            "slide" => n.join = Join::Slide,
            "heard" => n.heard = true,
            x => {
                if let Some(r) = x.strip_prefix("ramp:") {
                    n.ramp = r.parse().ok()?;
                } else if let Some(g) = x.strip_prefix("group:") {
                    n.group = g.parse().ok()?;
                }
            }
        }
    }
    Some(n)
}

fn num<T: FromStr>(w: Option<&str>) -> Option<T> {
    w?.parse().ok()
}

/// An audio clip's `region` line after its word: start and end ticks, the
/// recording's lasting id (32 hex digits), its first frame, gain, fades,
/// `into`, `left` and where in its first frame it starts (`phase`; 0 if
/// left out).
fn clip_region<'a>(w: &mut impl Iterator<Item = &'a str>) -> Option<crate::ClipRegion> {
    let (start, end) = (num(w.next())?, num(w.next())?);
    let rec = w
        .next()
        .filter(|h| h.len() == 32)
        .and_then(|h| u128::from_str_radix(h, 16).ok())?;
    let mut r = crate::ClipRegion {
        src: num(w.next())?,
        gain: num(w.next())?,
        fade_in: num(w.next())?,
        fade_out: num(w.next())?,
        into: num(w.next())?,
        left: num(w.next())?,
        ..crate::ClipRegion::new(start, end, crate::RecId(rec), 0)
    };
    // Where between frames it starts, then its tempo words (phase 5): a
    // bad value is refused, a word this build doesn't know is skipped.
    for (i, word) in w.enumerate() {
        match word.split_once('=') {
            // Played backwards (phase 6.1).
            None if word == "reverse" => r.reverse = true,
            None if i == 0 => r.phase = num::<f32>(Some(word)).filter(|p| p.abs() <= 0.5)?,
            None => return None,
            Some(("follow", v)) => r.follow = crate::FollowTempo::from_word(v)?,
            Some(("keep", "pitch")) => r.keep_pitch = true,
            Some(("keep", _)) => return None,
            Some(("bpm", v)) => r.bpm = num(Some(v))?,
            Some(("slip", v)) => r.slip = num::<f64>(Some(v)).filter(|s| s.is_finite())?,
            Some(_) => {}
        }
    }
    Some(r)
}

fn flag(w: Option<&str>) -> Option<bool> {
    match w? {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// The text after the first `n` words (a name with its spaces kept).
/// Whether `s` is one word a line can hold (not empty, no white space).
fn is_word(s: &str) -> bool {
    !s.is_empty() && !s.contains(char::is_whitespace)
}

fn nth_rest(rest: &str, n: usize) -> &str {
    let mut s = rest;
    for _ in 0..n {
        s = s.trim_start();
        s = s.find(' ').map_or("", |k| &s[k + 1..]);
    }
    s
}

#[cfg(test)]
mod track_id_tests {
    use super::*;

    /// Instrument redesign step 2c: each track's lasting id and the next
    /// id are kept through the text; a project saved before tracks had
    /// ids reads with none (the app gives them as it opens it), and an
    /// id that doesn't read is refused.
    #[test]
    fn track_ids_and_the_next_id_come_back() {
        let mut p = Project::new();
        for i in 0..3 {
            p.tracks.push(Track::new(&format!("Track {}", i + 1), i));
        }
        let old = to_text(&p);
        assert!(!old.contains("\nid ") && !old.contains("nexttrack"));
        assert_eq!(from_text(&old).unwrap(), p, "no ids, as saved");
        assert_eq!(p.give_track_ids(), 3);
        p.tracks.remove(1);
        let text = to_text(&p);
        assert!(text.contains("nexttrack 4\n"), "{text}");
        assert!(text.contains("track Track 3\nid 3\n"), "{text}");
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.track_with(crate::TrackId(3)), Some(1));
        for bad in ["id 0", "id x"] {
            let t = text.replace("id 3", bad);
            assert!(from_text(&t).is_err(), "{bad}");
        }
        assert!(from_text(&text.replace("nexttrack 4", "nexttrack 0")).is_err());
    }

    /// Instrument redesign step 10: a track's pad mutes and solos come
    /// back by Akai's pad names, on every bank; a track with none writes
    /// no line, so a project without them reads as before; a name that
    /// isn't a pad is refused; a build before them skips the lines.
    #[test]
    fn a_tracks_pad_mutes_and_solos_come_back_by_pad_name() {
        let mut p = Project::new();
        for i in 0..2 {
            p.tracks.push(Track::new(&format!("Track {}", i + 1), i));
        }
        assert!(!to_text(&p).contains("pad"), "none, no line");
        p.tracks[1].pad_mutes = 1 << 2 | 1 << 20 | 1 << 127;
        p.tracks[1].pad_solos = 1 << 16;
        let text = to_text(&p);
        assert!(text.contains("\npadmutes A3 B5 H16\n"), "{text}");
        assert!(text.contains("\npadsolos B1\n"), "{text}");
        assert_eq!(from_text(&text).unwrap(), p);
        assert_eq!(
            p.tracks[1].silent_pads(),
            !(1u128 << 16) | 1 << 2 | 1 << 20 | 1 << 127
        );
        assert_eq!(p.tracks[0].silent_pads(), 0);
        for bad in ["padmutes A0", "padmutes I1", "padmutes A17", "padmutes 3"] {
            assert!(
                from_text(&text.replace("padmutes A3 B5 H16", bad)).is_err(),
                "{bad}"
            );
        }
        // As a build before step 10 reads it: the lines are skipped.
        let older = text
            .replace("padmutes", "zzmutes")
            .replace("padsolos", "zzsolos");
        let back = from_text(&older).unwrap();
        assert_eq!(back.tracks[1].pad_mutes | back.tracks[1].pad_solos, 0);
    }

    /// Arrange 1.2: a clip and a scene in row 40, in bank C, are
    /// kept through the text; a row past the 64 a project keeps is
    /// refused.
    #[test]
    fn a_clip_and_a_scene_in_row_40_come_back() {
        let mut p = Project::new();
        p.tracks.push(Track::new("Drums", 0));
        p.tracks[0].slots[40] = Some(Clip::new("Far", 3840));
        p.give_clip_ids();
        p.scene_mut(40).unwrap().name = "Bank C".into();
        p.arrangement
            .place(Placement::of(&p.tracks, 0, 40, 0, 3840))
            .unwrap();
        let text = to_text(&p);
        assert!(text.contains("clip 40 3840 Far\nid 1\n"), "{text}");
        assert!(text.contains("scene 40 Bank C\n"), "{text}");
        assert!(text.contains("place 0 0 3840 0 clip 1\n"), "{text}");
        assert_eq!(from_text(&text).unwrap(), p);
        for bad in [
            text.replace("clip 40 ", "clip 64 "),
            text.replace("scene 40 ", "scene 64 "),
        ] {
            assert!(from_text(&bad).is_err(), "{bad}");
        }
    }

    /// Arrange 1.1: each clip's lasting id, a loop cell's too, and the
    /// next id are kept through the text; a project saved before clips had
    /// ids reads with none (the app gives them as it opens it); and an id
    /// that doesn't read is refused.
    #[test]
    fn clip_ids_and_the_next_id_come_back() {
        let mut p = Project::new();
        p.tracks.push(Track::new("Drums", 0));
        p.tracks.push(Track::new_audio("Loops", 1));
        p.tracks[0].slots[0] = Some(Clip::new("Beat", 3840));
        p.tracks[0].slots[2] = Some(Clip::new("Fill", 3840));
        let id = crate::LoopId(1);
        p.tracks[1].slots[1] = Some(Clip::new_audio_loop(id, "Loop 1", 3840));
        let old = to_text(&p);
        assert!(!old.contains("\nid ") && !old.contains("nextclip"));
        assert_eq!(from_text(&old).unwrap(), p, "no ids, as saved");
        assert_eq!(p.give_clip_ids(), 3);
        p.tracks[0].slots[0] = None;
        let text = to_text(&p);
        assert!(text.contains("nextclip 4\n"), "{text}");
        assert!(text.contains("clip 2 3840 Fill\nid 2\n"), "{text}");
        assert!(text.contains("clip 1 3840 Loop 1\nid 3\n"), "{text}");
        assert!(
            text.contains(&format!("loopclip {:032x}\n", id.0)),
            "{text}"
        );
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        assert_eq!(
            back.find_clip(crate::ClipId(3)),
            Some(crate::ClipAt::Cell { track: 1, row: 1 })
        );
        for bad in ["id 0", "id x"] {
            let t = text.replace("id 2", bad);
            assert!(from_text(&t).is_err(), "{bad}");
        }
        assert!(from_text(&text.replace("nextclip 4", "nextclip 0")).is_err());
    }

    /// Arrange 1.3: blocks name their clip by id, the song's own clips
    /// are written once each, and the part is `mpfree-clips 2`; a song
    /// clip without an id, or with one taken, is refused, and a block
    /// naming a clip that isn't there reads (it plays nothing).
    #[test]
    fn blocks_name_their_clips_and_the_songs_own_clips_come_back() {
        let mut p = Project::new();
        p.tracks.push(Track::new("Drums", 0));
        p.tracks.push(Track::new("Bass", 1));
        p.tracks[0].slots[0] = Some(Clip::new("Beat", 3840));
        p.tracks[1].slots[2] = Some(Clip::new("Line", 7680));
        p.give_clip_ids();
        // The drums' beat on its own lane and on the bass's.
        p.arrangement
            .place(Placement::of(&p.tracks, 0, 0, 0, 7680))
            .unwrap();
        let mut across = Placement::of(&p.tracks, 0, 0, 7680, 3840);
        across.track = 1;
        p.arrangement.place(across).unwrap();
        p.arrangement
            .place(Placement::of(&p.tracks, 1, 2, 0, 7680))
            .unwrap();
        // One block made unique: its copy among the song's clips.
        let k = p.arrangement.at(1, 0).unwrap();
        assert_eq!(p.make_unique(k), Ok(crate::ClipId(3)));
        let text = to_text(&p);
        assert!(text.starts_with("mpfree-clips 2\n"), "{text}");
        assert!(text.contains("\nsongclip 7680 Line\nid 3\nend\n"), "{text}");
        assert!(text.contains("\nplace 0 0 7680 0 clip 1\n"), "{text}");
        assert!(text.contains("\nplace 1 7680 3840 0 clip 1\n"), "{text}");
        assert!(text.contains("\nplace 1 0 7680 0 clip 3\n"), "{text}");
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        assert_eq!(to_text(&back), text, "stable");
        assert_eq!(back.find_clip(crate::ClipId(3)), Some(crate::ClipAt::Song));
        // Refused: a song clip with no id, or one a cell has.
        for bad in [
            text.replace("songclip 7680 Line\nid 3\n", "songclip 7680 Line\n"),
            text.replace("songclip 7680 Line\nid 3\n", "songclip 7680 Line\nid 1\n"),
        ] {
            assert!(from_text(&bad).is_err(), "{bad}");
        }
        // A block naming no clip there reads, and finds none.
        let gone = from_text(&text.replace("clip 3\n", "clip 9\n")).unwrap();
        let k = gone.arrangement.at(1, 0).unwrap();
        assert!(gone.block_clip(&gone.arrangement.placements[k]).is_none());
    }

    /// Arrange 1.3: an `mpfree-clips 1` part, saved before blocks named
    /// their clip, opens: its clips get ids in track and row order, each
    /// `slot` block names its cell's clip (an empty cell's names none),
    /// each `own` block's clip becomes a song clip with the next id; it
    /// plays the same clips, and saves back as `mpfree-clips 2`.
    #[test]
    fn a_part_saved_before_blocks_named_their_clips_opens() {
        let text = "mpfree-clips 1
track Drums
dest 0
clip 0 3840 Beat
end
clip 3 3840 Fill
end
track Bass
dest 1
clip 1 7680 Line
end
place 0 0 7680 0 slot 0
place 0 7680 3840 0 own 1920 Beat (own)
note 0 240 36 100 100 - 1 0 0
end
place 1 0 7680 240 slot 1
place 1 7680 3840 0 slot 5
place 1 11520 3840 0 slot 1
";
        let p = from_text(text).unwrap();
        let ids: Vec<(usize, usize, u32)> =
            p.cell_clips().map(|(t, r, c)| (t, r, c.id.0)).collect();
        assert_eq!(ids, [(0, 0, 1), (0, 3, 2), (1, 1, 3)]);
        let blocks: Vec<(usize, Tick, Tick, u32)> = p
            .arrangement
            .placements
            .iter()
            .map(|b| (b.track, b.start, b.offset, b.clip.0))
            .collect();
        assert_eq!(
            blocks,
            [
                (0, 0, 0, 1),
                (0, 7680, 0, 4),
                (1, 0, 240, 3),
                (1, 7680, 0, 0),
                (1, 11520, 0, 3)
            ]
        );
        let own = p.arrangement.clips.get(crate::ClipId(4)).unwrap();
        assert_eq!(
            (own.name.as_str(), own.length, own.notes.len()),
            ("Beat (own)", 1920, 1)
        );
        assert_eq!(p.next_clip, 5);
        let names: Vec<Option<&str>> = p
            .arrangement
            .placements
            .iter()
            .map(|b| p.block_clip(b).map(|c| c.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                Some("Beat"),
                Some("Beat (own)"),
                Some("Line"),
                None,
                Some("Line")
            ]
        );
        let again = to_text(&p);
        assert!(again.starts_with("mpfree-clips 2\n"));
        assert_eq!(from_text(&again).unwrap(), p);
        // A row past the 64 a project keeps is refused, as before.
        assert!(from_text(&text.replace("slot 5", "slot 64")).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mpfree_param::OnTrack;

    /// Continue's lane (composing tools S3) reads back on or off with the
    /// knob it was written against; the same line without them, as an
    /// older build wrote it or reads it, is a lane of yours.
    #[test]
    fn continues_lane_reads_back_with_its_on_and_base() {
        use mpfree_moves::{By, Kind, Map, Target};
        let mut p = Project::new();
        p.tracks.push(Track::new("Lead", 0));
        let mut c = Clip::new("riff", 3840);
        let target = Target::Track(RelAddr::new(OnTrack::Inst, 3));
        let points = [(0.0, 2400.0, Kind::Step), (900.0, 0.0, Kind::End)];
        let map = Map {
            log: true,
            ..Map::linear(20.0, 20_000.0)
        };
        c.moves.put(target, map, &points, 3840).unwrap();
        c.moves.set_by(
            target,
            By::Continue {
                on: false,
                base: 1200.0,
            },
        );
        p.tracks[0].slots[0] = Some(c);
        let text = to_text(&p);
        assert!(text.contains(" n c 0 1200\n"), "{text}");
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        let older = from_text(&text.replace(" n c 0 1200\n", " n\n")).unwrap();
        let lane = older.clip(0, 0).unwrap().moves.lane(target).unwrap();
        assert_eq!((lane.by, lane.points.len()), (By::Hand, 2));
    }

    fn full() -> Project {
        let mut p = Project::new();
        for i in 0..3 {
            p.tracks.push(Track::new(&format!("Track  {}", i + 1), i));
        }
        p.tracks[1].swing = Swing::new(240, 58);
        p.tracks[1].mute = true;
        p.tracks[2].solo = true;
        p.tracks[2].through_arp = true;
        p.tracks[2].record_touch = false;
        p.tracks[2].record_quantise = Some(160);
        p.tracks[1].transpose = crate::Transpose::semitones(-7);
        p.tracks[2].transpose = crate::Transpose {
            by: 3,
            in_key: true,
        };
        p.tracks[2].follows = true;
        p.launch = crate::LaunchGrid::Bars(4);
        // Board 7's Notes: Scale, Chord, the arp, Humanize (off).
        let fx = &mut p.tracks[2].note_fx;
        let all = mpfree_notefx::Fx::all();
        for (place, (i, on)) in [(0, true), (1, true), (6, false)].into_iter().enumerate() {
            fx.slots[place] = Some(Slot { fx: all[i], on });
            fx.ids[place] = [4, 2, 9][place];
        }
        fx.arp_at = 2;
        let mut c = Clip::new("Beat with  spaces", 7680);
        c.speed = Speed::new(2, 1).unwrap();
        c.swing = Swing::new(480, 66);
        c.quantise = Quantise::new(240, 75);
        c.follow = Some(Follow {
            bars: 4,
            action: FollowAction::Next,
            other: FollowAction::Any,
            chance: 70,
        });
        c.launch = Some(crate::LaunchGrid::Ticks(960));
        c.legato = true;
        c.once = true;
        c.program = Some(crate::ClipProgram {
            program: 4,
            bank: Some(300),
        });
        c.direction = crate::Direction::PingPong;
        c.step = 320;
        c.scale = Some(crate::Scale::new(2, mpfree_scale::DORIAN));
        c.holds = crate::Holds::Notes;
        let pts: Vec<TouchPoint> = (0..150)
            .map(|k| TouchPoint {
                at: k * 3,
                value: (k % 128) as u8,
            })
            .collect();
        let t = c.add_touch(&pts).unwrap();
        c.add_note(Note {
            touch: t,
            cond: Cond::Every { a: 2, b: 4 },
            chance: 50,
            ratchet: 3,
            ramp: -40,
            join: crate::Join::Slide,
            ..Note::new(0, 240, 36, 100)
        })
        .unwrap();
        c.add_note(Note {
            cond: Cond::NotFill,
            on: false,
            join: crate::Join::Tie,
            ..Note::new(960, 120, 38, 1)
        })
        .unwrap();
        c.add_lock(Lock::new(
            480,
            Some(36),
            RelAddr::new(OnTrack::Pad(36), 4),
            0.1,
        ))
        .unwrap();
        c.add_lock(Lock::new(0, None, RelAddr::new(OnTrack::Strip, 0), -3.25))
            .unwrap();
        // Outside gear's CC 74 on the track's MIDI out (S6's CC lanes).
        c.add_lock(Lock::new(240, None, RelAddr::new(OnTrack::Midi, 74), 20.0))
            .unwrap();
        let map = Map::linear(-60.0, 6.0);
        let target = Target::Track(RelAddr::new(OnTrack::Strip, 0));
        c.moves.reserve(target, map, 4).unwrap();
        c.moves
            .restore(
                target,
                map,
                0,
                u32::MAX,
                &[Point::ramp(0, 0.5), Point::step(100, 0.75), Point::end(200)],
            )
            .unwrap();
        p.tracks[0].slots[0] = Some(c.clone());
        p.tracks[2].slots[15] = Some(Clip::new("", 240));
        let sc = p.scene_mut(2).unwrap();
        sc.name = "Verse two".into();
        sc.mutes = Some(5);
        sc.follow = Some(Follow::after(8, FollowAction::First));
        sc.set_value("t1.mix.0".parse().unwrap(), -3.0).unwrap();
        // Program changes it sends as it starts (S5), one with a bank.
        let pc = |program, bank| Some(crate::ClipProgram { program, bank });
        sc.set_program(2, pc(5, None)).unwrap();
        sc.set_program(0, pc(12, Some(3))).unwrap();
        p.give_clip_ids();
        p.arrangement
            .placements
            .push(Placement::of(&p.tracks, 0, 0, 0, 7680));
        // A block of a song clip of its own (made unique), part way in.
        let mut own = c;
        own.id = p.new_clip_id();
        let mut block = Placement::new(0, own.id, 7680, 3840);
        block.offset = 120;
        p.arrangement.clips.keep(own).unwrap();
        p.arrangement.placements.push(block);
        p.arrangement.markers.push(Marker::new(0, "Intro bit"));
        p.arrangement.morphs.push(MorphRows { at: 0, a: 0, b: 1 });
        p.arrangement.list.steps =
            vec![ListStep { row: 2, times: 4 }, ListStep { row: 0, times: 1 }];
        p.arrangement.list.looped = true;
        let song = crate::arrange::MORPH_LANE;
        p.arrangement
            .lanes
            .reserve(song, Map::linear(0.0, 1.0), 2)
            .unwrap();
        p.arrangement
            .lanes
            .restore(
                song,
                Map::linear(0.0, 1.0),
                0,
                u32::MAX,
                &[Point::ramp(0, 0.0), Point::ramp(7680, 1.0)],
            )
            .unwrap();
        p.check().unwrap();
        p
    }

    #[test]
    fn a_whole_project_reads_back_the_same() {
        let p = full();
        let text = to_text(&p);
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        // And again: the text is stable.
        assert_eq!(to_text(&back), text);
    }

    #[test]
    fn an_empty_project_and_a_new_one_round_trip() {
        let p = Project::new();
        assert_eq!(from_text(&to_text(&p)).unwrap(), p);
        let mut p = Project::new();
        for i in 0..8 {
            p.tracks.push(Track::new(&format!("Track {}", i + 1), i));
        }
        assert_eq!(from_text(&to_text(&p)).unwrap(), p);
        // Perform (S4) is saved; Make, a new project's, writes nothing,
        // so an older build reads the file as before.
        assert!(!to_text(&p).contains("perform"));
        p.perform = true;
        assert_eq!(from_text(&to_text(&p)).unwrap(), p);
        // Perform's Record column open (A8) is saved too; folded, a new
        // project's, writes nothing.
        assert!(!to_text(&p).contains("recordopen"));
        p.record_open = true;
        assert!(to_text(&p).contains("\nrecordopen\n"));
        assert_eq!(from_text(&to_text(&p)).unwrap(), p);
        // In a track it is out of place, and skipped.
        let text = format!("{FORMAT}\ntrack Drums\ndest 0\nperform\n");
        assert!(!from_text(&text).unwrap().perform);
        // The project's launch quantise: 1 bar (the default) writes
        // nothing; any other reads back; one out of range is refused.
        let mut p = Project::new();
        assert!(!to_text(&p).contains("launch"));
        for g in crate::LAUNCH_GRIDS {
            p.launch = g;
            assert_eq!(from_text(&to_text(&p)).unwrap(), p, "{g:?}");
        }
        for bad in [
            "launch bars 0",
            "launch bars 17",
            "launch ticks 0",
            "launch ticks 99999",
            "launch soon",
        ] {
            assert!(from_text(&format!("{FORMAT}\n{bad}\n")).is_err(), "{bad}");
        }
        // The song list: an empty one writes nothing; steps out of range
        // are refused.
        assert!(!to_text(&Project::new()).contains("list"));
        for bad in ["list 64 1", "list 0 0", "list 0 100", "list 0", "list x 1"] {
            assert!(from_text(&format!("{FORMAT}\n{bad}\n")).is_err(), "{bad}");
        }
        // A track's transpose (S4): as written writes nothing; past two
        // octaves, or an unknown word after it, is refused.
        assert!(!to_text(&full_tracks_plain()).contains("transpose"));
        for bad in [
            "transpose 25",
            "transpose -25",
            "transpose 3 scale",
            "transpose x",
        ] {
            let text = format!("{FORMAT}\ntrack Bass\ndest 0\n{bad}\n");
            assert!(from_text(&text).is_err(), "{bad}");
        }
    }

    /// A song's tempo points (tempo ramps): written in order with their
    /// ramps, read back the same; a newer word after one is skipped; one
    /// out of range, out of order or too near another refuses the part.
    #[test]
    fn a_songs_tempo_points_round_trip() {
        let mut p = Project::new();
        assert!(!to_text(&p).contains("tempo"));
        let a = &mut p.arrangement;
        a.set_tempo(0, 92.0, None).unwrap();
        a.set_tempo(15_360, 140.5, Some(true)).unwrap();
        a.set_tempo(19_200, 100.0, None).unwrap();
        let text = to_text(&p);
        assert!(text.contains("tempo 0 92\ntempo 15360 140.5 ramp\ntempo 19200 100\n"));
        assert_eq!(from_text(&text).unwrap(), p);
        let newer = format!("{FORMAT}\ntempo 0 92 ramp curve=s\ntempo 960 120\n");
        let read = from_text(&newer).unwrap();
        assert_eq!(read.arrangement.tempo.len(), 2);
        assert!(read.arrangement.tempo[0].ramp);
        for bad in [
            "tempo x 90",
            "tempo 0",
            "tempo 0 500",
            "tempo -240 90",
            "tempo 480 90\ntempo 0 100",
            "tempo 0 90\ntempo 100 100",
        ] {
            assert!(from_text(&format!("{FORMAT}\n{bad}\n")).is_err(), "{bad}");
        }
    }

    /// Three plain tracks: nothing transposed, nothing following.
    fn full_tracks_plain() -> Project {
        let mut p = Project::new();
        for i in 0..3 {
            p.tracks.push(Track::new("t", i));
        }
        p
    }

    #[test]
    fn a_project_of_128_tracks_reads_back_and_one_more_is_refused() {
        let mut p = Project::new();
        for i in 0..MAX_TRACKS {
            p.tracks
                .push(Track::new(&format!("Track {}", i + 1), i as u16));
        }
        p.tracks[127].slots[3] = Some(Clip::new("Last", 480));
        // Scene mutes reach the last track; the text is a plain number,
        // as before 128 tracks, so older projects read the same.
        p.scene_mut(1).unwrap().mutes = Some(1 << 127 | 0b101);
        p.check().unwrap();
        let text = to_text(&p);
        assert_eq!(from_text(&text).unwrap(), p);
        let old = to_text(&full());
        assert!(old.contains("mutes 5\n"));
        assert_eq!(from_text(&old).unwrap().scenes[2].mutes, Some(5));
        let more = text.replace("scene 0", "track Track 129\ndest 128\nscene 0");
        assert!(from_text(&more).is_err(), "129 tracks");
    }

    /// Composing tools S2.5: a row's Harmony line reads back span by span
    /// (yours, heard, suggested and no clear chord), a newer word after a
    /// chord line or a newer line in the scene is skipped, an older build
    /// skips the lines (a plain scene's text is as before), and a chord
    /// that doesn't read refuses the part.
    #[test]
    fn a_rows_chords_read_back_and_older_builds_skip_them() {
        use mpfree_context::chord::{Chord, ChordAnswer, ChordSpan, ChordTimeline, Heard, Quality};
        let bar = 4 * 960;
        let mut p = full();
        let plain = to_text(&p);
        assert!(!plain.contains("\nchord "), "{plain}");
        let line = ChordTimeline::new(vec![
            ChordSpan::new(
                0,
                bar,
                ChordAnswer::Chord(Chord::new(0, Quality::Minor7)),
                Heard::Heard,
            ),
            ChordSpan::new(
                bar,
                bar / 2,
                ChordAnswer::Chord(Chord::new(8, Quality::Major)),
                Heard::Set,
            ),
            ChordSpan::new(
                bar + bar / 2,
                bar / 2,
                ChordAnswer::NoClearChord,
                Heard::Heard,
            ),
            ChordSpan::new(
                2 * bar,
                bar,
                ChordAnswer::Chord(Chord::new(10, Quality::Dominant7)),
                Heard::Suggested,
            ),
        ])
        .unwrap();
        p.scene_mut(2).unwrap().chords = line.clone();
        let text = to_text(&p);
        assert!(text.contains("chord 3840 0 m7 heard\nchord 1920 8 maj set\nchord 1920 none heard\nchord 3840 10 7 suggested\n"), "{text}");
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.scene(2).unwrap().chords, line);
        // A newer word on a chord line, and a newer line among them.
        let newer = text
            .replace("chord 1920 8 maj set", "chord 1920 8 maj set glow")
            .replace(
                "chord 1920 none heard\n",
                "chord 1920 none heard\nchordfeel 3\n",
            );
        assert_eq!(from_text(&newer).unwrap(), p);
        // A build before S2.5 skips the lines: the row as it was.
        let older: String = text
            .lines()
            .filter(|l| !l.starts_with("chord "))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(older, plain);
        for (from, to) in [
            ("chord 3840 0 m7 heard", "chord 0 0 m7 heard"),
            ("chord 3840 0 m7 heard", "chord 3840 12 m7 heard"),
            ("chord 3840 0 m7 heard", "chord 3840 0 m9 heard"),
            ("chord 3840 0 m7 heard", "chord 3840 0 m7 yours"),
            ("chord 3840 0 m7 heard", "chord 3840 0 m7"),
            ("chord 1920 none heard", "chord 1920 none"),
            ("chord 3840 0 m7 heard", "chord 99999999 0 m7 heard"),
        ] {
            assert!(from_text(&text.replace(from, to)).is_err(), "{to}");
        }
        // Outside a scene it says nothing, and is skipped as any line a
        // track doesn't know.
        let stray = text.replacen("dest 0\n", "dest 0\nchord 3840 0 m7 heard\n", 1);
        assert_eq!(from_text(&stray).unwrap(), p);
    }

    #[test]
    fn unknown_lines_are_skipped_and_bad_ones_refuse_the_part() {
        let text = to_text(&full());
        let newer = text.replace("dest 0\n", "dest 0\nsparkle 7 9\n");
        assert_eq!(from_text(&newer).unwrap(), full());
        assert!(from_text("mpfree-clips 9\n").is_err());
        assert!(from_text("").is_err());
        // A note past the clip's end.
        let past = text.replace("note 960 120 38", "note 99999 120 38");
        assert!(from_text(&past).is_err());
        // A clip that never ends.
        let cut = &text[..text.find("end\n").unwrap()];
        assert!(from_text(cut).is_err());
        // A placement on a track that doesn't exist.
        let off = text.replace("place 0 0 7680", "place 9 0 7680");
        assert!(from_text(&off).is_err());
        // Numbers that don't fit.
        let big = text.replace("rectouch 0", "rectouch 2");
        assert!(from_text(&big).is_err());
        let coarse = text.replace("recquant 160", "recquant 99999");
        assert!(from_text(&coarse).is_err());
        // A MIDI effect past the last place, twice in one, out of range,
        // or one this build doesn't have.
        assert!(text.contains("notefx 1 2 on chord shape=major"));
        for (from, to) in [
            ("notefx 1 2 on", "notefx 8 2 on"),
            ("notefx 1 2 on", "notefx 0 2 on"),
            // An id of none, or another effect's on the track.
            ("notefx 1 2 on", "notefx 1 0 on"),
            ("notefx 1 2 on", "notefx 1 4 on"),
            ("notefx 1 2 on", "notefx 1 on"),
            ("notearp 2", "notearp 9"),
            ("notefx 1 2 on chord", "notefx 1 2 on sparkle"),
            ("vel=100", "vel=101"),
        ] {
            assert!(from_text(&text.replace(from, to)).is_err(), "{to}");
        }
        // A setting this build doesn't know is skipped.
        let newer = text.replace("notefx 1 2 on chord", "notefx 1 2 on chord glow=3");
        assert_eq!(from_text(&newer).unwrap(), full());
        let nan = text.replace("lock 480 36 pad36.4 0.1", "lock 480 36 pad36.4 NaN");
        assert!(from_text(&nan).is_err());
        // A clip's program change: past 127, a bank past 16383, or junk.
        assert!(text.contains("program 4 bank 300\n"));
        let no_bank = from_text(&text.replace("program 4 bank 300", "program 4")).unwrap();
        let first = &no_bank.tracks[0].slots[0].as_ref().unwrap().program;
        assert_eq!(first.map(|p| (p.program, p.bank)), Some((4, None)));
        for bad in [
            "program 128",
            "program 4 bank 16384",
            "program 4 300",
            "program",
        ] {
            let t = text.replace("program 4 bank 300", bad);
            assert!(from_text(&t).is_err(), "{bad}");
        }
    }

    /// What a clip's notes stand for (step 5c): `holds notes` reads back;
    /// none is hits, as every clip saved before, and so is a newer build's
    /// word; a clip of hits writes no line, so its text is as before; a
    /// line with no word refuses the part.
    #[test]
    fn a_clip_of_notes_reads_back_and_one_of_hits_saves_as_before() {
        use crate::Holds;
        let text = to_text(&full());
        assert!(text.contains("direction pingpong\nholds notes\n"), "{text}");
        let holds = |t: &str| {
            from_text(t).unwrap().tracks[0].slots[0]
                .as_ref()
                .unwrap()
                .holds
        };
        assert_eq!(holds(&text), Holds::Notes);
        // As hits, without the scale a clip of pad hits doesn't take.
        let hits = text
            .replace("holds notes\n", "")
            .replace("scale D 0 2 3 5 7 9 10\n", "");
        assert_eq!(holds(&hits), Holds::Hits);
        assert_eq!(
            holds(&text.replace("holds notes", "holds hits")),
            Holds::Hits
        );
        assert_eq!(
            holds(&text.replace("holds notes", "holds chords")),
            Holds::Hits,
            "a newer build's word"
        );
        assert_eq!(to_text(&from_text(&hits).unwrap()), hits, "hits: no line");
        assert!(from_text(&text.replace("holds notes", "holds")).is_err());
        // Every other clip holds hits.
        let p = from_text(&text).unwrap();
        let notes = p
            .tracks
            .iter()
            .flat_map(|t| t.slots.iter())
            .filter(|(_, c)| c.holds == Holds::Notes)
            .count();
        assert_eq!(notes, 1);
    }

    /// A clip's play direction (S6): read back; none is forward, and so
    /// is a newer build's word; a line with no word refuses the part.
    #[test]
    fn a_clips_direction_reads_back() {
        let text = to_text(&full());
        assert!(
            text.contains("program 4 bank 300\ndirection pingpong\n"),
            "{text}"
        );
        let dir = |t: &str| {
            from_text(t).unwrap().tracks[0].slots[0]
                .as_ref()
                .unwrap()
                .direction
        };
        assert_eq!(dir(&text), crate::Direction::PingPong);
        for d in crate::Direction::ALL {
            let t = text.replace("direction pingpong\n", &format!("direction {}\n", d.word()));
            assert_eq!(dir(&t), d);
        }
        assert_eq!(
            dir(&text.replace("direction pingpong\n", "")),
            crate::Direction::Forward
        );
        assert!(
            !to_text(&from_text(&text.replace("direction pingpong\n", "")).unwrap())
                .contains("direction")
        );
        assert_eq!(
            dir(&text.replace("direction pingpong", "direction sideways")),
            crate::Direction::Forward
        );
        assert!(from_text(&text.replace("direction pingpong", "direction")).is_err());
    }

    /// A clip's step size (refactor D1): read back by name; none is 1/16,
    /// and so is a size this build doesn't know; a line with no size
    /// refuses the part.
    #[test]
    fn a_clips_step_size_reads_back() {
        let text = to_text(&full());
        assert!(text.contains("holds notes\nstep 1/8T\n"), "{text}");
        let step = |t: &str| {
            from_text(t).unwrap().tracks[0].slots[0]
                .as_ref()
                .unwrap()
                .step
        };
        assert_eq!(step(&text), 320);
        for size in crate::steps::SIZES {
            let name = crate::steps::size_name(size).unwrap();
            let t = text.replace("step 1/8T\n", &format!("step {name}\n"));
            assert_eq!(step(&t), size, "{name}");
            let again = to_text(&from_text(&t).unwrap());
            assert_eq!(
                again.contains("\nstep "),
                size != crate::steps::DEFAULT_SIZE,
                "{name}"
            );
        }
        assert_eq!(step(&text.replace("step 1/8T\n", "")), 240);
        assert_eq!(step(&text.replace("step 1/8T", "step 1/7")), 240);
        assert!(from_text(&text.replace("step 1/8T", "step")).is_err());
    }

    /// What a clip's instrument locks were made for (refactor F1) reads
    /// back, names with spaces and all; a clip without has no lines; an
    /// older file without them reads untagged; a name line with no
    /// `madefor` before it, or no number, refuses the part.
    #[test]
    fn what_a_clips_locks_were_made_for_reads_back() {
        use crate::inst::Inst;
        use mpfree_param::OnTrack;
        let mut p = full();
        let c = p.tracks[0].slots[0].as_mut().unwrap();
        c.locks
            .push(Lock::new(0, None, RelAddr::new(OnTrack::Inst, 3), 0.5));
        c.made_for = Some(Inst {
            node: "mpfree.poly".into(),
            name: "Poly synth".into(),
            params: vec![(3, "Filter cutoff".into())],
        });
        let text = to_text(&p);
        assert!(
            text.contains("madefor mpfree.poly Poly synth\nmadename 3 Filter cutoff\n"),
            "{text}"
        );
        let back = from_text(&text).unwrap();
        assert_eq!(back.tracks[0].slots[0], p.tracks[0].slots[0]);
        let old = text
            .replace("madefor mpfree.poly Poly synth\n", "")
            .replace("madename 3 Filter cutoff\n", "");
        assert_eq!(
            from_text(&old).unwrap().tracks[0].slots[0]
                .as_ref()
                .unwrap()
                .made_for,
            None
        );
        assert!(!to_text(&full()).contains("madefor"));
        assert!(from_text(&text.replace("madefor mpfree.poly Poly synth\n", "")).is_err());
        assert!(from_text(&text.replace("madename 3 ", "madename x ")).is_err());
    }

    /// A clip's scale (piano roll plan 2B.1): its root's name and its
    /// notes, read back as written, the notes coming down too when they
    /// differ, and saved again the same byte for byte; none is Off.
    #[test]
    fn a_clips_scale_reads_back() {
        use crate::Scale;
        let text = to_text(&full());
        assert!(
            text.contains("step 1/8T\nscale D 0 2 3 5 7 9 10\n"),
            "{text}"
        );
        let scale = |t: &str| {
            from_text(t).unwrap().tracks[0].slots[0]
                .as_ref()
                .unwrap()
                .scale
        };
        assert_eq!(scale(&text), Some(Scale::new(2, mpfree_scale::DORIAN)));
        let with = |k: Scale| {
            let mut p = full();
            p.tracks[0].slots[0].as_mut().unwrap().scale = Some(k);
            to_text(&p)
        };
        // Every root of every built-in scale, and the fewest notes: the
        // root alone, both ways or coming down.
        let mut all: Vec<Scale> = (0..12)
            .flat_map(|r| mpfree_scale::SCALES.iter().map(move |d| Scale::of(r, d)))
            .collect();
        all.extend([Scale::new(0, 1), Scale::with_down(0, 0b101, 1)]);
        for k in all {
            let t = with(k);
            assert_eq!(scale(&t), Some(k), "{t}");
            assert_eq!(to_text(&from_text(&t).unwrap()), t, "{k:?}");
        }
        let classical = mpfree_scale::by_name("Mel. minor classical").unwrap();
        assert!(with(Scale::of(9, classical)).contains("scale A 0 2 3 5 7 9 11 / 0 2 3 5 7 8 10\n"));
        assert!(with(Scale::new(0, 1)).contains("\nscale C 0\n"));
        assert!(with(Scale::with_down(0, 0b101, 1)).contains("\nscale C 0 2 / 0\n"));
        let off = text.replace("scale D 0 2 3 5 7 9 10\n", "");
        assert_eq!(scale(&off), None);
        assert!(!to_text(&from_text(&off).unwrap()).contains("\nscale "));
    }

    /// A `scale` line is read wherever it is in a clip's body, a song
    /// clip's too, the last of two winning; a root this build doesn't
    /// name reads as Off, as does a line on a clip of pad hits (which the
    /// writer never writes); notes not written as the writer writes them
    /// refuse the part.
    #[test]
    fn a_scale_line_is_read_as_written_or_as_off() {
        use crate::Scale;
        let text = to_text(&full());
        let line = "scale D 0 2 3 5 7 9 10\n";
        let dorian = Some(Scale::new(2, mpfree_scale::DORIAN));
        let (slot, song) = text.split_at(text.find("songclip").unwrap());
        assert!(slot.contains(line) && song.contains(line), "{text}");
        let scales = |t: &str| {
            let p = from_text(t).unwrap();
            let own = p.arrangement.clips.iter().next().unwrap().scale;
            (p.tracks[0].slots[0].as_ref().unwrap().scale, own)
        };
        // Last in the bodies (just before each `end`), and twice.
        let mut moved = String::new();
        for body in text.split_inclusive("\nend\n") {
            if body.contains(line) {
                moved += &body.strip_suffix("end\n").unwrap().replacen(line, "", 1);
                moved += line;
                moved += "end\n";
            } else {
                moved += body;
            }
        }
        assert_eq!(moved.matches(line).count(), 2, "{moved}");
        assert_eq!(scales(&moved), (dorian, dorian));
        let twice = text.replacen(line, &format!("scale A 0 3 7\n{line}"), 1);
        assert_eq!(scales(&twice), (dorian, dorian), "the last wins");
        let twice = text.replacen(line, &format!("{line}scale A 0 3 7\n"), 1);
        assert_eq!(scales(&twice).0, Some(Scale::new(9, 0b1000_1001)));
        // A root this build doesn't name: Off, the part read.
        for root in ["Db 0 3 7", "key", "d 0 2", "H 0 2 4", "c# 0 3"] {
            let t = text.replacen(line, &format!("scale {root}\n"), 1);
            assert_eq!(scales(&t), (None, dorian), "{root}");
        }
        // On a clip of pad hits: Off; and never written for one.
        let hits = text.replacen("holds notes\n", "", 1);
        assert_eq!(scales(&hits), (None, dorian));
        let slot_text = |p: &Project| {
            let t = to_text(p);
            t[..t.find("songclip").unwrap()].to_string()
        };
        let mut p = full();
        p.tracks[0].slots[0].as_mut().unwrap().holds = crate::Holds::Hits;
        assert!(!slot_text(&p).contains("\nscale "));
        // Nor a scale no scale could be.
        let c = p.tracks[0].slots[0].as_mut().unwrap();
        c.holds = crate::Holds::Notes;
        c.scale = Some(Scale {
            root: 14,
            ..Scale::new(0, mpfree_scale::MAJOR)
        });
        assert!(!slot_text(&p).contains("\nscale "));
        // Notes not as the writer writes them refuse the part: none, a
        // first note not 0 (`1 4 7` is not degrees), past 11, falling,
        // twice, another way of writing a number, a degree, a `/` with
        // a side empty, two of them, or the notes down not from 0.
        for odd in [
            "D",
            "",
            "D 0 2 x",
            "D 0 2 12",
            "D 1 4 7",
            "D 0 4 2",
            "D 0 2 2",
            "D 0 03 7",
            "D 0 +3",
            "D 0 b3",
            "D 0 2 /",
            "D / 0 2",
            "D 0 2 / 0 / 0",
            "D 0 2 / 2",
        ] {
            let t = text.replacen(line, &format!("scale {odd}\n"), 1);
            assert!(from_text(&t).is_err(), "{odd}");
        }
        // Spaces between the words are as one.
        let t = text.replacen(line, "scale D  0 2   3 5 7 9 10 \n", 1);
        assert_eq!(scales(&t), (dorian, dorian));
    }

    /// A mutated clip keeps its original (S6), lanes and all, read back
    /// whole; an older build skips its lines and keeps the variation; a
    /// broken original refuses the part.
    #[test]
    fn only_the_pressure_a_note_names_is_saved() {
        let run = |v: u8| -> Vec<TouchPoint> {
            (0..4)
                .map(|k| TouchPoint {
                    at: k * 10,
                    value: v + k as u8,
                })
                .collect()
        };
        let mut c = Clip::new("c", 3840);
        let mut notes = Vec::new();
        for (i, v) in [10u8, 50, 90].into_iter().enumerate() {
            let touch = c.add_touch(&run(v)).unwrap();
            let n = Note {
                touch,
                ..Note::new(i as Tick * 960, 240, 36, 100)
            };
            c.add_note(n).unwrap();
            notes.push(n);
        }
        // The middle note taken out: its pressure stays, named by nothing.
        c.notes.retain(|n| n.tick != 960);
        let saved = |c: &Clip| {
            let mut p = Project::new();
            p.tracks.push(Track::new("Drums", 0));
            p.tracks[0].slots[0] = Some(c.clone());
            let text = to_text(&p);
            let back = from_text(&text).unwrap();
            (text, back.tracks[0].slots[0].clone().unwrap())
        };
        let (text, back) = saved(&c);
        assert!(
            text.contains("touch 0:10 10:11 20:12 30:13 0:90 10:91 20:92 30:93\n"),
            "{text}"
        );
        assert_eq!(back.touch.len(), 8);
        for (n, b) in c.notes.iter().zip(&back.notes) {
            assert_eq!(back.touch_of(b), c.touch_of(n));
        }
        assert_eq!(back.notes[1].touch.first, 4, "renumbered");
        // A note Restore would bring back keeps its pressure too.
        c.original = Some(Box::new(crate::Original {
            length: 3840,
            notes: notes.clone(),
            locks: Vec::new(),
            moves: Moves::new(),
            variation: 1,
        }));
        let (_, back) = saved(&c);
        assert_eq!(back.touch, c.touch);
        assert_eq!(back, c);
    }

    #[test]
    fn a_mutated_clips_original_reads_back() {
        let mut p = Project::new();
        p.tracks.push(Track::new("Drums", 0));
        let mut c = full().tracks[0].slots[0].clone().unwrap();
        c.notes[1].on = true;
        let mut v = c
            .mutated(9, crate::Amount::More, crate::Pitches::Pads)
            .unwrap();
        // Edited since: shorter, its lanes gone.
        v.length = 3840;
        v.moves = Moves::new();
        v.check().unwrap();
        p.tracks[0].slots[3] = Some(v.clone());
        p.give_clip_ids();
        let mut own = v.copied();
        own.id = p.new_clip_id();
        p.arrangement
            .place(Placement::new(0, own.id, 0, 3840))
            .unwrap();
        p.arrangement.clips.keep(own).unwrap();
        let text = to_text(&p);
        assert!(
            text.contains("\noriginal 7680 1\noriginal note 0 240 36 "),
            "{text}"
        );
        assert!(text.contains("\noriginal lane t:"), "{text}");
        assert!(text.contains("\noriginal point 100 0.75 s\n"), "{text}");
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        let r = back.tracks[0].slots[3]
            .as_ref()
            .unwrap()
            .restored()
            .unwrap();
        assert_eq!((r.length, &r.notes, &r.moves), (7680, &c.notes, &c.moves));
        // An older build: the variation, with no original.
        let older: String = text
            .lines()
            .filter(|l| !l.starts_with("original"))
            .map(|l| format!("{l}\n"))
            .collect();
        let o = from_text(&older).unwrap();
        let w = o.tracks[0].slots[3].as_ref().unwrap();
        assert_eq!((w.original.as_ref(), &w.notes), (None, &v.notes));
        // Broken: a note before its head, a bad note, a second head.
        let head = "original 7680 1\n";
        let swapped = text.replacen(head, "", 1).replacen(
            "original lane",
            &format!("{head}original lane"),
            1,
        );
        assert!(from_text(&swapped).is_err());
        assert!(from_text(&text.replacen(
            "original note 0 240 36 ",
            "original note 0 240 36 0 ",
            1
        ))
        .is_err());
        assert!(from_text(&text.replacen(head, &format!("{head}{head}"), 1)).is_err());
        assert!(from_text(&text.replacen(head, "original 7680\n", 1)).is_err());
    }

    /// The Arrange refactor's 5.2: a scene's Keep playing tracks are a
    /// `keep` line after its mutes, written only when it keeps any, so a
    /// project with none saves as before.
    #[test]
    fn a_scenes_keep_playing_tracks_read_back() {
        let mut p = full();
        assert!(!to_text(&p).contains("keep"), "none: no line");
        let sc = p.scene_mut(2).unwrap();
        sc.set_keep(0, true).unwrap();
        sc.set_keep(127, true).unwrap();
        assert!(sc.set_keep(128, true).is_err());
        let text = to_text(&p);
        assert!(
            text.contains(&format!("mutes 5\nkeep {}\n", 1u128 << 127 | 1)),
            "{text}"
        );
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        assert!(back.scenes[2].keeps(0) && back.scenes[2].keeps(127));
        assert!(!back.scenes[2].keeps(1));
        // Out of place, or not a number: the part is refused.
        for bad in ["keep x", "keep", "keep -1"] {
            let t = text.replacen(&format!("keep {}", 1u128 << 127 | 1), bad, 1);
            assert!(from_text(&t).is_err(), "{bad}");
        }
    }

    /// The Arrange refactor's 5.2b: a scene's tempo is a `bpm` line after
    /// its `keep` line, to 0.1 BPM, written only when it sets one.
    #[test]
    fn a_scenes_tempo_reads_back() {
        let mut p = full();
        assert!(!to_text(&p).contains("\nbpm "), "none: no line");
        p.scene_mut(2).unwrap().set_keep(1, true).unwrap();
        p.scene_mut(2).unwrap().set_bpm(Some(128.5)).unwrap();
        p.scene_mut(0).unwrap().set_bpm(Some(90.0)).unwrap();
        let text = to_text(&p);
        assert!(text.contains("keep 2\nbpm 128.5\n"), "{text}");
        assert!(text.contains("bpm 90.0\n"), "{text}");
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.scenes[2].bpm(), Some(128.5));
        // A song tempo point after the scenes is still the song's.
        let mut q = p.clone();
        q.arrangement.set_tempo(0, 100.0, None).unwrap();
        let back = from_text(&to_text(&q)).unwrap();
        assert_eq!(back, q);
        assert_eq!(back.arrangement.tempo.len(), 1);
        // Out of range, finer than 0.1 or not a number: the part is refused.
        for bad in ["bpm 29.9", "bpm 300.1", "bpm 128.55", "bpm x", "bpm"] {
            let t = text.replacen("bpm 128.5", bad, 1);
            assert!(from_text(&t).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_scenes_programs_read_back_in_order_and_bad_ones_refuse_the_part() {
        let text = to_text(&full());
        assert!(
            text.contains("value t1.mix.0 -3\nprogram 0 12 bank 3\nprogram 2 5\n"),
            "{text}"
        );
        let sc = &from_text(&text).unwrap().scenes[2];
        assert_eq!(
            sc.program(0).map(|p| (p.program, p.bank)),
            Some((12, Some(3)))
        );
        assert_eq!(sc.program(2).map(|p| (p.program, p.bank)), Some((5, None)));
        assert_eq!(sc.program(1), None);
        // Written out of order, they still read back in order of track.
        let swapped = text.replace(
            "program 0 12 bank 3\nprogram 2 5\n",
            "program 2 5\nprogram 0 12 bank 3\n",
        );
        assert_eq!(from_text(&swapped).unwrap(), full());
        // A track twice, past the last track, a program out of range, junk.
        for bad in [
            "program 0 12 bank 3\nprogram 0 7",
            "program 128 12 bank 3",
            "program 0 128 bank 3",
            "program 0 12 bank 16384",
            "program 0 12 3",
            "program 0",
            "program x 12",
        ] {
            let t = text.replace("program 0 12 bank 3", bad);
            assert!(from_text(&t).is_err(), "{bad}");
        }
        // Before any scene a `program` line is a stray one, as before.
        let stray = text.replacen("mpfree-clips 1\n", "mpfree-clips 1\nprogram 0 4\n", 1);
        assert_eq!(from_text(&stray).unwrap(), full());
    }

    #[test]
    fn a_steps_own_settings_read_back_and_older_notes_take_the_defaults() {
        let text = to_text(&full());
        assert!(text.contains(" ramp:-40 slide\n"), "{text}");
        assert!(text.contains(" off tie\n"), "{text}");
        let note = |t: &str| {
            let p = from_text(t).unwrap();
            p.tracks[0].slots[0].as_ref().unwrap().notes[1]
        };
        // An older file's note: on, no ramp, its own attack.
        let old = text.replace(" off tie\n", "\n");
        let n = note(&old);
        assert!(n.on);
        assert_eq!((n.ramp, n.join), (0, crate::Join::Attack));
        // A newer build's word is skipped; the ones this build knows stay.
        let newer = note(&text.replace(" off tie\n", " off sparkle tie\n"));
        assert!(!newer.on);
        assert_eq!(newer.join, crate::Join::Tie);
        // A ramp out of range, or not a number, refuses the part.
        for bad in ["ramp:127", "ramp:-127", "ramp:999", "ramp:x", "ramp:"] {
            let t = text.replace("ramp:-40", bad);
            assert!(from_text(&t).is_err(), "{bad}");
        }
    }

    /// A note that plays as heard (what a live tool played) is written
    /// with `heard` and reads back so; a note without it doesn't; and an
    /// older build's reading skips the word, so the note opens.
    #[test]
    fn a_note_that_plays_as_heard_reads_back() {
        let mut p = Project::new();
        p.tracks.push(Track::new("lead", 0));
        let mut c = Clip::new("phrase", 3840);
        c.holds = crate::Holds::Notes;
        c.add_note(Note::new(0, 240, 60, 100)).unwrap();
        c.add_note(Note {
            heard: true,
            ..Note::new(480, 240, 63, 90)
        })
        .unwrap();
        p.tracks[0].slots[0] = Some(c);
        let text = to_text(&p);
        assert_eq!(text.matches(" heard\n").count(), 1, "{text}");
        let back = from_text(&text).unwrap();
        let notes = &back.tracks[0].slots[0].as_ref().unwrap().notes;
        assert_eq!(
            notes.iter().map(|n| (n.note, n.heard)).collect::<Vec<_>>(),
            [(60, false), (63, true)]
        );
        assert_eq!(back, p);
    }

    /// Trigger groups: `group:<n>` round-trips and is written only when
    /// set; a note without it reads 0; a number out of range, a trigger
    /// with two chances and a clip of pad hits with groups are refused.
    #[test]
    fn trigger_groups_read_back_and_broken_ones_are_refused() {
        let mut p = Project::new();
        p.tracks.push(Track::new("synth", 0));
        let mut c = Clip::new("chords", 3840);
        c.holds = crate::Holds::Notes;
        for pitch in [60, 64, 67] {
            c.add_note(Note {
                chance: 50,
                group: 2,
                ..Note::new(0, 240, pitch, 100)
            })
            .unwrap();
        }
        c.add_note(Note::new(480, 240, 72, 90)).unwrap();
        p.put_new_clip(0, 0, c).unwrap();
        let text = to_text(&p);
        assert_eq!(text.matches(" group:2").count(), 3, "{text}");
        assert!(!text.contains("group:0"), "{text}");
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        let notes = |t: &str| {
            from_text(t).unwrap().tracks[0].slots[0]
                .clone()
                .unwrap()
                .notes
        };
        // Without the word: 0, each note on its own.
        assert!(notes(&text.replace(" group:2", ""))
            .iter()
            .all(|n| n.group == 0));
        for bad in ["group:256", "group:x", "group:-1", "group:"] {
            assert!(
                from_text(&text.replacen("group:2", bad, 1)).is_err(),
                "{bad}"
            );
        }
        // One note of the trigger at another chance.
        let mixed = text.replacen(" 60 100 50 ", " 60 100 75 ", 1);
        assert_ne!(mixed, text);
        assert!(from_text(&mixed).is_err(), "{mixed}");
        // A clip of pad hits with a group.
        let mut hits = p.clone();
        let c = hits.tracks[0].slots[0].as_mut().unwrap();
        c.holds = crate::Holds::Hits;
        assert!(from_text(&to_text(&hits)).is_err());
    }

    /// A Loop track's lines, from before loops played on audio tracks
    /// (phase 4e.5), are refused, the track's or a cell's: old projects
    /// aren't converted.
    #[test]
    fn a_loop_tracks_lines_are_refused() {
        let mut p = full();
        let mut t = Track::new("Loops A", 3);
        t.slots[0] = Some(Clip::new("Loop 1", 7680));
        p.tracks.push(t);
        let text = to_text(&p);
        assert!(from_text(&text).is_ok());
        let refused = Err(LOOP_TRACKS.to_string());
        let track = text.replace("track Loops A\n", "track Loops A\nloops line\n");
        assert_ne!(track, text);
        assert_eq!(from_text(&track), refused);
        let cell = text.replace("clip 0 7680 Loop 1\n", "clip 0 7680 Loop 1\nloop 0\n");
        assert_ne!(cell, text);
        assert_eq!(from_text(&cell), refused);
    }

    /// The audio tracks rethink, phase 1: an audio track is saved as a
    /// track with an `audio` line, and the part is then `mpfree-clips 3`;
    /// with none it stays `mpfree-clips 2`. A note clip, or a note
    /// clip's song block, on an audio track is refused.
    #[test]
    fn audio_tracks_read_back_in_a_part_of_their_own_format() {
        let mut p = full();
        assert!(to_text(&p).starts_with("mpfree-clips 2\n"));
        let mut a = Track::new_audio("Vocal", 5);
        a.id = crate::TrackId(p.next_track.max(1));
        p.next_track = a.id.0 + 1;
        p.tracks.insert(1, a);
        p.check().unwrap();
        let text = to_text(&p);
        assert!(text.starts_with("mpfree-clips 3\n"), "{text}");
        assert!(text.contains("track Vocal\nid "), "{text}");
        assert!(text.contains("rectouch 1\naudio\n"), "{text}");
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        assert!(back.tracks[1].is_audio() && !back.tracks[1].plays_notes());
        // A note clip in an audio track's cell, or its block on its lane.
        let mut cell = p.clone();
        cell.tracks[1].slots[0] = Some(Clip::new("Beat", 3840));
        assert_eq!(cell.check(), Err(crate::ModelError::AudioTrack));
        assert!(from_text(&to_text(&cell)).is_err());
        let mut placed = p.clone();
        placed.arrangement.placements.clear();
        placed.arrangement.clips = Default::default();
        let id = placed.tracks[0].slots.clips().next().map(|c| c.id).unwrap();
        placed
            .arrangement
            .placements
            .push(Placement::new(1, id, 0, 3840));
        assert_eq!(placed.check(), Err(crate::ModelError::AudioTrack));
    }

    /// An audio clip (phase 2) reads back exactly, its regions' ids,
    /// fades, cut counts and place between frames included (that written
    /// only when not 0); one out of place or out of range is refused.
    #[test]
    fn audio_clips_read_back_and_bad_ones_are_refused() {
        use crate::{AudioClip, ClipRegion, RecId};
        let mut p = full();
        let mut a = Track::new_audio("Vocal", 5);
        a.id = crate::TrackId(p.next_track.max(1));
        p.next_track = a.id.0 + 1;
        let rec = RecId(0x5b2f_0d9c_41e8_a776_3c0f_12ab_9e4d_8c01);
        let mut clip = Clip::new("Hook", 7680);
        let mut audio = AudioClip::of(rec, 1200, 90_000, 3840, 120.5);
        audio.regions[0].fade_in = 300;
        audio.regions.push(ClipRegion {
            gain: 0.5,
            fade_out: 64,
            into: 22_050,
            left: 7,
            ..ClipRegion::new(3840, 7680, RecId(3), -40)
        });
        audio.regions[1].phase = -0.25;
        audio.gain = 0.75;
        clip.audio = Some(audio);
        clip.once = true;
        a.slots[2] = Some(clip);
        p.tracks.insert(1, a);
        p.check().unwrap();
        let text = to_text(&p);
        assert!(
            text.contains(
                "clip 2 7680 Hook\nonce\naudioclip 120.5 0.75 90000\n\
                 region 0 3840 5b2f0d9c41e8a7763c0f12ab9e4d8c01 1200 1 300 0 0 0\n\
                 region 3840 7680 00000000000000000000000000000003 -40 0.5 0 64 22050 7 -0.25\nend\n"
            ),
            "{text}"
        );
        assert_eq!(from_text(&text).unwrap(), p);
        // Out of place: a region with no audioclip line before it, two
        // audioclip lines, an id that isn't 32 hex digits, an audio clip
        // on a note track, a note clip on an audio track, an audio clip
        // that also holds a note, and one whose regions overlap.
        let refused = |t: String, why: &str| assert!(from_text(&t).is_err(), "{why}");
        refused(
            text.replace("audioclip 120.5 0.75 90000\n", ""),
            "no audioclip",
        );
        refused(
            text.replace(
                "audioclip 120.5 0.75 90000\n",
                "audioclip 120.5 0.75 90000\naudioclip 1 1 1\n",
            ),
            "two",
        );
        refused(
            text.replace("5b2f0d9c41e8a7763c0f12ab9e4d8c01", "5b2f"),
            "short id",
        );
        refused(
            text.replace("22050 7 -0.25", "22050 7 0.75"),
            "phase past half a frame",
        );
        // Following the tempo (phase 5): its words read back, on a region
        // on a frame (no phase) and one between frames; a bad word or a
        // tempo MPFree doesn't play is refused.
        let mut follows = p.clone();
        let a = follows.tracks[1].slots[2].as_mut().unwrap();
        let a = a.audio.as_mut().unwrap();
        a.set_follow(crate::FollowTempo::Stretch, true);
        a.regions[0].follow = crate::FollowTempo::Repitch;
        a.regions[0].keep_pitch = false;
        a.regions[1].bpm = 97.5;
        follows.check().unwrap();
        let t = to_text(&follows);
        assert!(
            t.contains(
                "region 0 3840 5b2f0d9c41e8a7763c0f12ab9e4d8c01 1200 1 300 0 0 0 follow=repitch\n\
                 region 3840 7680 00000000000000000000000000000003 -40 0.5 0 64 22050 7 -0.25 \
                 follow=stretch keep=pitch bpm=97.5\n"
            ),
            "{t}"
        );
        assert_eq!(from_text(&t).unwrap(), follows);
        assert!(!text.contains("follow="), "none when it doesn't follow");
        refused(t.replace("follow=repitch", "follow=fast"), "follow");
        refused(t.replace("keep=pitch", "keep=time"), "keep");
        refused(
            t.replace("bpm=97.5", "bpm=5"),
            "a tempo MPFree doesn't play",
        );
        refused(
            t.replace("bpm=97.5", "bpm=x"),
            "a tempo that isn't a number",
        );
        refused(t.replace(" -0.25 ", " -0.25 2 "), "a second number");
        // Slipped (phase 6.1): its `slip=` reads back; none when not.
        assert!(!t.contains("slip="), "none when it isn't slipped");
        let mut slipped = follows.clone();
        let a = slipped.tracks[1].slots[2].as_mut().unwrap();
        a.audio.as_mut().unwrap().regions[1].slip_by(-110.25);
        let t = to_text(&slipped);
        assert!(t.contains(" bpm=97.5 slip=-110.25\n"), "{t}");
        assert_eq!(from_text(&t).unwrap(), slipped);
        refused(
            t.replace("slip=-110.25", "slip=NaN"),
            "a slip that isn't a number",
        );
        // Played backwards (phase 6.1): its word reads back, with a phase
        // or with none before it.
        let mut back = slipped.clone();
        let a = back.tracks[1].slots[2].as_mut().unwrap();
        let rs = &mut a.audio.as_mut().unwrap().regions;
        rs[0].reverse = true;
        rs[1].reverse = true;
        let t = to_text(&back);
        assert!(t.contains(" slip=-110.25 reverse\n"), "{t}");
        assert_eq!(from_text(&t).unwrap(), back);
        let mut bare = p.clone();
        let a = bare.tracks[1].slots[2].as_mut().unwrap();
        a.audio.as_mut().unwrap().regions[0].reverse = true;
        let t = to_text(&bare);
        assert!(t.contains(" 1200 1 300 0 0 0 reverse\n"), "{t}");
        assert_eq!(from_text(&t).unwrap(), bare);
        let mut on_notes = p.clone();
        let c = on_notes.tracks[1].slots[2].take();
        on_notes.tracks[0].slots[5] = c;
        assert_eq!(on_notes.check(), Err(crate::ModelError::AudioTrack));
        let mut with_note = p.clone();
        let c = with_note.tracks[1].slots[2].as_mut().unwrap();
        c.notes.push(crate::Note::new(0, 240, 36, 100));
        assert_eq!(with_note.check(), Err(crate::ModelError::BadAudioClip));
        let mut overlap = p.clone();
        let c = overlap.tracks[1].slots[2].as_mut().unwrap();
        c.audio.as_mut().unwrap().regions[1].start = 3000;
        assert_eq!(overlap.check(), Err(crate::ModelError::BadAudioClip));
        refused(to_text(&overlap), "overlap");
    }

    /// Phase 4, step 4b: a loop cell on an audio track names its loop by
    /// its lasting id, reads back, and holds nothing else; a loop belongs
    /// to one track, its cells and its blocks alike.
    #[test]
    fn loop_cells_read_back_and_a_loop_keeps_to_one_track() {
        use crate::{AudioClip, LoopId, ModelError, Placement, RecId};
        let mut p = full();
        for (k, name) in ["Vocal", "Guitar"].into_iter().enumerate() {
            let mut a = Track::new_audio(name, 5 + k as u16);
            a.id = crate::TrackId(p.next_track.max(1));
            p.next_track = a.id.0 + 1;
            p.tracks.insert(1 + k, a);
        }
        let id = LoopId(0x0c41_77e2_9a0b_4d13_8e55_60f1_23ab_cd09);
        // Two rows of Vocal name one loop; Guitar has a take clip.
        p.tracks[1].slots[0] = Some(Clip::new_audio_loop(id, "Vox loop", 7680));
        p.tracks[1].slots[3] = Some(Clip::new_audio_loop(id, "Vox loop", 7680));
        let mut take = Clip::new("Riff", 3840);
        take.audio = Some(AudioClip::of(RecId(9), 0, 90_000, 3840, 120.0));
        p.tracks[2].slots[0] = Some(take);
        p.give_clip_ids();
        p.arrangement.placements.clear();
        p.arrangement.clips = Default::default();
        let mut block = Placement::of(&p.tracks, 1, 0, 3840, 15_360);
        block.offset = 1920;
        p.arrangement.place(block).unwrap();
        p.check().unwrap();
        assert_eq!(p.loop_track(id), Some(1));
        assert_eq!(p.loop_track(LoopId(5)), None);
        assert_eq!(p.loops_named(), [id]);
        assert_eq!(p.tracks[1].slots[0].as_ref().unwrap().loop_id(), Some(id));
        let text = to_text(&p);
        assert!(
            text.contains("loopclip 0c4177e29a0b4d138e5560f123abcd09\nend\n"),
            "{text}"
        );
        assert_eq!(from_text(&text).unwrap(), p);
        // The line: 32 hex digits, not 0, once.
        let refused = |t: String, why: &str| assert!(from_text(&t).is_err(), "{why}");
        let line = "loopclip 0c4177e29a0b4d138e5560f123abcd09\n";
        refused(text.replacen(line, "loopclip 0c41\n", 1), "short id");
        refused(
            text.replacen(line, "loopclip 0000000000000000000000000000000z\n", 1),
            "not hex",
        );
        refused(
            text.replacen(line, "loopclip 00000000000000000000000000000000\n", 1),
            "no loop",
        );
        refused(text.replacen(line, &format!("{line}{line}"), 1), "twice");
        // On a note track, with a note, with regions too, or with no loop.
        let mut on_notes = p.clone();
        let c = on_notes.tracks[1].slots[3].take();
        on_notes.tracks[0].slots[5] = c;
        assert_eq!(on_notes.check(), Err(ModelError::AudioTrack));
        let mut with_note = p.clone();
        let c = with_note.tracks[1].slots[3].as_mut().unwrap();
        c.notes.push(crate::Note::new(0, 240, 36, 100));
        assert_eq!(with_note.check(), Err(ModelError::BadLoop));
        let mut both = p.clone();
        let c = both.tracks[1].slots[3].as_mut().unwrap();
        c.audio = Some(AudioClip::of(RecId(9), 0, 90_000, 3840, 120.0));
        assert_eq!(both.check(), Err(ModelError::BadAudioClip));
        let mut none = p.clone();
        none.tracks[1].slots[3].as_mut().unwrap().loop_clip =
            Some(crate::LoopClip { id: LoopId::NONE });
        assert_eq!(none.check(), Err(ModelError::BadLoop));
        // One loop, one track: a cell of it on Guitar, or its block on
        // Guitar's lane, is refused; a copy with a loop of its own isn't.
        let mut two = p.clone();
        two.tracks[2].slots[4] = Some(Clip::new_audio_loop(id, "Vox loop", 7680));
        assert_eq!(two.check(), Err(ModelError::BadLoop));
        refused(to_text(&two), "two tracks");
        let mut lane = p.clone();
        lane.arrangement.placements[0].track = 2;
        assert_eq!(lane.check(), Err(ModelError::BadLoop));
        let mut copied = p.clone();
        copied.tracks[2].slots[4] = Some(Clip::new_audio_loop(LoopId(7), "Vox copy", 7680));
        copied.give_clip_ids();
        copied.check().unwrap();
        assert_eq!(copied.loops_named(), [id, LoopId(7)]);
        assert_eq!(copied.loop_track(LoopId(7)), Some(2));
        // Made the song's own, the block still names the loop on Vocal.
        let mut own = p.clone();
        own.make_unique(0).unwrap();
        own.check().unwrap();
        assert_eq!(
            own.arrangement.clips.iter().next().unwrap().loop_id(),
            Some(id)
        );
        assert_eq!(from_text(&to_text(&own)).unwrap(), own);
        let mut own_lane = own.clone();
        own_lane.arrangement.placements[0].track = 2;
        assert_eq!(own_lane.check(), Err(ModelError::BadLoop));
    }

    /// Phase 2, step 2d: an audio clip's block goes on an audio track's
    /// lane and reads back, as a cell's clip and as the song's own; never
    /// on a note track's, and a note clip's never on an audio track's. A
    /// block moves or copies to another audio track only.
    #[test]
    fn an_audio_clips_block_goes_on_audio_lanes_only_and_reads_back() {
        use crate::{AudioClip, Placement, RecId};
        let mut p = full();
        for (k, name) in ["Vocal", "Guitar"].into_iter().enumerate() {
            let mut a = Track::new_audio(name, 5 + k as u16);
            a.id = crate::TrackId(p.next_track.max(1));
            p.next_track = a.id.0 + 1;
            p.tracks.insert(1 + k, a);
        }
        let mut clip = Clip::new("Hook", 7680);
        clip.audio = Some(AudioClip::of(RecId(9), 0, 180_000, 7680, 120.0));
        p.tracks[1].slots[0] = Some(clip);
        p.give_clip_ids();
        p.arrangement.placements.clear();
        p.arrangement.clips = Default::default();
        let block = Placement::of(&p.tracks, 1, 0, 3840, 15_360);
        p.arrangement.place(block.clone()).unwrap();
        p.check().unwrap();
        assert_eq!(from_text(&to_text(&p)).unwrap(), p);
        // Made the song's own, it reads back too.
        let mut own = p.clone();
        own.make_unique(0).unwrap();
        own.check().unwrap();
        assert!(own.arrangement.clips.iter().all(|c| c.audio.is_some()));
        assert_eq!(from_text(&to_text(&own)).unwrap(), own);
        // On a note track's lane, refused; a note clip's block on an
        // audio track's, refused.
        let mut on_notes = p.clone();
        on_notes.arrangement.placements[0].track = 0;
        assert_eq!(on_notes.check(), Err(crate::ModelError::AudioTrack));
        assert!(from_text(&to_text(&on_notes)).is_err());
        let note = p.tracks[0].slots.clips().next().map(|c| c.id).unwrap();
        let mut note_on_audio = p.clone();
        note_on_audio.arrangement.placements[0].clip = note;
        assert_eq!(note_on_audio.check(), Err(crate::ModelError::AudioTrack));
        // Moved: onto Guitar it plays the same clip; onto a note track it
        // stays where it was.
        let mut moved = p.clone();
        let tracks = moved.tracks.clone();
        assert_eq!(
            moved.arrangement.move_placement(&tracks, 0, 0, 0, false),
            Err(crate::ModelError::AudioTrack)
        );
        assert_eq!(moved.arrangement.placements[0], block);
        let i = moved
            .arrangement
            .move_placement(&tracks, 0, 2, 0, true)
            .unwrap();
        assert_eq!(moved.arrangement.placements[i].track, 2);
        assert_eq!(moved.arrangement.placements[i].clip, block.clip);
        moved.check().unwrap();
    }

    /// Arrange 4b.1: a marker's section line (its passes, its scene with
    /// its pass, and changed in the song) and a linked list read back, in a part an
    /// older build doesn't open; plain markers write no line, and a part
    /// with neither keeps its format.
    #[test]
    fn a_linked_lists_sections_read_back_in_a_part_of_their_own_format() {
        let mut p = full();
        assert!(to_text(&p).starts_with("mpfree-clips 2\n"));
        p.arrangement.list.steps.clear();
        p.arrangement.list.linked = true;
        let from = |row, changed| {
            Some(FromScene {
                changed,
                ..FromScene::following(row, 3840)
            })
        };
        p.arrangement.markers = vec![
            Marker {
                scene: from(2, false),
                passes: 4,
                ..Marker::new(0, "Intro bit")
            },
            Marker::new(7680, "Break"),
            Marker {
                scene: from(0, true),
                ..Marker::new(11520, "Verse")
            },
            Marker {
                passes: 2,
                ..Marker::new(15360, "Outro")
            },
        ];
        p.check().unwrap();
        let text = to_text(&p);
        assert!(text.starts_with("mpfree-clips 4\n"), "{text}");
        for lines in [
            "marker 0 Intro bit\nsection 4 scene 2 pass 3840\nmarker 7680 Break\nmarker 11520 Verse\n",
            "section 1 scene 0 pass 3840 changed\nmarker 15360 Outro\nsection 2\n",
            "listloop\nlistlinked\n",
        ] {
            assert!(text.contains(lines), "{text}");
        }
        let back = from_text(&text).unwrap();
        assert_eq!(back, p);
        assert_eq!(to_text(&back), text);
        // Linked with no marker saying more: still 4.
        let mut plain = p.clone();
        for m in &mut plain.arrangement.markers {
            *m = Marker::new(m.at, &m.name);
        }
        assert!(to_text(&plain).starts_with("mpfree-clips 4\n"));
        // Neither: as before, and an audio track's part stays 3.
        plain.arrangement.list.linked = false;
        assert!(to_text(&plain).starts_with("mpfree-clips 2\n"));
        // A newer build's word on a section line is skipped.
        let newer = text.replace("section 2\n", "section 2 colour=red\n");
        assert_eq!(from_text(&newer).unwrap(), p);
        // Refused: a section line not right after its marker, changed
        // without a scene, passes out of range or missing, a scene off
        // the grid, a scene without its pass or a pass without a scene,
        // and a linked list with steps of its own.
        for (from_, to) in [
            (
                "marker 7680 Break\n",
                "listlinked\nsection 2\nmarker 7680 Break\n",
            ),
            ("section 2\n", "section 2 changed\n"),
            ("section 2\n", "section 0\n"),
            ("section 2\n", "section 100\n"),
            ("section 2\n", "section\n"),
            ("scene 2 pass", "scene 9999 pass"),
            ("scene 2 pass 3840", "scene 2"),
            ("scene 2 pass 3840", "scene 2 pass 0"),
            ("section 2\n", "section 2 pass 3840\n"),
            ("listlinked\n", "listlinked\nlist 0 1\n"),
        ] {
            let bad = text.replacen(from_, to, 1);
            assert_ne!(bad, text, "{to}");
            assert!(from_text(&bad).is_err(), "{to}");
        }
    }

    #[test]
    fn every_cut_of_the_text_is_refused_or_reads_without_a_panic() {
        let text = to_text(&full());
        for k in (0..text.len()).step_by(7) {
            if text.is_char_boundary(k) {
                let _ = from_text(&text[..k]);
            }
        }
    }

    /// Styles made from clips (composing step 6) read back in order, one
    /// line each; an older build skips the lines as unknown ones.
    #[test]
    fn styles_made_from_clips_read_back() {
        let mut p = Project::new();
        p.tracks.push(Track::new("Keys", 0));
        p.styles = vec![
            "plan=Groove grid=16 name=Clip 1 groove".to_string(),
            "plan=Minimal grid=8 name=Two words".to_string(),
        ];
        let text = to_text(&p);
        assert!(text.contains("\nstyle plan=Groove grid=16 name=Clip 1 groove\n"));
        assert_eq!(from_text(&text).unwrap(), p);
        p.styles = (0..crate::MAX_STYLES + 3)
            .map(|k| format!("name=S{k}"))
            .collect();
        let back = from_text(&to_text(&p)).unwrap();
        assert_eq!(back.styles.len(), crate::MAX_STYLES);
        assert_eq!(back.styles[0], "name=S0");
    }

    #[test]
    fn names_keep_their_spaces_and_lose_line_breaks() {
        let mut p = Project::new();
        p.tracks.push(Track::new("two\nlines", 0));
        let back = from_text(&to_text(&p)).unwrap();
        assert_eq!(back.tracks[0].name, "two lines");
        assert_eq!(nth_rest("0 7680 Beat  1", 2), "Beat  1");
        assert_eq!(nth_rest("0 7680", 2), "");
    }

    #[test]
    fn conditions_read_back() {
        for c in Cond::all() {
            assert_eq!(parse_cond(&cond_text(c)), Some(c));
        }
        assert_eq!(parse_cond("9:2"), None);
    }
}
