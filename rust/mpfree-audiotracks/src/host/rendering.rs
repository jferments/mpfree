//! Renders through the host: one way to finish a render (the audio tracks
//! rethink, phase 6.0.3; docs/dev/design/renders.md, "One way to finish a
//! render").
//!
//! [`AudioHost::render`] takes a [`RenderDesc`] the worker can make (a
//! recording's frames as they are, the whole recording) and runs the
//! plan's seven steps:
//!
//! 1. **Prepare and reserve:** the description is checked, what it read
//!    must still hold, the take must be here, finished and in memory, and
//!    a lasting id is drawn for what it makes.
//! 2. **Snapshot:** what it read is in the description (`reads`, with
//!    their revisions).
//! 3. **Render:** its source is read out of memory a piece a period into
//!    a buffer the worker made, then a job on the stretch scheduler
//!    ([`RenderWork`]) writes it into a hidden `.render_ID.wav.part` in
//!    the work folder, a piece a step ([`crate::files::RenderFile`]).
//! 4. **Check:** the file holds every sample; what it read still holds,
//!    when the job ends and again once its take has come in.
//! 5. **Make it durable:** synced, renamed `render_ID.wav`, the folder
//!    synced.
//! 6. **Commit:** the take comes in with its provenance, then one step in
//!    the tracks' history plays it wherever its source played
//!    ([`Command::Swap`], ratio 1), which UNDO takes back in one press.
//! 7. **Release:** the buffers go to the worker; the source stays, as the
//!    undo step names it.
//!
//! What it read changing under it commits nothing: its file stays, a
//! recording no lane plays, kept in Recordings at the next start, and the
//! outcome says what changed ([`RenderOutcome::Changed`]). Cancel, a
//! project opening, a full stick or any failure commits nothing and leaves
//! neither a `.part` nor a render file, except once its take is coming
//! in: its file is whole then, and stays as a changed render's does. A
//! crash leaves at most a `.part`, which the next start removes, or a
//! whole render file, which it keeps.
//!
//! Only the audio thread's side is here; nothing it does allocates or
//! frees (descriptions, provenance, names and buffers are moved to the
//! worker to drop).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use mpfree_stretch::sched;

use super::{AudioHost, FromWorker, ToWorker};
use crate::clips::ClipRegion;
use crate::files::{FileView, RenderFile};
use crate::render::{changed, Dep, Provenance, Range, Read, RenderDesc, Runs, Source};
use crate::save::TakeFile;
use crate::{Command, FollowTempo, RecordingId, Region, TakeInfo, MAX_TRACKS};
use mpfree_transport::time::{TempoMap, Tick};

/// The scheduler's kind for the tracks' renders.
pub(super) const RENDER_KIND: &str = "audio tracks render";

/// Host `owner`'s render of recording `rec` on the process's one
/// scheduler. A host renders one at a time, but a cancelled one may still
/// be stopping when the next starts, so the key names the recording too.
pub(super) fn render_key(owner: u16, rec: RecordingId) -> sched::Key {
    sched::Key::new(RENDER_KIND, (rec.0 << 16) | u128::from(owner))
}

/// Why [`AudioHost::render`] didn't start a render. Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderRefused {
    /// A render is under way.
    Busy,
    /// There is no worker thread.
    NoWorker,
    /// The description can't be made as it says ([`RenderDesc::check`]).
    Bad(&'static str),
    /// It needs the live engine: Bounce and Freeze (6.3, 6.4).
    NotOnWorker,
    /// Only a whole recording renders here yet; a part of one comes with
    /// 6.1's tools and their region edits.
    Part,
    /// It reads a clip, a loop, the routes, or a track the host has no
    /// number for ([`AudioHost::set_track_id`]): the host can't check it.
    Reads,
    /// Its recording isn't in these tracks.
    NotHere,
    /// Its recording is still recording.
    Recording,
    /// Its recording plays from its file (streaming): read from there in
    /// a later step.
    OnFile,
    /// What it read has changed since it was described.
    Changed(Dep),
}

/// Why a run can't be consolidated (phase 6.1.3), before anything starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunRefused {
    /// No region in it.
    Empty,
    /// A region crosses its start or its end.
    Straddles,
    /// A region's take is recording, isn't here, or plays from its file.
    NotInMemory,
    /// Its regions don't all play alike: some Off and some following the
    /// tempo, or some on Repitch and some on Stretch.
    Mixed,
    /// A region on Stretch was made at another tempo than the run's: its
    /// stretch to that tempo isn't made here yet.
    StretchFit,
    /// The host has no lasting number for its track.
    NoTrack,
    /// Its tempo isn't one MPFree plays.
    Tempo,
}

impl RunRefused {
    /// Why, in a musician's words, after the thing's name and a colon.
    pub fn words(self) -> &'static str {
        match self {
            RunRefused::Empty => "nothing plays there to consolidate",
            RunRefused::Straddles => "a region runs past where it starts or ends",
            RunRefused::NotInMemory => "a take it plays is recording or plays from its file",
            RunRefused::Mixed => {
                "its regions don't all follow the tempo alike: set them the same first"
            }
            RunRefused::StretchFit => {
                "a region on Stretch was made at another tempo: commit its stretch first"
            }
            RunRefused::NoTrack => "its track isn't ready yet",
            RunRefused::Tempo => "MPFree doesn't play at its tempo",
        }
    }
}

/// Where a run plays: on the song, along its tempo map as it is now; or a
/// clip's, at its own tempo, with frames it rings on for past its end.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::large_enum_variant)] // made once, off the audio thread, never kept
enum RunAt {
    Song(TempoMap),
    Clip { bpm: f64, ring: usize },
}

/// How many times slower than a take's frames are copied a run's are
/// played into its render ([`AudioHost::tend_render`]): playing is the
/// player's work, so a few periods' worth a period, not
/// [`super::READ_SPEED`]'s.
const RUN_SLOWER: usize = 8;

/// What came of a render ([`AudioHost::render_outcome`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderOutcome {
    /// Committed: take `new`, recording `rec`, plays wherever take `old`
    /// played, as one undo step.
    Committed {
        old: u16,
        new: u16,
        rec: RecordingId,
    },
    /// A run consolidated (phase 6.1.3): take `take`, recording `rec`, is
    /// in. On the song (`song`) its region plays where the run was, as one
    /// undo step; for a clip it is the app's to put in the clip.
    Consolidated {
        take: u16,
        rec: RecordingId,
        song: bool,
    },
    /// What it read changed under it, as said: nothing committed; its file
    /// is kept, a recording no lane plays (in Recordings from the next
    /// start).
    Changed(Dep),
    /// It couldn't be made: nothing committed, and no file left.
    Failed(RenderFailure),
    /// Cancelled (or a project opened): nothing committed, and no file
    /// left.
    Cancelled,
}

/// Why a render couldn't be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderFailure {
    /// No work folder: files are off.
    NoWorkFolder,
    /// The stick is full.
    Full,
    /// Writing its file failed otherwise.
    Write,
    /// The scheduler had no memory for it.
    NoMemory,
    /// Its recording couldn't be read.
    Read,
    /// No take place or memory for what it made.
    NoRoom,
    /// Nothing plays its source any more.
    NothingPlaysIt,
    /// The song's tempo changed under a run on Off (whose frames it
    /// renders along the tempo as it was).
    Tempo,
}

/// What a render leaves for the worker to drop: the audio thread never
/// frees them. `remove` asks for its file to go too.
pub(super) struct Leftovers {
    pub desc: Option<RenderDesc>,
    pub prov: Option<Provenance>,
    /// A consolidated run's regions, held only to be dropped on the worker.
    #[allow(dead_code)]
    pub run: Option<Box<Consolidate>>,
    /// Held only to be dropped on the worker.
    #[allow(dead_code)]
    pub name: Option<String>,
    pub path: Option<PathBuf>,
    pub audio: Vec<f32>,
    pub remove: bool,
}

impl Leftovers {
    pub(super) fn audio(audio: Vec<f32>) -> Leftovers {
        Leftovers {
            desc: None,
            prov: None,
            run: None,
            name: None,
            path: None,
            audio,
            remove: false,
        }
    }

    pub(super) fn desc(desc: RenderDesc) -> Leftovers {
        Leftovers {
            desc: Some(desc),
            ..Leftovers::audio(Vec::new())
        }
    }

    /// A description and what it rendered from: a take's frames hold
    /// nothing to drop, a run its regions.
    fn of(desc: RenderDesc, what: What) -> Leftovers {
        Leftovers {
            run: what.run(),
            ..Leftovers::desc(desc)
        }
    }

    /// On the worker: the file goes if asked, only a render's in the work
    /// folder `work`; the rest is dropped.
    pub(super) fn drop_on_worker(self, work: Option<&Path>) {
        if let (true, Some(p), Some(w)) = (self.remove, &self.path, work) {
            let render = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("render_") && n.ends_with(".wav"));
            if render && p.parent() == Some(w) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// A run of regions to make one recording of (phase 6.1.3, Consolidate):
/// what [`AudioHost::consolidate`] renders and commits. Made off the audio
/// thread ([`AudioHost::consolidate_run`], [`AudioHost::consolidate_clip`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Consolidate {
    /// The engine track it is for: the track of its take.
    pub track: usize,
    /// The run's regions, in order, none overlapping, on song ticks (a
    /// clip's on its own ticks from 0).
    pub regions: Vec<Region>,
    /// The tempo map they play along: the song's for a run on Off, else
    /// the one steady tempo the render is made at.
    pub map: TempoMap,
    /// The region made of the render (its take to come): the run's ticks,
    /// from frame 0, at gain 1 with no fades of its own, Off or following
    /// the tempo from the tempo the render is made at.
    pub made: Region,
    /// Frames rendered: the region's, then what rings on past its end
    /// ([`crate::FADE`] on the song; a clip's ring).
    pub frames: usize,
    /// 1 when every take it reads is mono, else 2.
    pub channels: usize,
    /// On the song: its region goes on the track in the same undo step as
    /// its take ([`Command::Consolidate`]). Else a clip's, for the app.
    pub song: bool,
    /// Regions read at another tempo than their own, fitted to it.
    pub fitted: usize,
}

/// What a render makes its recording from.
pub(super) enum What {
    /// A take's frames, as they are (6.0.3).
    Take(TakeInfo),
    /// A run of regions as they play (6.1.3).
    Run(Box<Consolidate>),
}

impl What {
    fn frames(&self) -> usize {
        match self {
            What::Take(t) => t.frames,
            What::Run(r) => r.frames,
        }
    }

    fn channels(&self) -> usize {
        match self {
            What::Take(t) => t.channels,
            What::Run(r) => r.channels,
        }
    }

    fn run(self) -> Option<Box<Consolidate>> {
        match self {
            What::Take(_) => None,
            What::Run(r) => Some(r),
        }
    }
}

/// A render under way, on the audio thread's side.
pub(super) enum Rendering {
    /// Waiting for the worker's buffer for its source.
    Sizing {
        desc: RenderDesc,
        what: What,
        rec: RecordingId,
        at: u64,
    },
    /// Its source being read out of memory, `frame` frames so far.
    Reading {
        desc: RenderDesc,
        what: What,
        rec: RecordingId,
        at: u64,
        audio: Vec<f32>,
        frame: usize,
    },
    /// Its job on the scheduler, which holds the description.
    Making { what: What, rec: RecordingId },
    /// Its take coming in; then the commit.
    Loading {
        desc: RenderDesc,
        old: u16,
        new: u16,
        rec: RecordingId,
        run: Option<Box<Consolidate>>,
    },
}

/// The render side of the host.
pub(super) struct RenderSide {
    pub(super) state: Option<Rendering>,
    pub(super) outcome: Option<RenderOutcome>,
    /// How far its job has got, 0 to 1, as f32 bits.
    pub(super) progress: Arc<AtomicU32>,
    /// Each engine track's lasting number in the project (0: none), for
    /// a render's reads ([`AudioHost::set_track_id`]).
    pub(super) ids: [u32; MAX_TRACKS],
}

impl RenderSide {
    pub(super) fn new() -> RenderSide {
        RenderSide {
            state: None,
            outcome: None,
            progress: Arc::new(AtomicU32::new(0)),
            ids: [0; MAX_TRACKS],
        }
    }
}

impl AudioHost {
    /// Engine track `slot` is the project's track with lasting number
    /// `id` (0: none), so a render's reads can name it
    /// ([`Dep::Track`]). Does not allocate.
    pub fn set_track_id(&mut self, slot: usize, id: u32) {
        if let Some(s) = self.render.ids.get_mut(slot) {
            *s = id;
        }
    }

    /// The engine track the project's track `id` is, if the host knows it.
    pub fn track_slot(&self, id: u32) -> Option<usize> {
        (id != 0)
            .then(|| self.render.ids.iter().position(|&i| i == id))
            .flatten()
    }

    /// The first of `reads` that no longer holds as the tracks stand now
    /// ([`changed`], with [`AudioHost::rev`] and the track numbers set),
    /// or None. A clip, a loop or the routes never hold here (the app's).
    /// Does not allocate.
    pub fn holds(&self, reads: &[crate::render::Read]) -> Option<Dep> {
        changed(reads, |d| self.rev(d, |id| self.track_slot(id)))
    }

    /// Start rendering `desc`, made at `at` (seconds since 1970, for its
    /// provenance): see the module notes. What came of it comes in
    /// [`AudioHost::render_outcome`]. A refusal changes nothing (and the
    /// description goes to the worker to drop). Does not allocate.
    pub fn render(&mut self, desc: RenderDesc, at: u64) -> Result<(), RenderRefused> {
        match self.prepare(&desc) {
            Ok((take, frames)) => {
                self.start_render(desc, What::Take(take), frames * take.channels, at);
                Ok(())
            }
            Err(why) => {
                self.leave(Leftovers::desc(desc));
                Err(why)
            }
        }
    }

    /// The render's first step: a lasting id for what it makes, and the
    /// worker asked for a buffer of `n` samples.
    fn start_render(&mut self, desc: RenderDesc, what: What, n: usize, at: u64) {
        let rec = self.tracks.fresh_rec();
        self.render.outcome = None;
        self.render.progress.store(0, Ordering::Relaxed);
        self.send(ToWorker::RenderBuffer {
            n,
            gen: self.generation,
        });
        self.render.state = Some(Rendering::Sizing {
            desc,
            what,
            rec,
            at,
        });
    }

    /// Start consolidating a run (phase 6.1.3): `job` as
    /// [`AudioHost::consolidate_run`] or [`AudioHost::consolidate_clip`]
    /// made it, `desc` its description, made at `at` (seconds since 1970,
    /// for its provenance). Its regions are played into a buffer the
    /// worker made, a few periods' worth a period, then written and made
    /// durable as a 6.0.3 render is; once its take is in and what it read
    /// still holds, a run on the song becomes its one region in one undo
    /// step ([`Command::Consolidate`]), and a clip's take is the app's to
    /// put in the clip ([`RenderOutcome::Consolidated`]). A refusal
    /// changes nothing. Does not allocate.
    pub fn consolidate(
        &mut self,
        job: Box<Consolidate>,
        desc: RenderDesc,
        at: u64,
    ) -> Result<(), RenderRefused> {
        match self.prepare_run(&job, &desc) {
            Ok(()) => {
                let n = 2 * job.frames;
                self.start_render(desc, What::Run(job), n, at);
                Ok(())
            }
            Err(why) => {
                self.leave(Leftovers {
                    run: Some(job),
                    ..Leftovers::desc(desc)
                });
                Err(why)
            }
        }
    }

    /// Whether a run can start rendering.
    fn prepare_run(&self, job: &Consolidate, desc: &RenderDesc) -> Result<(), RenderRefused> {
        use RenderRefused as No;
        if self.render.state.is_some() {
            return Err(No::Busy);
        }
        if self.tx.is_none() {
            return Err(No::NoWorker);
        }
        desc.check().map_err(No::Bad)?;
        if desc.runs != Runs::Worker {
            return Err(No::NotOnWorker);
        }
        match (&desc.source, job.song) {
            (Source::Regions(_), true) | (Source::Clip(_), false) => {}
            _ => return Err(No::Bad("a run is a track's regions or a clip's")),
        }
        if job.regions.is_empty() || job.frames == 0 || job.track >= MAX_TRACKS {
            return Err(No::Bad("an empty run"));
        }
        let known = |d: &Dep| match *d {
            Dep::Recording(_) | Dep::Project => true,
            Dep::Track(id) => self.track_slot(id).is_some(),
            // A clip's run: the app checks its clip as it takes the take.
            Dep::Clip(_) => !job.song,
            Dep::Loop(_) | Dep::Routes => false,
        };
        if !desc.reads.iter().all(|r| known(&r.dep)) {
            return Err(No::Reads);
        }
        for r in &job.regions {
            let take = self.tracks.take(r.take).ok_or(No::NotHere)?;
            if take.recording {
                return Err(No::Recording);
            }
            if !self.tracks.in_memory(r.take) {
                return Err(No::OnFile);
            }
        }
        match self.holds_audio(&desc.reads, None) {
            Some(d) => Err(No::Changed(d)),
            None => Ok(()),
        }
    }

    /// [`AudioHost::holds`] for the render under way: a clip it read (only
    /// a clip's run reads one, [`Self::prepare_run`]) is the app's to
    /// check, so it is left out; and once its own take `new` has come in, a
    /// track it read is checked as if that take weren't on it yet.
    fn holds_audio(&self, reads: &[crate::render::Read], new: Option<u16>) -> Option<Dep> {
        reads
            .iter()
            .filter(|r| !matches!(r.dep, Dep::Clip(_)))
            .find(|r| {
                let now = match r.dep {
                    Dep::Track(id) => self
                        .track_slot(id)
                        .and_then(|t| self.tracks.track_rev_but(t, new)),
                    d => self.rev(d, |id| self.track_slot(id)),
                };
                now != Some(r.rev)
            })
            .map(|r| r.dep)
    }

    /// The run of engine track `track`'s song regions from tick `from` to
    /// `to` (each wholly inside), to consolidate (phase 6.1.3): its job
    /// and description, or why not. Allocates: for the screen, never the
    /// audio thread. Its regions all Off render along the song's tempo map
    /// as it is now, and its region plays Off; all following the tempo the
    /// same way, at the first one's tempo (the others fitted to it on
    /// Repitch), and its region follows the tempo from there.
    pub fn consolidate_run(
        &self,
        track: usize,
        from: Tick,
        to: Tick,
    ) -> Result<(Box<Consolidate>, RenderDesc), RunRefused> {
        if from >= to {
            return Err(RunRefused::Empty);
        }
        let regions: Vec<Region> = self
            .tracks
            .regions(track)
            .iter()
            .filter(|r| r.end > from && r.start < to)
            .copied()
            .collect();
        if regions.is_empty() {
            return Err(RunRefused::Empty);
        }
        if regions.iter().any(|r| r.start < from || r.end > to) {
            return Err(RunRefused::Straddles);
        }
        let id = self
            .render
            .ids
            .get(track)
            .copied()
            .filter(|&i| i != 0)
            .ok_or(RunRefused::NoTrack)?;
        let rev = self.tracks.track_rev(track).ok_or(RunRefused::NoTrack)?;
        let song = *self.tracks.tempo_map();
        let read = Read {
            dep: Dep::Track(id),
            rev,
        };
        self.run_job(track, regions, (from, to), RunAt::Song(song), read)
    }

    /// An audio clip's regions (on its ticks, `0..length`), to consolidate
    /// (phase 6.1.3): one recording at the clip's own tempo `bpm`, its
    /// regions made at another fitted to it (on Repitch), ringing on past
    /// its end to `last_frame` of its last region's recording as the clip
    /// does (at least [`crate::FADE`] frames, which a looping clip fades
    /// out over). `clip` and `rev` name the clip and its revision, for the
    /// provenance; the app checks its clip as it takes the take, and puts
    /// it in the clip ([`RenderOutcome::Consolidated`]). Allocates: for the
    /// screen.
    #[allow(clippy::too_many_arguments)]
    pub fn consolidate_clip(
        &self,
        track: usize,
        clip_regions: &[ClipRegion],
        length: Tick,
        bpm: f64,
        last_frame: i64,
        clip: u32,
        rev: u64,
    ) -> Result<(Box<Consolidate>, RenderDesc), RunRefused> {
        if clip_regions.is_empty() || length <= 0 {
            return Err(RunRefused::Empty);
        }
        if clip_regions.iter().any(|r| r.start < 0 || r.end > length) {
            return Err(RunRefused::Straddles);
        }
        // As the player places them ([`crate::clips`]): each its take, its
        // made-at tempo its recording's where it says none.
        let mut regions = Vec::with_capacity(clip_regions.len());
        for r in clip_regions {
            let take = self.tracks.take_of(r.rec).ok_or(RunRefused::NotInMemory)?;
            let info = self.tracks.take(take).ok_or(RunRefused::NotInMemory)?;
            let made_at = if info.varied { 0.0 } else { info.bpm };
            regions.push(Region {
                start: r.start,
                end: r.end,
                take,
                src: r.src,
                phase: r.phase,
                gain: r.gain,
                fade_in: r.fade_in,
                fade_out: r.fade_out,
                into: r.into,
                left: r.left,
                follow: r.follow,
                keep_pitch: r.keep_pitch,
                bpm: if r.bpm == 0.0 { made_at } else { r.bpm },
                slip: 0.0,
                reverse: r.reverse,
            });
        }
        let rate = self.tracks.rate();
        let map = TempoMap::constant(bpm).ok_or(RunRefused::Tempo)?;
        let last = regions[regions.len() - 1];
        let len = last.frames_to(&map, last.start as f64, last.end as f64, rate);
        let ends = last.src + last.src_len(len, rate);
        let ring = usize::try_from(last_frame - ends)
            .unwrap_or(0)
            .max(crate::FADE);
        let read = Read {
            dep: Dep::Clip(clip),
            rev,
        };
        self.run_job(track, regions, (0, length), RunAt::Clip { bpm, ring }, read)
    }

    /// A run's job and description.
    fn run_job(
        &self,
        track: usize,
        regions: Vec<Region>,
        (from, to): (Tick, Tick),
        at: RunAt,
        read: Read,
    ) -> Result<(Box<Consolidate>, RenderDesc), RunRefused> {
        let rate = self.tracks.rate();
        let mut channels = 1;
        let mut reads = vec![read];
        for r in &regions {
            let take = self.tracks.take(r.take).ok_or(RunRefused::NotInMemory)?;
            if take.recording || !self.tracks.in_memory(r.take) {
                return Err(RunRefused::NotInMemory);
            }
            channels = channels.max(take.channels);
            let rec = Read {
                dep: Dep::Recording(take.rec),
                rev: take.frames as u64,
            };
            if !reads.contains(&rec) {
                reads.push(rec);
            }
        }
        let first = regions[0];
        let follows = |r: &Region| r.per_tick(rate).is_some();
        let (map, follow, bpm, fitted) = if !regions.iter().any(follows) {
            // As heard: each its frames as recorded, along the song's
            // tempo (a clip's, at its own); made at its takes' tempo
            // where they share one.
            let bpm = if regions.iter().all(|r| r.bpm == first.bpm) {
                first.bpm
            } else {
                0.0
            };
            let map = match at {
                RunAt::Song(map) => map,
                RunAt::Clip { bpm, .. } => TempoMap::constant(bpm).ok_or(RunRefused::Tempo)?,
            };
            (map, FollowTempo::Off, bpm, 0)
        } else if regions
            .iter()
            .all(|r| follows(r) && r.follow == first.follow)
        {
            let tempo = match at {
                RunAt::Song(_) => first.bpm,
                RunAt::Clip { bpm, .. } => bpm,
            };
            let map = TempoMap::constant(tempo).ok_or(RunRefused::Tempo)?;
            let fitted = regions.iter().filter(|r| r.bpm != tempo).count();
            if first.follow == FollowTempo::Stretch && fitted > 0 {
                return Err(RunRefused::StretchFit);
            }
            (map, first.follow, tempo, fitted)
        } else {
            return Err(RunRefused::Mixed);
        };
        let mut made = Region::of(from, to, 0, (0, 0.0), bpm);
        made.follow = follow;
        made.keep_pitch = follow == FollowTempo::Stretch && first.keep_pitch;
        let len = made.frames_to(&map, from as f64, to as f64, rate);
        let (ring, song, source, range) = match at {
            RunAt::Song(_) => {
                let Dep::Track(id) = read.dep else {
                    return Err(RunRefused::NoTrack);
                };
                let range = Range::Song {
                    from: from as f64,
                    to: to as f64,
                    tempo: map.bpm_at(from),
                    shape: crate::copies::shape_of(&map, from as f64, (to - from) as f64),
                };
                (crate::FADE, true, Source::Regions(id), range)
            }
            RunAt::Clip { ring, .. } => {
                let Dep::Clip(id) = read.dep else {
                    return Err(RunRefused::Empty);
                };
                let range = Range::Cycle {
                    ticks: (to - from) as u64,
                };
                (ring, false, Source::Clip(id), range)
            }
        };
        let frames = made.src_len(len, rate).max(0) as usize + ring;
        let desc = RenderDesc {
            source,
            range,
            capture: crate::render::Capture::Alone,
            tail: ring as u64,
            preroll: 0,
            quality: crate::render::Quality {
                interp: if fitted > 0 { crate::READ_VERSION } else { 0 },
                ..Default::default()
            },
            seed: 0,
            reads,
            purpose: crate::render::Purpose::Recording,
            runs: Runs::Worker,
        };
        let job = Consolidate {
            track,
            regions,
            map,
            made,
            frames,
            channels,
            song,
            fitted,
        };
        Ok((Box::new(job), desc))
    }

    /// Whether `desc` can start: its take and frames.
    fn prepare(&self, desc: &RenderDesc) -> Result<(TakeInfo, usize), RenderRefused> {
        use RenderRefused as No;
        if self.render.state.is_some() {
            return Err(No::Busy);
        }
        if self.tx.is_none() {
            return Err(No::NoWorker);
        }
        desc.check().map_err(No::Bad)?;
        if desc.runs != Runs::Worker {
            return Err(No::NotOnWorker);
        }
        let (Source::Recording { rec, frames }, Range::Frames { from, len }) =
            (&desc.source, desc.range)
        else {
            return Err(No::NotOnWorker);
        };
        if from != 0 || len != *frames {
            return Err(No::Part);
        }
        let known = |d: &Dep| match *d {
            Dep::Recording(_) | Dep::Project => true,
            Dep::Track(id) => self.track_slot(id).is_some(),
            Dep::Clip(_) | Dep::Loop(_) | Dep::Routes => false,
        };
        if !desc.reads.iter().all(|r| known(&r.dep)) {
            return Err(No::Reads);
        }
        let take = self
            .tracks
            .take_of(*rec)
            .and_then(|id| self.tracks.take(id))
            .ok_or(No::NotHere)?;
        if take.recording {
            return Err(No::Recording);
        }
        if self.plays_from_file(take.id) {
            return Err(No::OnFile);
        }
        if let Some(d) = self.holds(&desc.reads) {
            return Err(No::Changed(d));
        }
        if take.frames as u64 != *frames {
            return Err(No::Changed(Dep::Recording(*rec)));
        }
        Ok((take, take.frames))
    }

    /// Whether a render is under way.
    pub fn rendering(&self) -> bool {
        self.render.state.is_some()
    }

    /// How far the render under way has got, 0 to 1, roughly: reading its
    /// source is the first tenth, its job to 0.9, its take coming in the
    /// rest. A run's regions (Consolidate) play at a few times their
    /// speed, the longest part, so its reading is the first six tenths
    /// and its job to 0.9.
    pub fn render_progress(&self) -> Option<f32> {
        let reads = |what: &What| match what {
            What::Take(_) => 0.1,
            What::Run(_) => 0.6,
        };
        Some(match self.render.state.as_ref()? {
            Rendering::Sizing { .. } => 0.0,
            Rendering::Reading { what, frame, .. } => {
                reads(what) * (*frame as f32 / what.frames().max(1) as f32).min(1.0)
            }
            Rendering::Making { what, .. } => {
                let made = f32::from_bits(self.render.progress.load(Ordering::Relaxed));
                reads(what) + (0.9 - reads(what)) * made
            }
            Rendering::Loading { .. } => 0.9,
        })
    }

    /// What came of the last render, once: taken by the asking.
    pub fn render_outcome(&mut self) -> Option<RenderOutcome> {
        self.render.outcome.take()
    }

    /// Stop the render under way: nothing is committed, and its `.part`
    /// goes (a take already coming in is forgotten; its file is kept).
    /// Does not allocate.
    pub fn cancel_render(&mut self) {
        if self.stop_render() {
            self.render.outcome = Some(RenderOutcome::Cancelled);
        }
    }

    /// Stops the render under way; whether there was one.
    pub(super) fn stop_render(&mut self) -> bool {
        match self.render.state.take() {
            None => return false,
            Some(Rendering::Sizing { desc, what, .. }) => self.leave(Leftovers::of(desc, what)),
            Some(Rendering::Reading {
                desc, what, audio, ..
            }) => self.leave(Leftovers {
                audio,
                ..Leftovers::of(desc, what)
            }),
            // The job says so when it stops; what it sends is left.
            Some(Rendering::Making { what, rec }) => {
                self.send(ToWorker::CancelRender(rec));
                self.leave(Leftovers {
                    run: what.run(),
                    ..Leftovers::audio(Vec::new())
                });
            }
            Some(Rendering::Loading { desc, new, run, .. }) => {
                self.tracks.command(Command::Forget(new));
                self.leave(Leftovers {
                    run,
                    ..Leftovers::desc(desc)
                });
            }
        }
        true
    }

    /// The tracks were emptied (a project opening, New): the render under
    /// way stops, as Cancelled. A take coming in went with the rest, so
    /// nothing is forgotten here (its id may be the new project's soon).
    pub(super) fn clear_render(&mut self) {
        let stopped = match self.render.state.take() {
            None => false,
            Some(Rendering::Loading { desc, run, .. }) => {
                self.leave(Leftovers {
                    run,
                    ..Leftovers::desc(desc)
                });
                true
            }
            Some(s) => {
                self.render.state = Some(s);
                self.stop_render()
            }
        };
        if stopped {
            self.render.outcome = Some(RenderOutcome::Cancelled);
        }
    }

    /// Things for the worker to drop.
    pub(super) fn leave(&self, l: Leftovers) {
        self.send(ToWorker::RenderLeftovers(l));
    }

    /// The worker made the source's buffer.
    pub(super) fn render_buffer(&mut self, audio: Vec<f32>, gen: u32) {
        match self.render.state.take() {
            Some(Rendering::Sizing {
                desc,
                what,
                rec,
                at,
            }) if gen == self.generation => {
                self.render.state = Some(Rendering::Reading {
                    desc,
                    what,
                    rec,
                    at,
                    audio,
                    frame: 0,
                });
            }
            other => {
                self.render.state = other;
                self.leave(Leftovers::audio(audio));
            }
        }
    }

    /// The source read a piece a period, then handed to the worker; a
    /// take coming in, then the commit.
    pub(super) fn tend_render(&mut self, budget: usize) {
        match self.render.state.take() {
            Some(Rendering::Reading {
                desc,
                what,
                rec,
                at,
                mut audio,
                mut frame,
            }) => {
                let total = what.frames();
                let read = match &what {
                    What::Take(take) => {
                        let ch = take.channels;
                        let to = (frame + budget).min(total);
                        self.tracks
                            .read_take(take.id, frame, &mut audio[frame * ch..to * ch])
                    }
                    What::Run(run) => {
                        // Played, not copied: a period's worth of playing
                        // a few times over.
                        let to = (frame + budget / RUN_SLOWER).min(total);
                        let dst = &mut audio[2 * frame..2 * to];
                        self.tracks
                            .render_run(&run.regions, &run.map, frame as u64, dst);
                        Some(to - frame)
                    }
                };
                match read {
                    Some(n) if frame + n >= total => {
                        let ch = what.channels();
                        if let What::Run(_) = what {
                            if ch == 1 {
                                // Its takes all mono, played on both sides
                                // alike: one side, in place.
                                for i in 0..total {
                                    audio[i] = audio[2 * i];
                                }
                                audio.truncate(total);
                            }
                        }
                        self.send(ToWorker::Render {
                            desc,
                            audio,
                            channels: ch,
                            frames: total,
                            rec,
                            at,
                            gen: self.generation,
                            progress: self.render.progress.clone(),
                        });
                        self.render.state = Some(Rendering::Making { what, rec });
                    }
                    Some(n) => {
                        frame += n;
                        self.render.state = Some(Rendering::Reading {
                            desc,
                            what,
                            rec,
                            at,
                            audio,
                            frame,
                        });
                    }
                    None => {
                        self.leave(Leftovers {
                            audio,
                            ..Leftovers::of(desc, what)
                        });
                        self.render.outcome = Some(RenderOutcome::Failed(RenderFailure::Read));
                    }
                }
            }
            Some(Rendering::Loading {
                desc,
                old,
                new,
                rec,
                run,
            }) => {
                if self.tracks.take(new).is_some() && self.tracks.loading() == 0 {
                    let outcome = match (self.holds_audio(&desc.reads, Some(new)), &run) {
                        (Some(d), _) => {
                            self.tracks.command(Command::Forget(new));
                            RenderOutcome::Changed(d)
                        }
                        (None, Some(job)) => self.commit_run(job, new, rec),
                        (None, None) => {
                            let track = self.tracks.take(old).map(|t| t.track);
                            let plays = track.is_some_and(|t| {
                                self.tracks.regions(t).iter().any(|r| r.take == old)
                            });
                            if plays {
                                self.tracks.command(Command::Swap {
                                    old,
                                    new,
                                    ratio: 1.0,
                                });
                                RenderOutcome::Committed { old, new, rec }
                            } else {
                                self.tracks.command(Command::Forget(new));
                                RenderOutcome::Failed(RenderFailure::NothingPlaysIt)
                            }
                        }
                    };
                    self.render.outcome = Some(outcome);
                    self.leave(Leftovers {
                        run,
                        ..Leftovers::desc(desc)
                    });
                } else if self.tracks.take(new).is_some() || self.coming(new) {
                    self.render.state = Some(Rendering::Loading {
                        desc,
                        old,
                        new,
                        rec,
                        run,
                    });
                } else {
                    self.leave(Leftovers {
                        run,
                        ..Leftovers::desc(desc)
                    });
                    self.render.outcome = Some(RenderOutcome::Failed(RenderFailure::NoRoom));
                }
            }
            other => self.render.state = other,
        }
    }

    /// A consolidated run's take `new` is in, and what it read holds: on
    /// the song its region goes where the run was, as one undo step; a
    /// clip's is the app's. A run on Off is refused if the song's tempo
    /// has moved from the one it rendered along.
    fn commit_run(&mut self, job: &Consolidate, new: u16, rec: RecordingId) -> RenderOutcome {
        if job.song {
            let off = job.made.per_tick(self.tracks.rate()).is_none();
            if off && *self.tracks.tempo_map() != job.map {
                self.tracks.command(Command::Forget(new));
                return RenderOutcome::Failed(RenderFailure::Tempo);
            }
            let region = Region {
                take: new,
                ..job.made
            };
            self.tracks.command(Command::Consolidate { region });
        }
        RenderOutcome::Consolidated {
            take: new,
            rec,
            song: job.song,
        }
    }

    /// The job made the render whole and durable: check, then the take
    /// comes in with its provenance.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn rendered(
        &mut self,
        rec: RecordingId,
        name: String,
        path: PathBuf,
        audio: Vec<f32>,
        desc: RenderDesc,
        prov: Provenance,
        gen: u32,
    ) {
        let mine = matches!(self.render.state, Some(Rendering::Making { rec: r, .. }) if r == rec);
        let gone = |audio, desc, prov, name, path, remove| Leftovers {
            desc: Some(desc),
            prov: Some(prov),
            run: None,
            name: Some(name),
            path: Some(path),
            audio,
            remove,
        };
        if gen != self.generation || !mine {
            // Cancelled, or a project opened: it commits nothing, and its
            // file goes.
            self.leave(gone(audio, desc, prov, name, path, true));
            return;
        }
        let Some(Rendering::Making { what, .. }) = self.render.state.take() else {
            return;
        };
        if let Some(d) = self.holds_audio(&desc.reads, None) {
            // Kept, a recording no lane plays.
            self.leave(Leftovers {
                run: what.run(),
                ..gone(audio, desc, prov, name, path, false)
            });
            self.render.outcome = Some(RenderOutcome::Changed(d));
            return;
        }
        let Some(new) = self.tracks.free_take_id() else {
            self.leave(Leftovers {
                run: what.run(),
                ..gone(audio, desc, prov, name, path, true)
            });
            self.render.outcome = Some(RenderOutcome::Failed(RenderFailure::NoRoom));
            return;
        };
        let channels = what.channels();
        let frames = audio.len() / channels.max(1);
        // A take's render plays where it did, so it is of its group; a
        // run's is a new recording of its own, made at the tempo its
        // region follows from (or its takes' own, on Off).
        let (old, track, group, pass, bpm, varied, anchor) = match &what {
            What::Take(t) => (t.id, t.track, t.group, t.pass, t.bpm, t.varied, t.anchor),
            What::Run(r) => (
                u16::MAX,
                r.track,
                self.tracks.next_group(),
                0,
                r.made.bpm,
                false,
                r.made.start as f64,
            ),
        };
        let k = TakeFile {
            id: new,
            rec,
            track,
            group,
            pass,
            bpm,
            varied,
            anchor,
            frames,
            channels,
            file: String::new(),
            path: None,
            audio,
            prov: None,
        };
        match self.tracks.load_take(k) {
            Ok(()) => {
                self.files.views[new as usize] = Some((rec, FileView::SAVED));
                self.send(ToWorker::Known {
                    rec,
                    take: new,
                    name,
                    path: Some(path),
                    frames,
                    channels,
                });
                self.keep_prov(rec, Some(prov));
                self.render.state = Some(Rendering::Loading {
                    desc,
                    old,
                    new,
                    rec,
                    run: what.run(),
                });
            }
            Err(k) => {
                self.leave(Leftovers {
                    run: what.run(),
                    ..gone(k.audio, desc, prov, name, path, true)
                });
                self.render.outcome = Some(RenderOutcome::Failed(RenderFailure::NoRoom));
            }
        }
    }

    /// Recording `rec`'s job stopped without a render (cancelled, refused,
    /// failed).
    pub(super) fn render_gone(
        &mut self,
        rec: RecordingId,
        why: RenderOutcome,
        l: Leftovers,
        gen: u32,
    ) {
        self.leave(l);
        let mine = matches!(self.render.state, Some(Rendering::Making { rec: r, .. }) if r == rec);
        if gen == self.generation && mine {
            if let Some(Rendering::Making { what, .. }) = self.render.state.take() {
                self.leave(Leftovers {
                    run: what.run(),
                    ..Leftovers::audio(Vec::new())
                });
            }
            self.render.outcome = Some(why);
        }
    }
}

/// A render's job on the scheduler: writes its audio to its file in the
/// work folder a piece a step, then makes it durable and hands it back.
pub(super) struct RenderWork {
    pub desc: Option<RenderDesc>,
    pub prov: Option<Provenance>,
    pub audio: Vec<f32>,
    pub channels: usize,
    pub frames: usize,
    pub rate: u32,
    pub rec: RecordingId,
    pub dir: PathBuf,
    pub file: Option<RenderFile>,
    pub put: usize,
    pub failed: Option<RenderFailure>,
    pub done: Sender<FromWorker>,
    pub gen: u32,
    pub progress: Arc<AtomicU32>,
}

/// An error writing a render's file, as a failure.
fn failure(e: &std::io::Error) -> RenderFailure {
    if e.kind() == std::io::ErrorKind::StorageFull {
        RenderFailure::Full
    } else {
        RenderFailure::Write
    }
}

impl RenderWork {
    fn leftovers(&mut self) -> Leftovers {
        Leftovers {
            desc: self.desc.take(),
            prov: self.prov.take(),
            run: None,
            name: None,
            path: None,
            audio: std::mem::take(&mut self.audio),
            remove: false,
        }
    }

    fn gone(mut self, why: RenderOutcome) {
        if let Some(f) = self.file.take() {
            f.abandon();
        }
        let l = self.leftovers();
        let _ = self.done.send(FromWorker::RenderGone {
            rec: self.rec,
            why,
            leftovers: l,
            gen: self.gen,
        });
    }
}

impl sched::Work for RenderWork {
    fn step(&mut self, frames: usize) -> bool {
        if self.failed.is_some() {
            return true;
        }
        if self.file.is_none() {
            match RenderFile::begin(
                mpfree_stream::fsio::StdFs::new(),
                &self.dir,
                self.rec,
                self.frames,
                self.channels,
                self.rate,
            ) {
                Ok(f) => self.file = Some(f),
                Err(e) => {
                    self.failed = Some(failure(&e));
                    return true;
                }
            }
        }
        let to = (self.put + frames.max(1) * self.channels).min(self.audio.len());
        if let Some(f) = self.file.as_mut() {
            if let Err(e) = f.write(&self.audio[self.put..to]) {
                self.failed = Some(failure(&e));
                return true;
            }
        }
        self.put = to;
        let p = self.put as f32 / self.audio.len().max(1) as f32;
        self.progress.store(p.to_bits(), Ordering::Relaxed);
        self.put >= self.audio.len()
    }

    fn progress(&self) -> f32 {
        self.put as f32 / self.audio.len().max(1) as f32
    }

    fn finish(mut self: Box<Self>) {
        if let Some(why) = self.failed {
            return self.gone(RenderOutcome::Failed(why));
        }
        let Some(file) = self.file.take() else {
            return self.gone(RenderOutcome::Failed(RenderFailure::Write));
        };
        match file.finish() {
            Ok((name, path)) => {
                let l = self.leftovers();
                let m = match (l.desc, l.prov) {
                    (Some(desc), Some(prov)) => FromWorker::Rendered {
                        rec: self.rec,
                        name,
                        path,
                        audio: l.audio,
                        desc,
                        prov,
                        gen: self.gen,
                    },
                    // Never: the job holds both until here.
                    (desc, prov) => FromWorker::RenderGone {
                        rec: self.rec,
                        why: RenderOutcome::Failed(RenderFailure::Write),
                        leftovers: Leftovers {
                            desc,
                            prov,
                            run: None,
                            name: Some(name),
                            path: Some(path),
                            audio: l.audio,
                            remove: true,
                        },
                        gen: self.gen,
                    },
                };
                let _ = self.done.send(m);
            }
            Err(e) => self.gone(RenderOutcome::Failed(failure(&e))),
        }
    }

    fn cancelled(self: Box<Self>) {
        self.gone(RenderOutcome::Cancelled);
    }

    fn refused(self: Box<Self>, _why: String) {
        self.gone(RenderOutcome::Failed(RenderFailure::NoMemory));
    }
}
