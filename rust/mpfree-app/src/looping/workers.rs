//! The worker threads: smart loop end's finds ([`Finder`]) and the prints
//! that keep a loop's pitch at another tempo ([`Printer`]).

use super::*;
use mpfree_looper::TempoFollow;
use mpfree_stretch::budget::{Budget, Cache};
use mpfree_stretch::sched::{self, Priority, Sched};

/// What the worker is asked: a buffer for a bounce, a print at a priority,
/// room for a save's audio, or to drop what the audio loop is done with.
pub(crate) enum ToPrinter {
    Buffer(usize),
    /// A buffer for a Print's bounce (phase 5e).
    TakeBuffer(usize),
    /// A Print's bounce at another speed, resampled by its octaves to
    /// `frames` (phase 5e).
    Octaves(Bounce, usize),
    Print(Bounce, usize, Priority),
    Drop(Option<Print>, Vec<f32>),
    Size(Saved),
    DropSaved(Saved),
    DropLoop(LoopFile),
}

enum FromPrinter {
    Buffer(Vec<f32>),
    TakeBuffer(Vec<f32>),
    /// A Print's bounce resampled by its octaves, or none if it couldn't
    /// be.
    Octaved(Option<Vec<f32>>),
    /// The print for (loop, frames), or why there is none.
    Done(usize, usize, Result<Print, Gone>),
    /// A save with room for every layer's audio.
    Sized(Saved),
}

/// Why a print never came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gone {
    /// The stretch couldn't make it (too short, past its 10x).
    Failed,
    /// The scheduler had no room for it in the budget, or no memory.
    Refused,
    /// The scheduler stopped it (it went away).
    Cancelled,
}

/// The scheduler's kind for the looper's prints (its tempo copies).
const PRINT_KIND: &str = "looper copy";

/// The next printer's number among the scheduler's jobs, so two loopers
/// (tests side by side) never replace each other's job.
static NEXT_OWNER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The job for printer `owner`'s print of loop `n`.
fn print_key(owner: u64, n: usize) -> sched::Key {
    sched::Key::new(PRINT_KIND, (u128::from(owner) << 64) | n as u128)
}

/// Bytes a print `frames` long holds (stereo `f32`).
fn print_bytes(frames: usize) -> u64 {
    (2 * frames * 4) as u64
}

/// A print being made on the process's one scheduler (5d.4), beside the
/// audio tracks' tempo copies and the sampler's Warps, so none of them
/// compete for the cores; what comes of it goes back to the printer.
struct PrintWork {
    n: usize,
    frames: usize,
    job: PrintJob,
    done: Sender<FromPrinter>,
    /// How far it has got (`f32` bits), for the Tempo chip's "copy 40 %"
    /// (5d.4b).
    progress: Arc<std::sync::atomic::AtomicU32>,
}

impl PrintWork {
    fn tell(&self, r: Result<Print, Gone>) {
        let _ = self.done.send(FromPrinter::Done(self.n, self.frames, r));
    }
}

impl sched::Work for PrintWork {
    fn step(&mut self, frames: usize) -> bool {
        let done = self.job.run(frames);
        self.progress.store(
            self.job.progress().to_bits(),
            std::sync::atomic::Ordering::Relaxed,
        );
        done
    }

    fn progress(&self) -> f32 {
        self.job.progress()
    }

    fn finish(self: Box<Self>) {
        let (n, frames, done) = (self.n, self.frames, self.done.clone());
        let r = self.job.finish().ok_or(Gone::Failed);
        let _ = done.send(FromPrinter::Done(n, frames, r));
    }

    fn cancelled(self: Box<Self>) {
        self.tell(Err(Gone::Cancelled));
    }

    /// No room or memory: counted ([`Printer::no_room`]); the reason stays
    /// here, as a string would be freed on the audio thread.
    fn refused(self: Box<Self>, _why: String) {
        self.tell(Err(Gone::Refused));
    }
}

/// One print under way: for loop `n`, `frames` long, from the loop at
/// `version`, at `priority` on the scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    n: usize,
    pub(crate) frames: usize,
    version: u64,
    pub(crate) priority: Priority,
}

/// Smart loop end's finder for the line input and mixes (the smart loop
/// end plan, step 3; [`mpfree_looper::find`]): a thread of its own, not
/// the print worker, which runs one long job at a time at idle priority,
/// so a print can never make Auto miss its moment. One job, made here
/// once, goes back and forth through two one-place channels: the looper
/// fills it when it wants a decision ([`Looper::find_job`]), the thread
/// answers it and sends it back, and the next period hands the answer to
/// the looper ([`Looper::found`]), which drops it if its take has gone.
/// The thread sleeps until asked, at the normal priority, off the sound's
/// cores. Nothing here waits or allocates on the audio thread: an ask
/// made while the job is still out waits for the next period, and the
/// looper keeps the tap when the answer comes too late (counted), as it
/// does if the thread is gone.
pub struct Finder {
    to: Option<SyncSender<Box<FindJob>>>,
    pub(crate) back: Option<Receiver<Box<FindJob>>>,
    /// The job, when it isn't with the thread.
    pub(crate) job: Option<Box<FindJob>>,
    /// Answer on the calling thread instead (tests that step periods far
    /// faster than they would play).
    pub inline: bool,
    /// Jobs answered, and periods an ask waited for the job to come back.
    pub answered: u64,
    pub waited: u64,
    /// The thread couldn't start or has stopped: the looper keeps every
    /// tap its finder would have weighed.
    pub gone: bool,
}

impl Finder {
    pub(crate) fn new(rate: u32) -> Finder {
        let job = Box::new(FindJob::new(mpfree_looper::ends::reach(rate, f64::NAN)));
        let (to, jobs) = sync_channel::<Box<FindJob>>(1);
        let (done, back) = sync_channel::<Box<FindJob>>(1);
        let spawned = std::thread::Builder::new()
            .name("mpfree-find".into())
            .spawn(move || {
                // Normal priority, off the sound's cores.
                let _ = crate::cores::background();
                for mut j in jobs {
                    find(&mut j);
                    if done.send(j).is_err() {
                        break;
                    }
                }
            })
            .is_ok();
        Finder {
            to: spawned.then_some(to),
            back: spawned.then_some(back),
            job: Some(job),
            inline: false,
            answered: 0,
            waited: 0,
            gone: !spawned,
        }
    }

    /// The thread is gone: nothing more goes to it.
    fn lose(&mut self) {
        self.to = None;
        self.back = None;
        self.gone = true;
    }

    /// After the looper's period: an answer back goes to the looper, and
    /// a new ask goes to the thread (or is answered here when `inline`).
    pub(crate) fn tend(&mut self, looper: &mut Looper) {
        if self.job.is_none() {
            match self.back.as_ref().map(Receiver::try_recv) {
                Some(Ok(j)) => {
                    looper.found(&j);
                    self.answered += 1;
                    self.job = Some(j);
                }
                Some(Err(TryRecvError::Disconnected)) => self.lose(),
                _ => {}
            }
        }
        if !self.inline && self.to.is_none() {
            return;
        }
        let Some(mut j) = self.job.take() else {
            if looper.find_wanted() {
                self.waited += 1;
            }
            return;
        };
        if !looper.find_job(&mut j) {
            self.job = Some(j);
            return;
        }
        if self.inline {
            find(&mut j);
            looper.found(&j);
            self.answered += 1;
            self.job = Some(j);
            return;
        }
        if let Some(to) = &self.to {
            match to.try_send(j) {
                Ok(()) => {}
                // (Full can't happen: there is one job, and it was here.)
                Err(TrySendError::Full(j)) => self.job = Some(j),
                Err(TrySendError::Disconnected(j)) => {
                    self.job = Some(j);
                    self.lose();
                }
            }
        }
    }
}

/// Prints made one at a time (see the module notes): a worker thread makes
/// and drops the buffers and hands each print to the process's one
/// scheduler for stretches ([`Sched::shared`]), and the print's memory
/// counts in the one budget for derived audio ([`Cache::Looper`]).
pub struct Printer {
    rate: u32,
    pub(crate) tx: Option<Sender<ToPrinter>>,
    rx: Option<Receiver<FromPrinter>>,
    /// A buffer from the worker, for the next bounce.
    buf: Option<Vec<f32>>,
    pub(crate) asked: bool,
    /// The print under way, and whether its bounce is rendering.
    pub(crate) doing: Option<Wanted>,
    bouncing: bool,
    /// The budget the prints count in (the scheduler's).
    budget: Arc<Budget>,
    /// Each loop's print the budget had no room for (frames, version):
    /// not asked for again until room comes back ([`Printer::tend`]).
    skip: [Option<(usize, u64)>; MAX_LOOPS],
    /// The budget's room when one was skipped ([`Printer::room_left`]):
    /// more, and it has come back.
    room_at_skip: u64,
    /// Loops whose prints Clear copies let go of while they were silent
    /// ([`Printer::clear`]): not made again until they sound.
    cleared: [bool; MAX_LOOPS],
    /// Loops whose cell's launch waits for its print (5d.4d,
    /// [`LoopHost::launch_waits`]): theirs is asked for first, at
    /// [`Priority::Urgent`], and never let go of for room.
    urgent: [bool; MAX_LOOPS],
    /// Prints handed to the looper, ones made too late to use, ones the
    /// stretch couldn't make, and ones the budget had no room for.
    pub made: u64,
    pub stale: u64,
    pub failed: u64,
    pub no_room: u64,
    /// A save the worker made room for.
    pub(crate) sized: Option<Saved>,
    /// How far the print under way has got on the scheduler (`f32` bits).
    progress: Arc<std::sync::atomic::AtomicU32>,
    /// A Print to a take clip (phase 5e, [`Printer::print_take`]): what it
    /// wants, its buffer, and what came of it.
    take: Option<TakeWant>,
    take_buf: Option<Vec<f32>>,
    take_asked: bool,
    take_done: Option<Result<Vec<f32>, &'static str>>,
}

/// A Print's bounce (phase 5e): loop `n` at `version`, a buffer of `need`
/// samples, and at another speed the frames its octaves make (resampled
/// on the worker); whether it is bouncing or being resampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TakeWant {
    n: usize,
    version: u64,
    need: usize,
    octaves: Option<usize>,
    bouncing: bool,
    resampling: bool,
}

impl Printer {
    /// A printer on the process's scheduler and budget.
    pub(crate) fn new(rate: u32) -> Printer {
        Printer::on(rate, None)
    }

    /// A printer on `sched` (and its budget), or the process's: a test
    /// gives it one of its own, so its budget is apart.
    pub(crate) fn on(rate: u32, sched: Option<Sched>) -> Printer {
        let budget = sched.as_ref().map_or_else(Budget::shared, Sched::budget);
        let owner = NEXT_OWNER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let progress = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let told = Arc::clone(&progress);
        let (tx, jobs) = channel::<ToPrinter>();
        let (done, rx) = channel();
        let spawned = std::thread::Builder::new()
            .name("mpfree-print".into())
            .spawn(move || {
                // Off the sound's cores and priority, and after the screen.
                mpfree_lanes::os::idle_job();
                let mut sched = sched;
                for m in jobs {
                    let reply = match m {
                        ToPrinter::Buffer(n) => FromPrinter::Buffer(Vec::with_capacity(n)),
                        ToPrinter::TakeBuffer(n) => FromPrinter::TakeBuffer(Vec::with_capacity(n)),
                        // A Print at another speed (phase 5e): the octaves
                        // alone, as its tempo copies make them (no stretch:
                        // `frames` is its length at its own speed).
                        ToPrinter::Octaves(b, frames) => {
                            let audio = PrintJob::new(&b, rate, frames).ok().and_then(|mut j| {
                                while !j.run(1 << 16) {}
                                j.finish()
                            });
                            drop(b);
                            FromPrinter::Octaved(audio.map(|p| {
                                let mut a = p.audio;
                                a.truncate(2 * p.frames);
                                a
                            }))
                        }
                        ToPrinter::Print(b, frames, priority) => {
                            let n = b.from_loop;
                            // It holds the stretch's copy of the bounce
                            // and what it makes while it runs.
                            let need = print_bytes(b.frames) + 2 * print_bytes(frames);
                            match PrintJob::new(&b, rate, frames) {
                                Ok(job) => {
                                    drop(b);
                                    told.store(0, std::sync::atomic::Ordering::Relaxed);
                                    let work = PrintWork {
                                        n,
                                        frames,
                                        job,
                                        done: done.clone(),
                                        progress: Arc::clone(&told),
                                    };
                                    let s = sched.get_or_insert_with(Sched::shared);
                                    s.submit(
                                        sched::Job::new(print_key(owner, n), priority, work)
                                            .needs(need),
                                    );
                                    continue;
                                }
                                Err(_) => FromPrinter::Done(n, frames, Err(Gone::Failed)),
                            }
                        }
                        ToPrinter::Drop(p, b) => {
                            drop((p, b));
                            continue;
                        }
                        ToPrinter::Size(mut saved) => {
                            for (_, f) in &mut saved.loops {
                                for k in 0..f.layers.len() {
                                    // A copied layer's file holds it (4c.4).
                                    let size = layer_frames(f, k);
                                    if size > 0 {
                                        f.layers[k].audio = vec![0.0; 2 * size];
                                    }
                                }
                            }
                            FromPrinter::Sized(saved)
                        }
                        ToPrinter::DropSaved(saved) => {
                            drop(saved);
                            continue;
                        }
                        ToPrinter::DropLoop(f) => {
                            drop(f);
                            continue;
                        }
                    };
                    if done.send(reply).is_err() {
                        break;
                    }
                }
            })
            .is_ok();
        Printer {
            rate,
            tx: spawned.then_some(tx),
            rx: spawned.then_some(rx),
            buf: None,
            asked: false,
            doing: None,
            bouncing: false,
            budget,
            skip: [None; MAX_LOOPS],
            room_at_skip: 0,
            cleared: [false; MAX_LOOPS],
            urgent: [false; MAX_LOOPS],
            made: 0,
            stale: 0,
            failed: 0,
            no_room: 0,
            sized: None,
            progress,
            take: None,
            take_buf: None,
            take_asked: false,
            take_done: None,
        }
    }

    /// A Print to a take clip (phase 5e): a dry bounce of loop `n` at
    /// `version` into a buffer of `need` samples, once no other bounce
    /// is under way; at another speed resampled to `octaves` frames on the
    /// worker. [`Printer::take_done`] gives it.
    pub(crate) fn print_take(
        &mut self,
        n: usize,
        version: u64,
        need: usize,
        octaves: Option<usize>,
    ) {
        self.take = Some(TakeWant {
            n,
            version,
            need,
            octaves,
            bouncing: false,
            resampling: false,
        });
        self.take_done = None;
    }

    /// The Print's pass once made, or why not.
    pub(crate) fn take_done(&mut self) -> Option<Result<Vec<f32>, &'static str>> {
        self.take_done.take()
    }

    /// The Print is called off; a pass made for it is dropped.
    pub(crate) fn take_off(&mut self) {
        self.take = None;
        if let Some(Ok(a)) = self.take_done.take() {
            self.send(ToPrinter::Drop(None, a));
        }
    }

    /// How far the Print's pass has got, 0 to 1: its bounce to 0.9.
    pub(crate) fn take_progress(&self, looper: &Looper) -> f32 {
        match self.take {
            Some(w) if w.bouncing => 0.9 * looper.bounce_progress().unwrap_or(0.0),
            Some(w) if w.resampling => 0.9,
            Some(_) => 0.0,
            None => 1.0,
        }
    }

    /// One period of a Print's bounce: started once the looper has no
    /// other bounce and the buffer is here; taken once done, and handed
    /// over (or resampled first). Called off if the loop changed or was
    /// cleared. Allocates nothing.
    fn tend_take(&mut self, looper: &mut Looper) {
        let Some(mut w) = self.take else {
            return;
        };
        if w.resampling {
            return;
        }
        if w.bouncing {
            match looper.take_bounce() {
                Some(b) => {
                    w.bouncing = false;
                    if !b.complete || b.version != w.version || b.from_loop != w.n {
                        self.take = None;
                        self.take_done = Some(Err("it changed while it was bounced"));
                        self.send(ToPrinter::Drop(None, b.audio));
                        return;
                    }
                    match w.octaves {
                        Some(frames) => {
                            w.resampling = true;
                            self.take = Some(w);
                            self.send(ToPrinter::Octaves(b, frames));
                        }
                        None => {
                            self.take = None;
                            self.take_done = Some(Ok(b.audio));
                        }
                    }
                }
                None if looper.bounce_progress().is_none() => {
                    self.take = None;
                    self.take_done = Some(Err("it was cleared while it was bounced"));
                }
                None => {}
            }
            return;
        }
        // Its version moved on before the bounce began: called off.
        if looper
            .loop_status(w.n)
            .is_none_or(|s| s.version != w.version)
        {
            self.take = None;
            self.take_done = Some(Err("it changed before it was bounced"));
            return;
        }
        if self.bouncing || looper.bounce_progress().is_some() {
            return;
        }
        match self.take_buf.take() {
            Some(b) if b.capacity() >= w.need => match looper.bounce_print(w.n, b) {
                Ok(()) => {
                    w.bouncing = true;
                    self.take = Some(w);
                }
                Err(b) => self.take_buf = Some(b),
            },
            Some(b) => {
                self.send(ToPrinter::Drop(None, b));
                self.ask_take(w.need);
            }
            None => self.ask_take(w.need),
        }
    }

    fn ask_take(&mut self, samples: usize) {
        if !self.take_asked {
            self.take_asked = true;
            self.send(ToPrinter::TakeBuffer(samples));
        }
    }

    /// The print under way, if any: its loop and how far it has got, 0
    /// while its loop is bounced (the Tempo chip's "copy 40 %", 5d.4b).
    pub(crate) fn making(&self) -> Option<(usize, f32)> {
        let p = if self.bouncing {
            0.0
        } else {
            f32::from_bits(self.progress.load(std::sync::atomic::Ordering::Relaxed)).clamp(0.0, 1.0)
        };
        self.doing.map(|d| (d.n, p))
    }

    /// Loop `n`'s print had no room in the budget, and waits for room.
    pub(crate) fn no_room_for(&self, n: usize) -> bool {
        self.skip.get(n).is_some_and(Option::is_some)
    }

    pub(crate) fn send(&self, m: ToPrinter) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(m);
        }
    }

    /// One period's look after the looper ran at `bpm` (the song's
    /// tempo; a free loop goes by the free clock's, [`tempo_of`]): hand
    /// over what the worker made, take a finished bounce to it, drop old
    /// prints, tell the budget what the prints hold, and start the next
    /// print a loop needs (or take away one it no longer does). A print
    /// for a loop heard goes to the scheduler as [`Priority::Protect`], one
    /// for a loop off or muted as [`Priority::Speculative`], and starts
    /// only if it fits the budget for that priority beside the other
    /// caches, letting go of the prints of silent loops first if it must.
    /// Cheap when nothing changes. It allocates nothing itself; a message
    /// to the worker can (a block of the channel, now and then), and only
    /// goes when a print starts, arrives or is dropped.
    pub(crate) fn tend(&mut self, looper: &mut Looper, bpm: f64) {
        if self.tx.is_none() || bpm.is_nan() || bpm <= 0.0 {
            return;
        }
        let free = looper.free_clock().map(|c| c.bpm);
        for n in 0..MAX_LOOPS {
            if let Some(p) = looper.take_print(n) {
                self.send(ToPrinter::Drop(Some(p), Vec::new()));
            }
            if let Some(f) = looper.take_loaded(n) {
                self.send(ToPrinter::DropLoop(f));
            }
        }
        while let Some(m) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match m {
                FromPrinter::Sized(saved) => self.sized = Some(saved),
                FromPrinter::Buffer(b) => {
                    self.asked = false;
                    self.buf = Some(b);
                }
                FromPrinter::TakeBuffer(b) => {
                    self.take_asked = false;
                    self.take_buf = Some(b);
                }
                FromPrinter::Octaved(a) => {
                    let wanted = self.take.is_some_and(|w| w.resampling);
                    match (a, wanted) {
                        (Some(a), true) => {
                            self.take = None;
                            self.take_done = Some(Ok(a));
                        }
                        (None, true) => {
                            self.take = None;
                            self.take_done = Some(Err("its speed couldn't be made"));
                        }
                        (Some(a), false) => self.send(ToPrinter::Drop(None, a)),
                        (None, false) => {}
                    }
                }
                FromPrinter::Done(n, frames, p) => {
                    let d = self.doing.take();
                    let p = match p {
                        Ok(p) => p,
                        Err(Gone::Failed) => {
                            self.failed += 1;
                            continue;
                        }
                        Err(Gone::Refused) => {
                            self.no_room += 1;
                            if let Some(d) = d.filter(|d| d.n == n) {
                                self.skip_print(n, frames, d.version);
                            }
                            continue;
                        }
                        Err(Gone::Cancelled) => continue,
                    };
                    let now = looper.loop_status(n);
                    let wanted = now.is_some_and(|s| {
                        s.version == p.version
                            && Some(frames)
                                == tempo_of(&s, bpm, free).and_then(|b| want(&s, b, self.rate))
                    });
                    if !wanted {
                        self.stale += 1;
                        self.send(ToPrinter::Drop(Some(p), Vec::new()));
                        continue;
                    }
                    match looper.print(n, Some(p)) {
                        Ok(()) => self.made += 1,
                        Err(p) => self.send(ToPrinter::Drop(p, Vec::new())),
                    }
                }
            }
        }
        if self.bouncing {
            match looper.take_bounce() {
                Some(b) => {
                    self.bouncing = false;
                    let d = self.doing.expect("a print is under way");
                    if b.complete && b.version == d.version {
                        self.send(ToPrinter::Print(b, d.frames, d.priority));
                    } else {
                        self.doing = None;
                        self.send(ToPrinter::Drop(None, b.audio));
                    }
                }
                None if looper.bounce_progress().is_none() => {
                    self.bouncing = false;
                    self.doing = None;
                }
                None => {}
            }
        }
        self.report(looper);
        // A Print to a take clip (phase 5e) bounces when no copy does.
        self.tend_take(looper);
        // Room came back (a cache let copies go, a print of ours went, or
        // the budget grew): what couldn't be made may be now.
        if self.skip.iter().any(Option::is_some) && self.room_left() > self.room_at_skip {
            self.skip = [None; MAX_LOOPS];
        }
        if self.doing.is_some() {
            return;
        }
        // A loop whose launch waits for its print first (5d.4d).
        let urgent = self.urgent;
        let first = (0..MAX_LOOPS).filter(|&n| urgent[n]);
        for n in first.chain((0..MAX_LOOPS).filter(|&n| !urgent[n])) {
            let Some(s) = looper.loop_status(n) else {
                continue;
            };
            let heard = s.on && !s.muted;
            if heard || urgent[n] {
                self.cleared[n] = false;
            }
            // What it will play: a print can wait a pass for its loop point.
            let have = looper.print_coming(n);
            match tempo_of(&s, bpm, free).and_then(|b| want(&s, b, self.rate)) {
                None if have.is_some() && s.phase == Phase::Playing => {
                    let _ = looper.print(n, None);
                }
                None => {}
                // Let go of by Clear copies while silent: made again once
                // it is heard.
                Some(_) if self.cleared[n] => {
                    if have.is_some() {
                        let _ = looper.print(n, None);
                    }
                }
                Some(frames) if have == Some((frames, s.ticks, s.version)) => {}
                Some(frames) if self.skip[n] == Some((frames, s.version)) => {}
                Some(frames) => {
                    let priority = if urgent[n] {
                        Priority::Urgent
                    } else if heard {
                        Priority::Protect
                    } else {
                        Priority::Speculative
                    };
                    let own = looper.print_bytes() as u64 + print_bytes(frames);
                    if !self.budget.fits(Cache::Looper, own, priority) {
                        // The prints of silent loops go first; theirs
                        // counts until they have.
                        if self.let_go(looper, n) > 0 {
                            return;
                        }
                        self.no_room += 1;
                        self.skip_print(n, frames, s.version);
                        continue;
                    }
                    let need = 2 * s.frames;
                    match self.buf.take() {
                        Some(b) if b.capacity() >= need => match looper.bounce_print(n, b) {
                            Ok(()) => {
                                self.doing = Some(Wanted {
                                    n,
                                    frames,
                                    version: s.version,
                                    priority,
                                });
                                self.progress.store(0, std::sync::atomic::Ordering::Relaxed);
                                self.bouncing = true;
                                self.report(looper);
                            }
                            Err(b) => self.buf = Some(b),
                        },
                        Some(b) => {
                            self.send(ToPrinter::Drop(None, b));
                            self.ask(need);
                        }
                        None => self.ask(need),
                    }
                    return;
                }
            }
        }
    }

    /// Tells the budget what the prints hold, and the one under way.
    fn report(&self, looper: &Looper) {
        self.budget
            .set_held(Cache::Looper, looper.print_bytes() as u64);
        self.budget.set_making(
            Cache::Looper,
            self.doing.map_or(0, |d| print_bytes(d.frames)),
        );
    }

    /// The budget's room beside what derived audio holds and what the
    /// other caches have under way (not counting our own print under
    /// way, which comes and goes with each try).
    fn room_left(&self) -> u64 {
        let ours = self.budget.share(Cache::Looper).1;
        let used = self.budget.used().saturating_sub(ours);
        self.budget.total().saturating_sub(used)
    }

    /// Loop `n`'s print `frames` long at `version` had no room: not
    /// asked for again until room comes back.
    fn skip_print(&mut self, n: usize, frames: usize, version: u64) {
        self.skip[n] = Some((frames, version));
        self.room_at_skip = self.room_left();
    }

    /// Lets go of the prints of loops off or muted (but loop `keep`'s):
    /// made again when they are next heard. How many began to go.
    fn let_go(&mut self, looper: &mut Looper, keep: usize) -> usize {
        let mut went = 0;
        for n in 0..MAX_LOOPS {
            let Some(s) = looper.loop_status(n) else {
                break;
            };
            if n == keep || (s.on && !s.muted) || self.urgent[n] || self.cleared[n] {
                continue;
            }
            if looper.print_coming(n).is_some() {
                self.cleared[n] = true;
                let _ = looper.print(n, None);
                went += 1;
            }
        }
        went
    }

    /// System status's Clear copies (Memory, 5c.4) for the looper: the
    /// prints of loops off or muted go, and are made again when the loop
    /// is next heard. How many went. No loop's audio is touched.
    pub(crate) fn clear(&mut self, looper: &mut Looper) -> usize {
        self.let_go(looper, MAX_LOOPS)
    }

    /// Loops whose cell's launch waits for its print (5d.4d): asked for
    /// first, at Urgent, and kept. One marked anew is asked for again even
    /// if it was skipped for room, as Urgent may fill the whole budget.
    pub(crate) fn set_urgent(&mut self, urgent: [bool; MAX_LOOPS]) {
        for n in 0..MAX_LOOPS {
            if urgent[n] && !self.urgent[n] {
                self.skip[n] = None;
            }
        }
        self.urgent = urgent;
    }

    /// Whether loop `n` has the print it needs at the song's tempo `bpm`
    /// (the free clock's for a free loop), or needs none: a launch of its
    /// cell waiting for it may go (5d.4d).
    pub(crate) fn ready_for(&self, looper: &Looper, n: usize, bpm: f64) -> bool {
        let Some(s) = looper.loop_status(n) else {
            return true;
        };
        let free = looper.free_clock().map(|c| c.bpm);
        match tempo_of(&s, bpm, free).and_then(|b| want(&s, b, self.rate)) {
            None => true,
            Some(frames) => looper.print_coming(n) == Some((frames, s.ticks, s.version)),
        }
    }

    fn ask(&mut self, samples: usize) {
        if !self.asked {
            self.asked = true;
            self.send(ToPrinter::Buffer(samples));
        }
    }
}

impl LoopHost {
    /// System status's Clear copies for the loops: the prints (tempo
    /// copies) of loops off or muted go, made again when each is next
    /// heard ([`Printer::clear`]). How many went.
    pub fn clear_copies(&mut self) -> usize {
        self.printer.clear(&mut self.looper)
    }

    /// The loops on cells on Stretch, keep pitch, on the song's clock,
    /// by lasting id, with the tempo each was made at at its speed
    /// (5d.4d): a launch of one's cell at another tempo waits for its
    /// copy. (0, 0.0) where a slot is none. Allocates nothing: the app
    /// hands them to the time engine when they change.
    pub fn keeps(&self) -> [(u128, f64); MAX_LOOPS] {
        use mpfree_looper::{Clock, TempoFollow};
        let ids = self.loop_ids();
        let mut out = [(0, 0.0); MAX_LOOPS];
        for (n, o) in out.iter_mut().enumerate() {
            let Some(s) = self.looper.loop_status(n) else {
                continue;
            };
            let keep = s.tempo.follow == TempoFollow::Stretch && s.tempo.keep_pitch;
            if ids[n] == 0
                || !keep
                || s.clock != Clock::Song
                || s.phase != Phase::Playing
                || s.frames == 0
                || s.ticks <= 0
            {
                continue;
            }
            let sped = (s.frames as f64 * 2f64.powi(-i32::from(s.rate))).round() as i64;
            *o = (ids[n], crate::looper_page::bpm_of(s.ticks, sped, self.rate));
        }
        out
    }

    /// The loops whose cell's launch waits for its copy, by lasting id
    /// (5d.4d, the time engine's `loop_needs`): their prints are asked
    /// for first, at Urgent, and kept ([`Printer::set_urgent`]).
    pub fn launch_waits(&mut self, ids: impl IntoIterator<Item = u128>) {
        let mut urgent = [false; MAX_LOOPS];
        for id in ids {
            if let Some(n) = self.slot_of(id) {
                urgent[n] = true;
            }
        }
        self.printer.set_urgent(urgent);
    }

    /// Whether the loop with lasting id `id` has the copy it needs at the
    /// song's tempo now, or needs none (5d.4d): a launch of its cell may
    /// go. A loop no longer here needs nothing.
    pub fn loop_ready(&self, id: u128) -> bool {
        self.slot_of(id)
            .is_none_or(|n| self.printer.ready_for(&self.looper, n, self.bpm))
    }

    /// Its prints made on `sched` from now on, and counted in its budget:
    /// for a test whose budget is its own.
    #[cfg(test)]
    pub fn print_on(&mut self, sched: Sched) {
        self.printer = Printer::on(self.rate, Some(sched));
    }

    /// What its prints have done: made, too late, failed, no room.
    #[cfg(test)]
    pub fn print_counts(&self) -> (u64, u64, u64, u64) {
        let p = &self.printer;
        (p.made, p.stale, p.failed, p.no_room)
    }
}

/// The loops playing a tempo copy (a print), and of those the ones heard
/// (not off or muted): System status's Memory card (5d.4).
pub fn loop_copies(loops: &[Status]) -> (usize, usize) {
    let playing = loops.iter().filter(|s| s.printed);
    let heard = playing.clone().filter(|s| s.on && !s.muted).count();
    (playing.count(), heard)
}

impl Drop for Printer {
    /// Its prints go with it: the budget no longer counts them.
    fn drop(&mut self) {
        self.budget.set_held(Cache::Looper, 0);
        self.budget.set_making(Cache::Looper, 0);
    }
}

/// The tempo loop `s` plays at: a free loop ([`Clock::Free`]) the free
/// clock's, `free` (None without one), so a tempo change in the song never
/// asks for a print of it; any other the song's, `song`.
fn tempo_of(s: &Status, song: f64, free: Option<f64>) -> Option<f64> {
    match s.clock {
        Clock::Free => free,
        Clock::Song => Some(song),
    }
}

/// The print loop `s` needs at `bpm`: its length then, if that is not its
/// own (within a frame) and it is playing; within the stretch's 10x. At
/// another speed ([`Status::rate`]) it always wants one: the print makes
/// the octaves cleanly, and an overdub waits for it to fit to. A loop on
/// Repitch ([`TempoFollow::Repitch`], 5d.4) plays like tape at any tempo,
/// its pitch going with it: it wants none at its own speed, and at
/// another only the octaves, at its own length, whatever the tempo (a
/// print plays at the transport's pace, like the layers).
pub(crate) fn want(s: &Status, bpm: f64, rate: u32) -> Option<usize> {
    if s.phase != Phase::Playing || s.frames == 0 || s.ticks <= 0 {
        return None;
    }
    // The audio's length once resampled to its speed, which the stretch
    // then takes to `frames`.
    let sped = s.frames as f64 * 2f64.powi(-i32::from(s.rate));
    if s.tempo.follow == TempoFollow::Repitch {
        let own = sped.round() as usize;
        return (s.rate != 0 && own > 0).then_some(own);
    }
    let frames = frames_at(s.ticks, bpm, rate);
    let r = frames as f64 / sped;
    let off = s.rate != 0 || frames.abs_diff(s.frames) > 1;
    (off && (0.1..=10.0).contains(&r)).then_some(frames)
}
