//! Overdub a take clip (audio tracks phase 6.2, plan 08's "6.2", board
//! 7): the app's side, between the audio tracks, the loop host and the
//! time engine. docs/dev/design/loops-on-audio-tracks.md, "Overdub".
//!
//! 1. [`press`]: the clip is checked (it loops, a slot and the loop memory
//!    are free, nothing else renders) and the audio tracks render one pass
//!    of it as it plays on every pass after its first
//!    (`TrackHost::overdub_clip`), on the worker.
//! 2. [`LoopOverdubs::tend`], each period: the pass goes into a free loop
//!    slot by the looper's load path, silent (`LoopHost::overdub_load`),
//!    while the take clip plays on. Once it is in, the commit waits for
//!    the clip's next pass start (at once if it isn't playing), then the
//!    cell plays the loop in place of the take clip (`TimeAction::
//!    Overdubbed`: the same clip, its id, name, length, blocks and
//!    scenes), as one step UNDO takes back; the loop host keeps a record
//!    of it so that REDO can bring the loop back from its file.
//! 3. Any change to the clip meanwhile, or a tap on Overdub again, calls it
//!    off, nothing changed.

use mpfree_seq::LoopId;
use mpfree_time_ui::TimeAction;
use mpfree_transport::time::Tick;
use mpfree_transport::TransactionId;

use crate::audiotracks::TrackHost;
use crate::looping::{mb, overdub_bytes, LoopHost, OverdubShort, OverdubStage, Overdubbing};
use crate::time::TimeHost;
use crate::Out;

/// A take clip's Overdub (board 7): cell `slot` of project track `track`
/// starts turning into a loop, or (tapped again while it loads or waits)
/// is called off. `has_input`: the track has an input a loop can record.
/// The line for the hint: what happens, or why not.
#[allow(clippy::too_many_arguments)]
pub fn press(
    out: &mut Out,
    time: &TimeHost,
    tracks: &mut TrackHost,
    looper: &mut LoopHost,
    track: usize,
    slot: usize,
    has_input: bool,
) -> String {
    // Tapped again: called off.
    if looper.overdub().is_some_and(|o| o.cell == (track, slot)) {
        let name = call_off(tracks, looper).unwrap_or_default();
        let line = format!("Overdub called off: {name} stays as it was");
        out.note(&format!("overdub: {line}"));
        return line;
    }
    let p = time.project();
    let line = (|| {
        let t = p
            .tracks
            .get(track)
            .filter(|t| t.is_audio())
            .ok_or("Overdub is for a take clip on an audio track")?;
        let c = p
            .clip(track, slot)
            .filter(|c| c.audio.is_some())
            .ok_or("Overdub is for a take clip on an audio track")?;
        let name = c.name.clone();
        if c.settings().once {
            return Err(format!(
                "Overdub: {name} plays once: set its Mode to Restart first"
            ));
        }
        if !has_input {
            return Err(format!("Overdub: pick {}'s input first", t.name));
        }
        if looper.overdub_busy() || tracks.rendering() {
            return Err("Overdub: another clip is being rendered or loaded".to_string());
        }
        let bpm = time.info().bpm;
        let room = |frames: usize| {
            match looper.overdub_room(frames) {
            Ok(()) => Ok(()),
            Err(OverdubShort::Slots) => {
                Err("all 8 loops are in use · clear a loop first (Looper tab)".to_string())
            }
            Err(OverdubShort::Memory { need, free }) => Err(format!(
                "{name} needs {} of loop memory and {} is free · clear a loop to make room (Looper tab)",
                mb(need),
                mb(free)
            )),
        }
        };
        let pass = tracks
            .overdub_clip(p, track, slot, bpm, room)
            .map_err(|why| format!("Overdub: {why}"))?;
        let follow = match pass.follow {
            mpfree_seq::FollowTempo::Repitch => mpfree_looper::TempoFollow::Repitch,
            // A loop has no Off: it plays at the tempo it was made at,
            // which for a clip on Off is the tempo now.
            _ => mpfree_looper::TempoFollow::Stretch,
        };
        out.note(&format!(
            "overdub: {name}'s pass renders, {} frames at {:.2} BPM, {} of loop memory",
            pass.frames,
            pass.bpm,
            mb(overdub_bytes(pass.frames))
        ));
        looper.overdub_begin(Overdubbing {
            cell: (track, slot),
            clip: c.id.0,
            name: name.clone(),
            was: pass.was,
            frames: pass.frames,
            ticks: pass.ticks,
            follow,
            keep_pitch: pass.keep_pitch,
            stage: OverdubStage::Rendering(0.0),
        });
        Ok(format!(
            "Overdub: {name} plays on as it is, and is a loop from its next pass \u{b7} UNDO takes it back"
        ))
    })();
    match line {
        Ok(l) => l,
        Err(e) => {
            out.note(&format!("overdub: {e}"));
            e
        }
    }
}

/// The Overdub under way is called off: its render stops, its loop (if
/// one went in) leaves its slot. Its clip's name.
fn call_off(tracks: &mut TrackHost, looper: &mut LoopHost) -> Option<String> {
    tracks.overdub_cancel();
    looper.overdub_off().map(|o| o.name)
}

/// The next pass start of a clip launched from song tick `origin`, a pass
/// `len` ticks long, after song tick `now`: the end of the pass playing
/// (the first pass's end while it waits to start).
pub fn next_pass(origin: Tick, len: f64, now: Tick) -> Tick {
    let len = len.max(1.0);
    let k = (((now - origin) as f64) / len).floor().max(0.0);
    origin + ((k + 1.0) * len).round() as Tick
}

/// The Overdubs in the app's loop: room to read the time engine's steps.
#[derive(Debug, Default)]
pub struct LoopOverdubs {
    done: Vec<TransactionId>,
    redo: Vec<TransactionId>,
}

impl LoopOverdubs {
    /// Each period: the Overdub's pass into a free loop once rendered, and
    /// once that is in, the commit at the clip's next pass start (at once
    /// if it isn't playing; held while the time engine records, as an
    /// edit then would go among the take's). Any change to the clip calls
    /// it off. The hint line when it ends, or why it didn't.
    pub fn tend(
        &mut self,
        out: &mut Out,
        time: &mut TimeHost,
        tracks: &mut TrackHost,
        looper: &mut LoopHost,
        recording: bool,
    ) -> Option<String> {
        let o = looper.overdub()?;
        let ((track, slot), name, clip, stage) = (o.cell, o.name.clone(), o.clip, o.stage);
        let same = time
            .project()
            .clip(track, slot)
            .is_some_and(|c| c.id.0 == clip && c.audio.as_ref() == Some(&o.was));
        let said = if !same {
            call_off(tracks, looper);
            Some(format!("Overdub called off: {name} changed"))
        } else if let OverdubStage::Rendering(_) = stage {
            if let Some(p) = tracks.overdub_progress() {
                looper.overdub_rendered(p);
            }
            match tracks.take_overdub_pass() {
                None => None,
                Some(Ok(audio)) => match looper.overdub_load(audio, tracks.fresh_loop_id()) {
                    Ok(line) => {
                        out.note(&line);
                        None
                    }
                    Err(why) => Some(format!("Overdub: {name} isn't a loop: {why}")),
                },
                Some(Err(why)) => {
                    call_off(tracks, looper);
                    Some(format!("Overdub: {name} isn't a loop: {why}"))
                }
            }
        } else {
            self.tend_ready(out, time, looper, recording)
        };
        if let Some(s) = &said {
            out.note(&format!("overdub: {s}"));
        }
        said
    }

    /// The loop is in: the commit at the clip's next pass start.
    fn tend_ready(
        &mut self,
        out: &mut Out,
        time: &mut TimeHost,
        looper: &mut LoopHost,
        recording: bool,
    ) -> Option<String> {
        let (n, id) = looper.overdub_in()?;
        let o = looper.overdub()?;
        let ((track, slot), name, at) = (o.cell, o.name.clone(), o.stage);
        let was = Box::new(o.was.clone());
        let info = time.info();
        let playing = time
            .now_playing(track)
            .filter(|p| p.slot == slot && info.state.rolling());
        if let Some(p) = playing {
            let at = match at {
                OverdubStage::Ready { at: Some(at), .. } => at,
                _ => {
                    let at = next_pass(p.origin, p.song_len, info.position);
                    looper.overdub_at(at);
                    out.note(&format!(
                        "overdub: {name} is ready in Loop {}: a loop from tick {at}",
                        n + 1
                    ));
                    return Some(format!(
                        "Overdub: {name} plays on as it is, and is a loop from its next pass, {} \u{b7} UNDO takes it back",
                        mpfree_time_ui::view::bar_beat(at, info.meter)
                    ));
                }
            };
            if info.position < at {
                return None;
            }
        }
        if recording {
            return None;
        }
        let act = TimeAction::Overdubbed {
            track,
            slot,
            loop_id: LoopId(id),
            was,
        };
        match time.act(act) {
            Ok(line) => out.note(&format!("time: {line}")),
            Err(e) => {
                looper.overdub_off();
                let e = e.strip_prefix("overdub: ").unwrap_or(&e).to_string();
                return Some(format!("Overdub called off: {e}"));
            }
        }
        // The step just made: the takes' newest.
        self.done.clear();
        self.redo.clear();
        let _ = time.take_steps(&mut self.done, &mut self.redo);
        let txn = self.done.last().copied().unwrap_or_default();
        looper.overdubbed(txn);
        // Its cell names it: on its track from the next period, as the
        // take clip hands over to it.
        looper.look_again();
        Some(format!("{name} is a loop now (Undo takes it back)"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_pass_starts_where_the_pass_playing_ends() {
        // A 1-bar clip (3840 ticks) launched on its second beat (tick 960).
        assert_eq!(next_pass(960, 3840.0, 960), 4800);
        assert_eq!(next_pass(960, 3840.0, 4799), 4800);
        assert_eq!(next_pass(960, 3840.0, 4800), 8640);
        // Waiting to start: the end of its first pass.
        assert_eq!(next_pass(960, 3840.0, 0), 4800);
    }
}
