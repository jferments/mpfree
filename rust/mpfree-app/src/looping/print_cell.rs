//! Print a loop cell to a take clip (audio tracks phase 5e, plan 07's
//! "Print"): the loop host's side.
//!
//! - [`LoopHost::print_cell`] checks the loop and asks the printer for a
//!   dry bounce of it (`Looper::bounce_print`: its layers as heard, their
//!   gains and edits, without the loop's level), one bounce at a time; a
//!   loop at another speed is resampled by its octaves on the worker, as
//!   its tempo copies are. [`LoopHost::take_print`] hands the pass over
//!   once it is made, or says why it was called off.
//! - [`LoopHost::printed`] keeps a record of each Print by its step's
//!   transaction: the loop's id, the loop as the looper held it
//!   (`Looper::loop_file_raw`, no audio) and each layer's recording.
//! - [`LoopHost::tend_prints`] forgets a printed loop from its slot once
//!   no cell or block names it and its step is in (after the step, and
//!   after its REDO), and lets a record go once the one history can no
//!   longer reach its step.
//! - For the step's UNDO, [`LoopHost::begin_print_back`] picks a free slot
//!   and gives the layers' recordings to read back from their files;
//!   [`LoopHost::load_print_back`] loads the loop into the slot, launched
//!   off, so it is silent until its cell names it again (the time engine's
//!   UNDO, once it is in).

use super::*;
use mpfree_looper::TempoFollow;
use mpfree_transport::TransactionId;

/// A Print under way: loop `n` (lasting id `id`) at `version`, for cell
/// `cell` (project track, row), `frames` long at its own tempo `bpm`,
/// `ticks` long; its level and how it follows the tempo, for the take
/// clip; its layers; and whether its bounce is being resampled.
#[derive(Clone, Debug, PartialEq)]
pub struct Printing {
    pub n: usize,
    pub id: u128,
    pub version: u64,
    pub cell: (usize, usize),
    pub frames: usize,
    pub ticks: Tick,
    pub bpm: f64,
    pub level: f32,
    pub follow: mpfree_seq::FollowTempo,
    pub keep_pitch: bool,
    pub layers: usize,
}

/// A step of the time engine's that turns a cell between a loop and a
/// take clip, while the one history can still take it back or bring it
/// back: a Print (phase 5e), whose loop is away from its slot while the
/// step is in and comes back for its UNDO, or an Overdub (phase 6.2,
/// `redo`), whose loop is away while the step is undone and comes back
/// for its REDO. Its step's transaction (the time engine's take), the
/// loop's lasting id and the slot it played from, the loop as the looper
/// held it (no audio; an Overdub's once its slot is freed), and each
/// layer's recording and what it was made from, in play order.
#[derive(Clone, Debug)]
pub struct PrintRecord {
    pub txn: TransactionId,
    pub id: u128,
    pub(super) n: usize,
    pub(super) cell: (usize, usize),
    pub(super) file: Option<LoopFile>,
    pub(super) recs: Vec<u128>,
    pub(super) redo: bool,
}

/// A printed loop coming back for its step's UNDO: the step, the slot it
/// goes into, how much of its files is read (0 to 1), and whether it is
/// loading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintBack {
    pub txn: TransactionId,
    pub slot: usize,
    pub read: f32,
    pub loading: bool,
}

/// Periods between looks at which printed loops no cell names.
const PRINTS_LOOK: u32 = 8;

impl LoopHost {
    /// Print loop `n`, which cell `cell` (project track, row) names, to a
    /// take clip (phase 5e, board 7): its dry bounce is made from the next
    /// period. Ok is a line for the log; Err says why not, for the hint
    /// line, nothing changed: the loop records, an overdub waits or is
    /// open, it is clearing, fitting, loading or being copied; it is a free
    /// loop; another Print is under way; its layers aren't all on the
    /// stick yet.
    pub fn print_cell(&mut self, n: usize, cell: (usize, usize)) -> Result<String, String> {
        let name = format!("Loop {}", n + 1);
        // One at a time, from its render until its pass is in its cell.
        if self.print.is_some() || self.print_bringing.is_some() || self.print_back.is_some() {
            return Err("Another Print is under way: a moment".into());
        }
        if self.overdub.is_some() {
            return Err("A take clip is being overdubbed: one at a time".into());
        }
        let id = self
            .on_tracks
            .id(n)
            .map(|i| i.0)
            .ok_or_else(|| format!("{name} has no sound to print"))?;
        let s = self
            .looper
            .loop_status(n)
            .ok_or_else(|| format!("{name} has no sound to print"))?;
        if s.clock == Clock::Free {
            return Err(format!(
                "{name} is a free loop: it has no song tempo to print at (make it a song loop first)"
            ));
        }
        let busy = s.merging.is_some()
            || s.fitting.is_some()
            || s.loading.is_some()
            || s.copying.is_some()
            || s.capturing.is_some()
            || s.closing
            || s.snapping.is_some()
            || s.asks.is_some()
            || s.kept;
        if s.phase != Phase::Playing || s.overdub_next || busy || s.layers == 0 {
            return Err(format!(
                "{name} can't be printed while it records or changes: try again when it just plays"
            ));
        }
        if self.copy.is_some_and(|c| c.to == n) {
            return Err(format!("{name} is still copying in: a moment"));
        }
        if self.layer_recs.unsaved(&self.looper, n) > 0 {
            return Err(format!(
                "{name}'s layers are still being written to the stick: a moment"
            ));
        }
        if s.frames == 0 || s.ticks <= 0 {
            return Err(format!("{name} has no length yet"));
        }
        // Its audio at its own speed: one pass as it plays.
        let sped = (s.frames as f64 * 2f64.powi(-i32::from(s.rate))).round() as usize;
        let bpm = crate::looper_page::bpm_of(s.ticks, sped as i64, self.rate);
        if !mpfree_transport::time::valid_bpm(bpm) {
            return Err(format!(
                "{name}'s tempo, {bpm:.1} BPM, is one MPFree doesn't play"
            ));
        }
        let follow = match s.tempo.follow {
            TempoFollow::Stretch => mpfree_seq::FollowTempo::Stretch,
            TempoFollow::Repitch => mpfree_seq::FollowTempo::Repitch,
        };
        let p = Printing {
            n,
            id,
            version: s.version,
            cell,
            frames: sped,
            ticks: s.ticks,
            bpm,
            level: s.level,
            follow,
            keep_pitch: s.tempo.keep_pitch,
            layers: s.layers,
        };
        self.printer
            .print_take(n, s.version, 2 * s.frames, (s.rate != 0).then_some(sped));
        self.print = Some(p);
        Ok(format!(
            "looper: Loop {} prints to a take clip, {} layer{} at {:.2} BPM",
            n + 1,
            s.layers,
            if s.layers == 1 { "" } else { "s" },
            bpm
        ))
    }

    /// How far the Print's render has got, 0 to 1: the bounce is most of
    /// it.
    pub fn print_progress(&self) -> Option<f32> {
        self.print.as_ref()?;
        Some(self.printer.take_progress(&self.looper))
    }

    /// The loop whose Print is under way, from its render to its cell: its
    /// lasting id and how far it has got, 0 to 1 (its card's "Printing:
    /// 40 %"): the render to 90 %, then its pass going in.
    pub fn print_shown(&self) -> Option<(u128, f32)> {
        match &self.print {
            Some(p) => Some((p.id, self.print_progress().unwrap_or(0.0))),
            None => self.print_bringing.map(|id| (id, 0.95)),
        }
    }

    /// The app's side says which loop's pass is going into its cell, if
    /// one is ([`LoopHost::print_shown`]).
    pub fn print_bringing(&mut self, id: Option<u128>) {
        self.print_bringing = id;
    }

    /// Each period: the Print's pass, once made (its audio, stereo, at the
    /// loop's own tempo, and the Print), or why it was called off (the
    /// loop changed or was cleared while it was bounced). The loop must
    /// still be at the version it was bounced at.
    pub fn take_print(&mut self) -> Option<Result<(Printing, Vec<f32>), String>> {
        let p = self.print.as_ref()?;
        let done = self.printer.take_done()?;
        let p = p.clone();
        self.print = None;
        let name = format!("Loop {}", p.n + 1);
        match done {
            Ok(audio) => {
                let same = self
                    .looper
                    .loop_status(p.n)
                    .is_some_and(|s| s.version == p.version && s.phase == Phase::Playing);
                if !same || audio.len() < 2 * p.frames {
                    self.printer.send(ToPrinter::Drop(None, audio));
                    return Some(Err(format!(
                        "{name} changed while it printed: nothing changed"
                    )));
                }
                Some(Ok((p, audio)))
            }
            Err(why) => Some(Err(format!("{name} wasn't printed: {why}"))),
        }
    }

    /// The Print is called off before its step (its recording didn't come
    /// in, or its cell changed).
    pub fn print_off(&mut self) {
        self.print = None;
        self.printer.take_off();
    }

    /// Print `p`'s step is in, as the time engine's take `txn`: kept, so
    /// that UNDO can bring the loop back from its layers' files, and REDO
    /// print it again. Its slot is freed once no cell names the loop
    /// ([`LoopHost::tend_prints`]). The loop must still be at the version
    /// it was printed at; Err says why not (nothing is kept, and the step
    /// should be taken back).
    pub fn printed(&mut self, txn: TransactionId, p: &Printing) -> Result<(), String> {
        let name = format!("Loop {}", p.n + 1);
        let s = self.looper.loop_status(p.n);
        if s.is_none_or(|s| s.version != p.version)
            || self.on_tracks.id(p.n).map(|i| i.0) != Some(p.id)
        {
            return Err(format!("{name} changed while it printed"));
        }
        let (file, recs) = self.loop_kept(p.n, p.id)?;
        self.prints.retain(|r| r.txn != txn);
        self.prints.push(PrintRecord {
            txn,
            id: p.id,
            n: p.n,
            cell: p.cell,
            file: Some(file),
            recs,
            redo: false,
        });
        self.prints_look = 0;
        Ok(())
    }

    /// Loop `n` (lasting id `id`) as the looper holds it, to bring back
    /// from its layers' files: its shape (no audio), each layer named by
    /// its recording, and those recordings in play order. Err says why
    /// not: it changed, or a layer isn't on the stick yet.
    pub(super) fn loop_kept(&self, n: usize, id: u128) -> Result<(LoopFile, Vec<u128>), String> {
        let name = format!("Loop {}", n + 1);
        let mut file = self
            .looper
            .loop_file_raw(n)
            .ok_or_else(|| format!("{name} changed while it printed"))?;
        file.id = id;
        let mut recs = Vec::with_capacity(file.layers.len());
        for (k, y) in file.layers.iter_mut().enumerate() {
            let info = self
                .looper
                .loop_layer_info(n, k)
                .ok_or_else(|| format!("{name} changed while it printed"))?;
            let rec = self.layer_recs.of(n, &info);
            if rec == 0
                || self.layer_recs.file(n, &info) != crate::loops_on_tracks::FileState::Synced
            {
                return Err(format!("{name}'s layers aren't all on the stick"));
            }
            if let Some(r) = y.raw.as_mut() {
                r.rec = rec;
                r.from = self.layer_recs.sources_of(n, &info).to_vec();
            }
            y.file = format!("loop_{rec:032x}.wav");
            recs.push(rec);
        }
        Ok((file, recs))
    }

    /// The Prints kept for the one history ([`LoopHost::printed`]).
    pub fn prints(&self) -> &[PrintRecord] {
        &self.prints
    }

    /// Whether `txn` is a Print's step whose loop no slot holds, for its
    /// UNDO, or (`redo`) an Overdub's for its REDO: the loop comes back
    /// first ([`LoopHost::begin_print_back`]).
    pub fn print_needs_back(&self, txn: TransactionId, redo: bool) -> bool {
        self.prints
            .iter()
            .any(|r| r.txn == txn && r.redo == redo && self.slot_of(r.id).is_none())
    }

    /// Every period, with the time engine's takes as the one history sees
    /// them (`done`, `redo`) and the project: a printed loop whose step is
    /// in, or an overdubbed take clip's loop whose step is undone, that no
    /// cell or block names is forgotten from its slot (no step of its own,
    /// and the slot is free; an Overdub's once its layers are on the stick,
    /// kept for its REDO); a record whose step the one history can no
    /// longer reach goes. Looks every [`PRINTS_LOOK`] periods; allocates
    /// only an Overdub's record. The line for the log when a slot was
    /// freed.
    pub fn tend_prints(
        &mut self,
        done: &[TransactionId],
        redo: &[TransactionId],
        project: &mpfree_seq::Project,
    ) -> Option<String> {
        if self.prints.is_empty() {
            return None;
        }
        self.prints_look = (self.prints_look + 1) % PRINTS_LOOK;
        if self.prints_look != 1 {
            return None;
        }
        self.prints
            .retain(|r| done.contains(&r.txn) || redo.contains(&r.txn));
        if self.print_back.is_some() || self.looper.room() < 3 {
            return None;
        }
        let mut freed = None;
        for (k, r) in self.prints.iter().enumerate() {
            let Some(n) = self.on_tracks.slot_of(mpfree_seq::LoopId(r.id)) else {
                continue;
            };
            let away = if r.redo {
                redo.contains(&r.txn)
            } else {
                done.contains(&r.txn)
            };
            if !away || project.loop_track(mpfree_seq::LoopId(r.id)).is_some() {
                continue;
            }
            // Its cell's switch to the take plays out first: a track that
            // still sounds it (the audio a period behind the project, and
            // the crossfade) keeps it.
            let idle = self.on_tracks.quiet(n)
                && self.looper.loop_status(n).is_some_and(|s| {
                    s.phase == Phase::Playing && s.loading.is_none() && s.copying.is_none()
                });
            if !idle || self.copy.is_some_and(|c| c.from == n || c.to == n) {
                continue;
            }
            // An Overdub's loop is kept for its REDO from its layers'
            // files: once they are written.
            if r.redo && self.layer_recs.unsaved(&self.looper, n) > 0 {
                continue;
            }
            freed = Some((k, n));
            break;
        }
        let (k, n) = freed?;
        if self.prints[k].redo {
            let (file, recs) = self.loop_kept(n, self.prints[k].id).ok()?;
            self.prints[k].file = Some(file);
            self.prints[k].recs = recs;
        }
        let redo = self.prints[k].redo;
        self.looper.select_loop(n);
        self.looper.command(Command::Forget);
        self.looper.select_loop(self.picked);
        self.on_tracks.let_go(n);
        Some(format!(
            "looper: Loop {} {}: its slot is free",
            n + 1,
            if redo {
                "goes, its cell the take clip again"
            } else {
                "is a take clip now"
            }
        ))
    }

    /// The layers' files of Prints UNDO can still bring back, whose loops
    /// no slot holds: a save names them on its `kept` lines, so the
    /// project's clean-up leaves them.
    pub fn print_files(&self) -> Vec<String> {
        let mut out = Vec::new();
        for r in self.prints.iter().filter(|r| self.slot_of(r.id).is_none()) {
            for y in r.file.iter().flat_map(|f| &f.layers) {
                if !out.contains(&y.file) {
                    out.push(y.file.clone());
                }
            }
        }
        out
    }

    /// UNDO of Print step `txn` brings its loop back first (phase 5e): a
    /// free slot is picked (empty, not loading, holding no cleared loop
    /// kept for Undo), and the layers' recordings to read back from their
    /// files are given, in play order. Err says why not, nothing changed.
    pub fn begin_print_back(&mut self, txn: TransactionId) -> Result<Vec<u128>, String> {
        let r = self
            .prints
            .iter()
            .find(|r| r.txn == txn && r.file.is_some())
            .ok_or("it isn't a Print")?;
        if self.print_back.is_some() || self.print.is_some() {
            return Err("another loop is coming back: a moment".into());
        }
        let free = |n: &usize| {
            self.on_tracks.id(*n).is_none()
                && !self.on_tracks.going(*n)
                && self.copy.is_none_or(|c| c.to != *n)
                && self.looper.loop_status(*n).is_some_and(|s| {
                    s.phase == Phase::Empty
                        && s.loading.is_none()
                        && s.copying.is_none()
                        && s.capturing.is_none()
                        && !s.kept
                })
        };
        // Its own slot if it is free: Loop 1 comes back as Loop 1.
        let slot = std::iter::once(r.n)
            .chain(0..MAX_LOOPS)
            .find(free)
            .ok_or("all 8 loops are in use: clear one first")?;
        let recs = r.recs.clone();
        self.print_back = Some(PrintBack {
            txn,
            slot,
            read: 0.0,
            loading: false,
        });
        Ok(recs)
    }

    /// The loop coming back for UNDO, if one is.
    pub fn print_back(&self) -> Option<PrintBack> {
        self.print_back
    }

    /// The printed loop's layers read back (`audio`, each its layer's
    /// audio as written, in play order) go into the picked slot, launched
    /// off so it stays silent until its cell names it again. Err says why
    /// not (the memory, or a file shorter than its layer); the audio goes
    /// back to the worker either way it doesn't go in.
    pub fn load_print_back(&mut self, audio: Vec<Vec<f32>>) -> Result<String, String> {
        let back = self.print_back.ok_or("no loop is coming back")?;
        let Some(r) = self.prints.iter().find(|r| r.txn == back.txn) else {
            self.print_back = None;
            for a in audio {
                self.printer.send(ToPrinter::Drop(None, a));
            }
            return Err("its Print was let go".into());
        };
        let Some(mut f) = r.file.clone() else {
            self.print_back = None;
            for a in audio {
                self.printer.send(ToPrinter::Drop(None, a));
            }
            return Err("its Print was let go".into());
        };
        let (id, recs) = (r.id, r.recs.clone());
        let from: Vec<[u128; MAX_LAYERS]> = f
            .layers
            .iter()
            .map(|y| {
                let mut m = [0u128; MAX_LAYERS];
                for (a, &b) in m
                    .iter_mut()
                    .zip(y.raw.as_ref().map_or(&[][..], |r| &r.from))
                {
                    *a = b;
                }
                m
            })
            .collect();
        for (y, a) in f.layers.iter_mut().zip(audio) {
            y.audio = a;
        }
        let n = back.slot;
        // Off until its cell names it again: silent on the Loop strip.
        self.looper.launch(n, false, None);
        match self.looper.load(n, f) {
            Ok(()) => {
                self.on_tracks.set(n, id);
                self.layer_recs.opened(&self.looper, n, &recs, &from);
                self.print_back = Some(PrintBack {
                    loading: true,
                    ..back
                });
                Ok(format!(
                    "looper: a printed loop loads back into Loop {}",
                    n + 1
                ))
            }
            Err(f) => {
                self.print_back = None;
                self.printer.send(ToPrinter::DropLoop(f));
                Err("the loops' memory can't hold it now: clear a loop first".into())
            }
        }
    }

    /// The loop coming back is all in: its slot and lasting id. The UNDO
    /// that waited for it goes on.
    pub fn print_back_in(&mut self) -> Option<(usize, u128)> {
        let back = self.print_back.filter(|b| b.loading)?;
        let s = self.looper.loop_status(back.slot)?;
        if s.loading.is_some() {
            return None;
        }
        self.print_back = None;
        let id = self.on_tracks.id(back.slot).map_or(0, |i| i.0);
        (s.phase == Phase::Playing).then_some((back.slot, id))
    }

    /// The share of the loop coming back's files read so far, 0 to 1 (the
    /// one history reads them in turn).
    pub fn print_back_read(&mut self, read: f32) {
        if let Some(b) = self.print_back.as_mut() {
            b.read = read.clamp(0.0, 1.0);
        }
    }

    /// The cell a loop coming back for UNDO turns back into, and how far
    /// it has got, 0 to 1: its files read to a third, then loading (the
    /// cell's "loading" and its line, board 7).
    pub fn print_back_progress(&self) -> Option<((usize, usize), f32)> {
        let back = self.print_back?;
        let r = self.prints.iter().find(|r| r.txn == back.txn)?;
        let p = if back.loading {
            let loaded = self
                .looper
                .loop_status(back.slot)
                .and_then(|s| s.loading)
                .unwrap_or(1.0);
            0.34 + 0.66 * loaded
        } else {
            0.33 * back.read
        };
        Some((r.cell, p))
    }

    /// The loop coming back is called off (a file couldn't be read): the
    /// slot is left as it was.
    pub fn print_back_off(&mut self) {
        self.print_back = None;
    }
}
