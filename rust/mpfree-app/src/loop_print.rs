//! Print a loop cell to a take clip (audio tracks phase 5e, plan 07's
//! "Print", board 7): the app's side, between the loop host, the audio
//! tracks and the time engine. docs/dev/design/loops-on-audio-tracks.md,
//! "Print".
//!
//! 1. [`press`]: the cell's loop is checked and the loop host renders its
//!    layers as heard at its own tempo (the looper's dry bounce,
//!    `LoopHost::print_cell`), one at a time.
//! 2. [`LoopPrints::tend`], each period: the pass goes to the audio tracks
//!    as a recording of its own on the cell's track
//!    (`TrackHost::bring_print`), made at the loop's tempo, with its
//!    provenance (`reads=l<id>.<version>`, purpose recording). Once it is
//!    in, the cell plays it in place of the loop (`TimeAction::Printed`:
//!    the same clip, one region, gain the loop's level, Follow tempo the
//!    loop's), as one step UNDO takes back, and the loop host keeps a
//!    record of the step. A loop no other cell names is then forgotten
//!    from its slot (`LoopHost::tend_prints`), here too after a REDO.
//! 3. UNDO of the step (`one_undo.rs`): the loop comes back into a free
//!    slot from its layers' files first, silent, while the take clip plays
//!    on; then the cell is the loop again.

use mpfree_audiotracks::render::{now_secs, Provenance, RenderDesc};
use mpfree_seq::{AudioClip, LoopId, Project};
use mpfree_time_ui::TimeAction;
use mpfree_transport::TransactionId;

use crate::audiotracks::TrackHost;
use crate::looping::{LoopHost, Printing};
use crate::time::TimeHost;
use crate::Out;

/// A loop cell's Print to a take clip (board 7): cell `slot` of project
/// track `track`, a loop cell on an audio track, starts printing its
/// loop. The line for the hint: why not, or that it prints.
pub fn press(
    out: &mut Out,
    time: &TimeHost,
    tracks: &TrackHost,
    looper: &mut LoopHost,
    track: usize,
    slot: usize,
) -> String {
    let p = time.project();
    let line = (|| {
        let t = p
            .tracks
            .get(track)
            .filter(|t| t.is_audio())
            .ok_or("Print is for a loop cell on an audio track")?;
        let c = p
            .clip(track, slot)
            .ok_or("Print is for a loop cell on an audio track")?;
        let id = c
            .loop_id()
            .ok_or_else(|| format!("{} isn't a loop cell", c.name))?;
        let n = looper
            .slot_of(id.0)
            .ok_or_else(|| format!("{}'s loop isn't in the looper", c.name))?;
        if let Some(why) = tracks.print_refused() {
            return Err(format!("Loop {} can't be printed now: {why}", n + 1));
        }
        let said = looper.print_cell(n, (track, slot))?;
        out.note(&format!("{said}, into {} row {}", t.name, slot + 1));
        Ok(format!(
            "Printing Loop {}: it becomes a take clip in this cell, same sound and length   \u{b7}   UNDO brings the loop back",
            n + 1
        ))
    })();
    match line {
        Ok(l) => l,
        Err(e) => {
            out.note(&format!("print: {e}"));
            e
        }
    }
}

/// The rows other than `cell` whose cells name loop `id`, by name
/// (a row's scene name, else "row 4"): they play the loop on after it is
/// printed.
pub fn others_naming(p: &Project, id: LoopId, cell: (usize, usize)) -> Vec<String> {
    let mut out = Vec::new();
    for (t, row, c) in p.cell_clips() {
        if (t, row) == cell || c.loop_id() != Some(id) {
            continue;
        }
        let name = p
            .scenes
            .get(row)
            .map(|s| s.name.trim())
            .filter(|n| !n.is_empty())
            .map_or_else(|| format!("row {}", row + 1), str::to_string);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// "Verse", "Verse and Outro", "Verse, Bridge and Outro".
pub fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The Prints in the app's loop: the one whose recording is coming in,
/// and room to read the time engine's steps each period.
#[derive(Debug, Default)]
pub struct LoopPrints {
    /// The Print whose recording the audio tracks are bringing in.
    coming: Option<Printing>,
    /// Its recording, in: waiting for the time engine to stop recording.
    made: Option<(Printing, mpfree_seq::RecId, usize)>,
    done: Vec<TransactionId>,
    redo: Vec<TransactionId>,
}

impl LoopPrints {
    /// Each period: the Print's pass to the audio tracks once made, its
    /// recording into the cell once in (held while the time engine
    /// records: an edit then would go among the take's), and printed loops
    /// no cell names forgotten from their slots. The hint line when a
    /// Print ends, or why it didn't.
    pub fn tend(
        &mut self,
        out: &mut Out,
        time: &mut TimeHost,
        tracks: &mut TrackHost,
        looper: &mut LoopHost,
        recording: bool,
    ) -> Option<String> {
        let mut said = None;
        if let Some(done) = looper.take_print() {
            said = match done {
                Ok((p, audio)) => self.bring(out, time, tracks, p, audio),
                Err(why) => Some(why),
            };
        }
        if self.coming.is_some() {
            if let Some(got) = tracks.tend_print_sound() {
                let p = self.coming.take().expect("checked");
                match got {
                    Ok((rec, frames)) => self.made = Some((p, rec, frames)),
                    Err(why) => {
                        looper.print_off();
                        said = Some(format!("Loop {} wasn't printed: {why}", p.n + 1));
                    }
                }
            }
        }
        if !recording {
            if let Some((p, rec, frames)) = self.made.take() {
                said = Some(self.put_in_cell(out, time, tracks, looper, p, rec, frames));
            }
        }
        // Printed loops no cell names leave their slots (after the step,
        // and after its REDO).
        if !looper.prints().is_empty() {
            self.done.clear();
            self.redo.clear();
            let _ = time.take_steps(&mut self.done, &mut self.redo);
            if let Some(line) = looper.tend_prints(&self.done, &self.redo, time.project()) {
                out.note(&line);
            }
        }
        // Its card says it prints until its pass is in its cell.
        let bringing = self.coming.as_ref().or(self.made.as_ref().map(|m| &m.0));
        looper.print_bringing(bringing.map(|p| p.id));
        if let Some(s) = &said {
            out.note(&format!("print: {s}"));
        }
        said
    }

    /// The pass goes to the cell's track as a recording of its own, made at
    /// the loop's tempo, with what it was made from.
    fn bring(
        &mut self,
        out: &mut Out,
        time: &TimeHost,
        tracks: &mut TrackHost,
        p: Printing,
        mut audio: Vec<f32>,
    ) -> Option<String> {
        audio.truncate(2 * p.frames);
        let desc = RenderDesc::loop_print(p.id, p.version, p.frames as u64);
        let prov = Provenance::of(&desc, now_secs());
        match tracks.bring_print(audio, p.bpm, prov, p.cell.0, time.project()) {
            Ok(()) => {
                out.note(&format!(
                    "print: Loop {}'s pass is going onto its track, {} frames at {:.4} BPM",
                    p.n + 1,
                    p.frames,
                    p.bpm
                ));
                self.coming = Some(p);
                None
            }
            Err(why) => Some(format!("Loop {} wasn't printed: {why}", p.n + 1)),
        }
    }

    /// The recording is in: the cell plays it in place of the loop, as one
    /// step UNDO takes back, if the cell still names the loop; the loop
    /// host keeps its record. The hint line.
    #[allow(clippy::too_many_arguments)]
    fn put_in_cell(
        &mut self,
        out: &mut Out,
        time: &mut TimeHost,
        tracks: &mut TrackHost,
        looper: &mut LoopHost,
        p: Printing,
        rec: mpfree_seq::RecId,
        frames: usize,
    ) -> String {
        let name = format!("Loop {}", p.n + 1);
        let (track, slot) = p.cell;
        let id = LoopId(p.id);
        let length = time
            .project()
            .clip(track, slot)
            .filter(|c| c.loop_id() == Some(id))
            .map(|c| c.length);
        let Some(length) = length.filter(|&l| l == p.ticks) else {
            tracks.forget_recording(rec);
            return format!("{name} wasn't printed: its cell changed meanwhile");
        };
        let mut now = AudioClip::of(rec, 0, frames as i64, length, p.bpm);
        now.gain = p.level.clamp(0.0, mpfree_seq::audio::MAX_GAIN);
        now.set_follow(p.follow, p.keep_pitch);
        let act = TimeAction::Printed {
            track,
            slot,
            loop_id: id,
            now: Box::new(now),
        };
        let line = match time.act(act) {
            Ok(line) => line,
            Err(e) => {
                tracks.forget_recording(rec);
                let e = e.strip_prefix("print: ").unwrap_or(&e).to_string();
                return format!("{name} wasn't printed: {e}");
            }
        };
        out.note(&format!("time: {line}"));
        // The step just made: the takes' newest.
        self.done.clear();
        self.redo.clear();
        let _ = time.take_steps(&mut self.done, &mut self.redo);
        let txn = self.done.last().copied().unwrap_or_default();
        if let Err(why) = looper.printed(txn, &p) {
            // Nothing is kept that could bring the loop back: the step
            // goes, and so does its recording.
            if let Err(e) = time.act(TimeAction::Undo) {
                out.note(&format!("print: the step couldn't be taken back: {e}"));
            }
            let _ = time.forget_takes(true, TransactionId::NONE);
            tracks.forget_recording(rec);
            return format!("{name} wasn't printed: {why}");
        }
        let others = others_naming(time.project(), id, p.cell);
        if others.is_empty() {
            format!("{name} is a take clip now: its slot is free (UNDO brings the loop back)")
        } else {
            format!(
                "{name} is a take clip now: its slot stays: {} still play{} it",
                and_list(&others),
                if others.len() == 1 { "s" } else { "" }
            )
        }
    }
}
