//! Overdub a take clip (audio tracks phase 6.2, plan 08's "6.2", board
//! 7): the loop host's side.
//!
//! - [`LoopHost::overdub_room`] says whether a loop slot and the loop
//!   memory are free for one pass of a clip, before anything starts.
//! - [`LoopHost::overdub_begin`] keeps the Overdub while the audio tracks
//!   render the pass; [`LoopHost::overdub_load`] puts the pass into a free
//!   slot by the looper's own load path, launched off, so it is silent
//!   while the take clip plays on, with the clip's tempo and how it
//!   follows the tempo.
//! - Once it is in ([`LoopHost::overdub_in`]) the app commits at the
//!   clip's next pass start; [`LoopHost::overdubbed`] then keeps a record
//!   of the step for the one history (a [`PrintRecord`] with `redo`):
//!   UNDO of it gives the take clip back, and the loop leaves its slot
//!   once its layer is on the stick (`LoopHost::tend_prints`), kept so
//!   that REDO brings it back from its file.
//! - [`LoopHost::overdub_off`] calls it off before the commit, its slot
//!   left as it was.

use super::*;
use mpfree_looper::{After, LayerFile, LoopTempo, TempoFollow};
use mpfree_transport::TransactionId;

/// An Overdub under way, from its press to its commit: the cell (project
/// track, row) and its clip's lasting id and name, the clip's audio as it
/// was rendered from, one pass's frames and ticks at the clip's own tempo,
/// how the loop will follow the tempo, and how far it has got.
#[derive(Clone, Debug, PartialEq)]
pub struct Overdubbing {
    pub cell: (usize, usize),
    pub clip: u32,
    pub name: String,
    pub was: mpfree_seq::AudioClip,
    pub frames: usize,
    pub ticks: Tick,
    pub follow: TempoFollow,
    pub keep_pitch: bool,
    pub stage: OverdubStage,
}

/// How far an Overdub has got.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OverdubStage {
    /// Its pass is rendered by the audio tracks: how far, 0 to 1.
    Rendering(f32),
    /// Loading into slot `n`, as the loop with lasting id `id`.
    Loading { n: usize, id: u128 },
    /// In; the commit waits for the clip's next pass start, song tick
    /// `at` (None: until the app has looked).
    Ready {
        n: usize,
        id: u128,
        at: Option<Tick>,
    },
}

/// Why there is no room for an Overdub's loop: every slot is in use, or
/// the loop memory is short (`need` and `free` in bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverdubShort {
    Slots,
    Memory { need: u64, free: u64 },
}

/// A stereo frame of loop memory, in bytes (two f32).
pub const LOOP_FRAME_BYTES: u64 = 8;

/// The loop memory one pass of `frames` frames takes, in bytes: whole
/// blocks, as the looper holds it.
pub fn overdub_bytes(frames: usize) -> u64 {
    (frames.div_ceil(mpfree_looper::BLOCK) * mpfree_looper::BLOCK) as u64 * LOOP_FRAME_BYTES
}

impl LoopHost {
    /// A slot an Overdub's loop can go into: empty, not loading, copying
    /// or capturing, holding no cleared loop kept for Undo, no lasting id
    /// and not on its way out; the first.
    fn overdub_slot(&self) -> Option<usize> {
        (0..MAX_LOOPS).find(|&n| {
            self.on_tracks.id(n).is_none()
                && !self.on_tracks.going(n)
                && self.copy.is_none_or(|c| c.to != n)
                && self.print_back.is_none_or(|b| b.slot != n)
                && self.looper.loop_status(n).is_some_and(|s| {
                    s.phase == Phase::Empty
                        && s.loading.is_none()
                        && s.copying.is_none()
                        && s.capturing.is_none()
                        && !s.kept
                })
        })
    }

    /// The loop memory free now, in bytes.
    pub fn loop_free_bytes(&self) -> u64 {
        let m = self.looper.memory();
        m.capacity.saturating_sub(m.used) as u64 * LOOP_FRAME_BYTES
    }

    /// Whether a loop slot is free for an Overdub, for its line.
    pub fn overdub_slot_free(&self) -> bool {
        self.overdub_slot().is_some()
    }

    /// Whether one pass of `frames` frames could become a loop now: a
    /// free slot and the memory for it. Allocates nothing.
    pub fn overdub_room(&self, frames: usize) -> Result<(), OverdubShort> {
        if self.overdub_slot().is_none() {
            return Err(OverdubShort::Slots);
        }
        let (need, free) = (overdub_bytes(frames), self.loop_free_bytes());
        if need > free {
            return Err(OverdubShort::Memory { need, free });
        }
        Ok(())
    }

    /// Whether an Overdub or a Print is under way (one at a time).
    pub fn overdub_busy(&self) -> bool {
        self.overdub.is_some()
            || self.print.is_some()
            || self.print_bringing.is_some()
            || self.print_back.is_some()
    }

    /// An Overdub starts: its pass is rendered by the audio tracks.
    pub fn overdub_begin(&mut self, o: Overdubbing) {
        self.overdub = Some(o);
    }

    /// The Overdub under way, if one is.
    pub fn overdub(&self) -> Option<&Overdubbing> {
        self.overdub.as_ref()
    }

    /// How far the Overdub's render has got, 0 to 1.
    pub fn overdub_rendered(&mut self, p: f32) {
        if let Some(o) = self.overdub.as_mut() {
            if let OverdubStage::Rendering(r) = &mut o.stage {
                *r = p.clamp(0.0, 1.0);
            }
        }
    }

    /// The Overdub's pass is rendered (`audio`, interleaved stereo, one
    /// pass): it goes into the first free slot as a loop of one layer,
    /// lasting id `id`, by the looper's load path (at its load speed),
    /// launched off so it stays silent until its cell names it; its level
    /// 0 dB (the clip's gain is in the pass), its tempo the clip's own and
    /// how it follows the tempo the clip's. Ok is a line for the log; Err
    /// says why not (no slot, the memory), the Overdub over and its audio
    /// gone back to the worker.
    pub fn overdub_load(&mut self, audio: Vec<f32>, id: u128) -> Result<String, String> {
        let Some(o) = self.overdub.as_ref() else {
            self.printer.send(ToPrinter::Drop(None, audio));
            return Err("it was called off".into());
        };
        let (frames, ticks) = (o.frames, o.ticks);
        let room = self.overdub_room(frames);
        let n = match (room, self.overdub_slot()) {
            (Ok(()), Some(n)) if audio.len() >= 2 * frames && id != 0 => n,
            (room, _) => {
                self.overdub = None;
                self.printer.send(ToPrinter::Drop(None, audio));
                return Err(match room {
                    Err(OverdubShort::Slots) => "all 8 loops are in use: clear one first".into(),
                    Err(OverdubShort::Memory { need, free }) => format!(
                        "it needs {} of loop memory and {} is free",
                        mb(need),
                        mb(free)
                    ),
                    Ok(()) => "its pass came out short".into(),
                });
            }
        };
        let tempo = LoopTempo {
            follow: o.follow,
            keep_pitch: o.keep_pitch,
        };
        let f = LoopFile {
            frames,
            ticks,
            origin: 0,
            level: 1.0,
            muted: false,
            bars: None,
            after: After::Play,
            tempo,
            starts: Starts::Bar,
            fade_old: 1.0,
            speed: 0,
            rate: 0,
            id,
            clock: Clock::Song,
            layers: vec![LayerFile {
                level: 1.0,
                pan: 0.0,
                muted: false,
                solo: false,
                faded: 1.0,
                file: String::new(),
                audio,
                raw: None,
            }],
            raw: None,
        };
        // Off until its cell names it: silent on the Loop strip.
        self.looper.launch(n, false, None);
        match self.looper.load(n, f) {
            Ok(()) => {
                self.on_tracks.set(n, id);
                if let Some(o) = self.overdub.as_mut() {
                    o.stage = OverdubStage::Loading { n, id };
                }
                Ok(format!(
                    "looper: a take clip's pass loads into Loop {}, {frames} frames",
                    n + 1
                ))
            }
            Err(f) => {
                self.overdub = None;
                self.printer.send(ToPrinter::DropLoop(f));
                Err("the loops' memory can't hold it now: clear a loop first".into())
            }
        }
    }

    /// The Overdub's loop is all in, playing (silent, off its track): its
    /// slot and lasting id, each period until it commits.
    pub fn overdub_in(&mut self) -> Option<(usize, u128)> {
        let o = self.overdub.as_mut()?;
        let (n, id) = match o.stage {
            OverdubStage::Rendering(_) => return None,
            OverdubStage::Loading { n, id } | OverdubStage::Ready { n, id, .. } => (n, id),
        };
        let s = self.looper.loop_status(n)?;
        if s.loading.is_some() || s.phase != Phase::Playing {
            return None;
        }
        if let OverdubStage::Loading { .. } = o.stage {
            o.stage = OverdubStage::Ready { n, id, at: None };
        }
        Some((n, id))
    }

    /// Where the Overdub's commit waits: the clip's next pass start.
    pub fn overdub_at(&mut self, at: Tick) {
        if let Some(OverdubStage::Ready { at: a, .. }) = self.overdub.as_mut().map(|o| &mut o.stage)
        {
            *a = Some(at);
        }
    }

    /// The Overdub is called off before its commit (tapped again, its clip
    /// changed, a render failed): its loop, if one went in, is forgotten
    /// from its slot, which is free again. What it was, for the line.
    pub fn overdub_off(&mut self) -> Option<Overdubbing> {
        let o = self.overdub.take()?;
        if let OverdubStage::Loading { n, .. } | OverdubStage::Ready { n, .. } = o.stage {
            self.looper.select_loop(n);
            self.looper.command(Command::Forget);
            self.looper.select_loop(self.picked);
            self.on_tracks.let_go(n);
        }
        Some(o)
    }

    /// The Overdub's step is in, as the time engine's take `txn`: kept, so
    /// that UNDO gives the take clip back and frees the slot once its
    /// layer is on the stick, and REDO brings the loop back from its file
    /// ([`LoopHost::tend_prints`], [`LoopHost::begin_print_back`]). Its
    /// slot and lasting id.
    pub fn overdubbed(&mut self, txn: TransactionId) -> Option<(usize, u128)> {
        let o = self.overdub.take()?;
        let OverdubStage::Ready { n, id, .. } = o.stage else {
            return None;
        };
        self.prints.retain(|r| r.txn != txn);
        self.prints.push(PrintRecord {
            txn,
            id,
            n,
            cell: o.cell,
            file: None,
            recs: Vec::new(),
            redo: true,
        });
        self.prints_look = 0;
        Some((n, id))
    }

    /// The slot an Overdub's loop is loading or waiting in, if one is.
    pub(crate) fn overdub_slot_held(&self) -> Option<usize> {
        match self.overdub.as_ref()?.stage {
            OverdubStage::Loading { n, .. } | OverdubStage::Ready { n, .. } => Some(n),
            OverdubStage::Rendering(_) => None,
        }
    }

    /// The Overdub under way as its cell and tools show it (board 7): its
    /// cell, and how far it has got (0 to 1: its render the first half,
    /// its load the rest) or, once in, the tick its commit waits for.
    pub fn overdub_shown(&self) -> Option<((usize, usize), Result<f32, Tick>)> {
        let o = self.overdub.as_ref()?;
        let shown = match o.stage {
            OverdubStage::Rendering(p) => Ok(0.5 * p),
            OverdubStage::Loading { n, .. } => {
                let loaded = self
                    .looper
                    .loop_status(n)
                    .and_then(|s| s.loading)
                    .unwrap_or(1.0);
                Ok(0.5 + 0.5 * loaded)
            }
            OverdubStage::Ready { at: None, .. } => Ok(1.0),
            OverdubStage::Ready { at: Some(at), .. } => Err(at),
        };
        Some((o.cell, shown))
    }
}

/// `bytes` as "41 MB", or below 10 MB to a tenth, "8.5 MB".
pub fn mb(bytes: u64) -> String {
    mpfree_time_ui::view::mb_words(bytes)
}
