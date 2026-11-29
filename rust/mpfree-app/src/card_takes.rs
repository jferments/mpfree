//! Recording to the SD card (S2b phase B2b of the SD card plan,
//! docs/dev/hardware/sd-card-and-internal-drive.md): when the card opens
//! with its `MPFree` folder writable, the audio tracks record each take
//! into the card's work folder, `MPFree/.work/audiotracks`, instead of
//! the stick's, and anything a cut-off run left there is first recovered
//! into the card's `MPFree/Recordings`. With no card, a card that opens
//! read-only, or the card closing, takes record on the stick as before.
//!
//! Before any take records there, the card is marked (B2c): `MPFree/`
//! gets a marker file with a random id if it has none
//! (`mpfree_stream::storage::make_marker`), and the id with the card's
//! volume serial goes to the card's lease ([`Do::Mark`]), so a take that
//! carries on on the stick when the card goes names the card it left its
//! first part on.
//!
//! When a card opens again, read-only (a card pulled out comes back marked
//! as not safely removed) or for saving, its marker is read and the audio
//! tracks are told which card is in ([`Do::Join`]): each take that carried
//! on on the stick when that card went gets its first part back from it,
//! into its file on the stick (B2c's join, the owner's choice of
//! 2026-11-25: nothing is written to the card for it). For saving, after
//! the card's own recovery, which leaves such a part where it is (it is
//! no cut-off take: the take's hole record on the stick names this card),
//! and removes a part whose take is whole on the stick already (its
//! `.joined` record), as it does right after each join while the card is
//! open for saving ([`CardTakes::joined`]). So the card never keeps a
//! second, cut-off copy of a take in its `Recordings` (found in CI,
//! 2026-11-29).
//!
//! The card is asked for once the stick's own recovery is done, if the
//! stick has the write window. An answer that may change (the window
//! failed: the first-start backup running, the internal drive open, no
//! answer in time) is asked again later, a few times, further apart each
//! time; an empty slot, a stick without the service or a card the window
//! refuses is not. A card opened later by the Browser's SD card place
//! takes the takes too.
//!
//! This is the screen's side, and it does no I/O but the recovery's
//! thread: it says what to do ([`Do`]) and the screen does it. The audio
//! tracks move to the new folder only with nothing in flight there
//! (`AudioHost::record_to`), trying again each period meanwhile.
//!
//! Switched on ([`RECORD_ON_CARD`]) at the end of B2c, once a card taken
//! out while a take records on it leaves the pad player running and the
//! take going on on the stick, and Eject card closes it safely.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use mpfree_audiotracks::files::{forget_joined, recover_card, spare_line, Recovered};
use mpfree_stream::storage::{make_marker, read_marker, CardMark};

/// The card's own folder, at its top: the one place on it MPFree saves
/// (the write window's writable folder), read where the card opens
/// read-only.
pub const FOLDER: &str = "MPFree";
/// The card's work folder for the audio tracks, under its `MPFree`
/// folder.
pub const WORK: &str = ".work/audiotracks";
/// Where takes a cut-off run left on the card go, under its `MPFree`
/// folder (the library's Recordings place's folder name).
pub const KEEP: &str = "Recordings";
/// How many times a card whose window failed is asked for again.
pub const TRIES: u32 = 5;
/// The first wait before asking again; each next one is twice as long.
pub const FIRST_WAIT: Duration = Duration::from_secs(30);
/// Whether takes record on the card at all. Off through S2b's B2b (the
/// owner's review, 2026-11-25: the write window then stopped whatever
/// still held a file on a card taken out, which would be the pad player,
/// and a take cut off there had nowhere to go on); on since B2c, which
/// fixed both: the window lets go of a pulled card (B2c1), the take
/// carries on on the stick (B2c2) and is made whole there when the same
/// card is back (B2c7), and Eject card closes it once nothing holds it
/// (B2c8). Off, the card is never asked for here and takes stay on the
/// stick.
pub const RECORD_ON_CARD: bool = true;

/// What the screen is to do.
#[derive(Debug)]
pub enum Do {
    /// A line for the log.
    Say(String),
    /// A line for the musician (and the log).
    Tell(&'static str),
    /// Ask the slot for the card.
    Ask,
    /// Which card the opening is (its marker in `MPFree/`, made if it had
    /// none, and its volume serial), before any take records there: the
    /// screen tells the card's lease, so a take that carries on elsewhere
    /// when the card goes names it.
    Mark(CardMark),
    /// The card `mark` names is in: the audio tracks' takes that carried
    /// on on the stick when it went get their first parts back from it,
    /// looked for in `places` (its work folder, and its `Recordings`,
    /// where an earlier MPFree's recovery may have put one) as well as
    /// where each take's record says.
    Join {
        mark: CardMark,
        places: Vec<PathBuf>,
    },
    /// The audio tracks record each take into this folder from now on.
    RecordTo(PathBuf),
    /// What the card's recovery found, for System status.
    Found(Recovered),
}

type Recovering = Receiver<(PathBuf, std::io::Result<(Recovered, [u8; 16])>)>;
/// A card's marker being read on a thread: its id, if it has one.
type Marking = Receiver<std::io::Result<Option<[u8; 16]>>>;

#[derive(Default)]
enum State {
    /// Takes record on the stick, and the card isn't asked for.
    #[default]
    Off,
    /// Asked for (or to be asked again at `again_at`); `tries` so far.
    Asked {
        tries: u32,
        again_at: Option<Instant>,
    },
    /// The card's work folder is being recovered (and the card's marker
    /// read or made), on a thread; the card's volume serial, as its window
    /// said it, and its `MPFree` folder.
    Recovering(Recovering, Option<u32>, PathBuf),
    /// Takes record into the card's work folder `work`, on the card
    /// `mark` names.
    On { work: PathBuf, mark: CardMark },
}

/// Where the takes record: the stick, or the card's `MPFree` folder.
pub struct CardTakes {
    state: State,
    /// The stick's work folder, once its recovery is done: where takes go
    /// back to.
    stick: Option<PathBuf>,
    /// Takes may record on the card ([`RECORD_ON_CARD`]).
    on: bool,
    /// A card opened read-only: its marker being read, then its volume
    /// serial and the folders a take's part may be in, for [`Do::Join`].
    marking: Option<(Marking, Option<u32>, Vec<PathBuf>)>,
    /// Spare parts being removed from the card's work folder after a join
    /// ([`CardTakes::joined`]), and whether another join came meanwhile.
    forgetting: Option<Receiver<std::io::Result<usize>>>,
    forget_again: bool,
}

impl Default for CardTakes {
    fn default() -> CardTakes {
        CardTakes::new(RECORD_ON_CARD)
    }
}

impl CardTakes {
    /// Takes record on the card when it opens for saving only if `on`.
    pub fn new(on: bool) -> CardTakes {
        CardTakes {
            state: State::Off,
            stick: None,
            on,
            marking: None,
            forgetting: None,
            forget_again: false,
        }
    }

    /// The stick's recovery is done and takes record into `work` there.
    /// With the write window on this stick (`can`), the card is asked for.
    pub fn stick_ready(&mut self, work: PathBuf, can: bool) -> Vec<Do> {
        self.stick = Some(work);
        if !self.on || !can || !matches!(self.state, State::Off) {
            return Vec::new();
        }
        self.state = State::Asked {
            tries: 0,
            again_at: None,
        };
        vec![Do::Ask]
    }

    /// The card opened, its `MPFree` folder at `folder`, writable at
    /// `write` (None: read-only, for `why`), its volume serial `serial` as
    /// its window said it.
    pub fn opened(
        &mut self,
        folder: &Path,
        write: Option<&Path>,
        why: Option<&str>,
        serial: Option<u32>,
    ) -> Vec<Do> {
        if !self.on {
            return Vec::new();
        }
        if write.is_none() && !matches!(self.state, State::Recovering(..) | State::On { .. }) {
            // Read-only: which card it is, for the takes waiting for
            // their first part from it.
            self.read_marker(folder, serial);
        }
        match (&self.state, write) {
            (State::Recovering(..) | State::On { .. }, _) => Vec::new(),
            // Not until the stick's own folder is set up: it comes first.
            (_, Some(_)) if self.stick.is_none() => Vec::new(),
            (_, Some(folder)) => {
                let mpfree = folder.to_path_buf();
                let work = folder.join(WORK);
                let keep = folder.join(KEEP);
                let stick = self.stick.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                let spawned = std::thread::Builder::new()
                    .name("card-recover".into())
                    .spawn(move || {
                        let r = make_marker(&mpfree).and_then(|id| {
                            std::fs::create_dir_all(&work)?;
                            // A window that didn't say the serial: zeros,
                            // as for a card not known.
                            let mark = CardMark {
                                id,
                                serial: serial.unwrap_or(0),
                            };
                            Ok((recover_card(&work, &keep, stick.as_deref(), mark)?, id))
                        });
                        let _ = tx.send((work, r));
                    });
                match spawned {
                    Ok(_) => {
                        self.state = State::Recovering(rx, serial, folder.to_path_buf());
                        vec![Do::Say(format!(
                            "audio tracks: the SD card opened for saving; looking at {} first",
                            folder.join(WORK).display()
                        ))]
                    }
                    Err(e) => {
                        self.state = State::Off;
                        vec![Do::Say(format!(
                            "audio tracks: takes stay on the stick, as the SD card's recovery couldn't start ({e})"
                        ))]
                    }
                }
            }
            (State::Asked { .. }, None) => {
                self.state = State::Off;
                vec![Do::Say(format!(
                    "audio tracks: takes stay on the stick, as the SD card opened read-only ({})",
                    why.unwrap_or("its window doesn't save")
                ))]
            }
            (State::Off, None) => Vec::new(),
        }
    }

    /// Read the marker in the card's `MPFree` folder `folder` on a thread
    /// ([`CardTakes::tick`] hears it).
    fn read_marker(&mut self, folder: &Path, serial: Option<u32>) {
        let mpfree = folder.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("card-marker".into())
            .spawn(move || {
                let _ = tx.send(read_marker(&mpfree));
            });
        self.marking = spawned
            .ok()
            .map(|_| (rx, serial, vec![folder.join(WORK), folder.join(KEEP)]));
    }

    /// The card didn't open; `again` when the answer may change.
    pub fn not_opened(&mut self, again: bool, now: Instant) -> Vec<Do> {
        let State::Asked { tries, .. } = self.state else {
            return Vec::new();
        };
        if !again || tries >= TRIES {
            self.state = State::Off;
            return vec![Do::Say(
                "audio tracks: takes stay on the stick, as the SD card didn't open".into(),
            )];
        }
        let wait = FIRST_WAIT * 2u32.pow(tries);
        self.state = State::Asked {
            tries: tries + 1,
            again_at: Some(now + wait),
        };
        vec![Do::Say(format!(
            "audio tracks: the SD card is asked for again in {} s",
            wait.as_secs()
        ))]
    }

    /// The card closed (taken out, or closed by the system): takes record
    /// on the stick again.
    pub fn closed(&mut self) -> Vec<Do> {
        self.marking = None;
        self.forget_again = false;
        if !matches!(self.state, State::Recovering(..) | State::On { .. }) {
            return Vec::new();
        }
        self.state = State::Off;
        let mut out = vec![Do::Say(
            "audio tracks: the SD card closed; takes record on the stick again".into(),
        )];
        if let Some(w) = &self.stick {
            out.push(Do::RecordTo(w.clone()));
        }
        out
    }

    /// The card was ejected (B2c's Eject card): as [`CardTakes::closed`],
    /// and it isn't asked for again (a later ask would open it again as it
    /// is taken out). The Browser's SD card place opens it when it is back.
    pub fn ejected(&mut self) -> Vec<Do> {
        let out = self.closed();
        if matches!(self.state, State::Asked { .. }) {
            self.state = State::Off;
        }
        out
    }

    /// Once a frame: the card asked for again when due, and the recovery's
    /// or the marker's answer once it comes.
    pub fn tick(&mut self, now: Instant) -> Vec<Do> {
        let mut out = self.marked();
        out.extend(self.tick_state(now));
        out.extend(self.forgot());
        out
    }

    /// A take that carried on on the stick was made whole there (its part
    /// brought back from the card): while the card is open for saving, the
    /// card's spare copy of that part goes from its work folder now, on a
    /// thread, rather than at its next opening. A read-only card keeps it
    /// until then (nothing is written there).
    pub fn joined(&mut self) -> Vec<Do> {
        let (State::On { work, mark }, Some(stick)) = (&self.state, &self.stick) else {
            return Vec::new();
        };
        if self.forgetting.is_some() {
            self.forget_again = true;
            return Vec::new();
        }
        let (work, mark, stick) = (work.clone(), *mark, stick.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("card-forget".into())
            .spawn(move || {
                let _ = tx.send(forget_joined(&work, &stick, mark));
            });
        match spawned {
            Ok(_) => {
                self.forgetting = Some(rx);
                Vec::new()
            }
            Err(e) => vec![Do::Say(format!(
                "audio tracks: the SD card keeps a take's spare first part until it next opens ({e})"
            ))],
        }
    }

    /// The spare parts' removal, once it ends; another started if a join
    /// came meanwhile.
    fn forgot(&mut self) -> Vec<Do> {
        let Some(rx) = &self.forgetting else {
            return Vec::new();
        };
        let got = match rx.try_recv() {
            Err(TryRecvError::Empty) => return Vec::new(),
            Err(TryRecvError::Disconnected) => None,
            Ok(r) => Some(r),
        };
        self.forgetting = None;
        let mut out = match got {
            Some(Ok(0)) | None => Vec::new(),
            Some(Ok(n)) => vec![Do::Say(format!("{} (on the SD card)", spare_line(n)))],
            Some(Err(e)) => vec![Do::Say(format!(
                "audio tracks: a take's spare first part stays in the SD card's work folder until it next opens ({e})"
            ))],
        };
        if std::mem::take(&mut self.forget_again) {
            out.extend(self.joined());
        }
        out
    }

    /// A read-only card's marker, once read: which card is in, for the
    /// takes waiting for their first part from it.
    fn marked(&mut self) -> Vec<Do> {
        let Some((rx, serial, _)) = &self.marking else {
            return Vec::new();
        };
        let got = match rx.try_recv() {
            Err(TryRecvError::Empty) => return Vec::new(),
            Err(TryRecvError::Disconnected) => None,
            Ok(r) => Some(r),
        };
        let serial = *serial;
        let places = self.marking.take().map(|m| m.2).unwrap_or_default();
        match got {
            // A card with no marker holds no take's part.
            None | Some(Ok(None)) => Vec::new(),
            Some(Ok(Some(id))) => {
                let mark = CardMark {
                    id,
                    serial: serial.unwrap_or(0),
                };
                vec![Do::Mark(mark), Do::Join { mark, places }]
            }
            Some(Err(e)) => vec![Do::Say(format!(
                "audio tracks: the SD card's marker couldn't be read ({e}); a take waiting for its first part from it stays as it is"
            ))],
        }
    }

    fn tick_state(&mut self, now: Instant) -> Vec<Do> {
        match &mut self.state {
            State::Asked {
                again_at: Some(t), ..
            } if now >= *t => {
                if let State::Asked { again_at, .. } = &mut self.state {
                    *again_at = None;
                }
                vec![Do::Ask]
            }
            State::Recovering(rx, serial, folder) => match rx.try_recv() {
                Err(TryRecvError::Empty) => Vec::new(),
                Err(TryRecvError::Disconnected) => {
                    self.state = State::Off;
                    vec![Do::Say(
                        "audio tracks: takes stay on the stick, as the SD card's recovery stopped"
                            .into(),
                    )]
                }
                Ok((work, Err(e))) => {
                    self.state = State::Off;
                    vec![Do::Say(format!(
                        "audio tracks: takes stay on the stick, as the SD card's work folder {} couldn't be looked at ({e})",
                        work.display()
                    ))]
                }
                Ok((work, Ok((found, id)))) => {
                    // A window that didn't say the serial: zeros, as for a
                    // card not known.
                    let mark = CardMark {
                        id,
                        serial: serial.unwrap_or(0),
                    };
                    let mut out: Vec<Do> = found
                        .notes
                        .iter()
                        .chain(&found.lines)
                        .map(|l| Do::Say(format!("{l} (on the SD card)")))
                        .collect();
                    if !found.lines.is_empty() {
                        out.push(Do::Tell(
                            "Takes from last time were recovered into the SD card's Recordings",
                        ));
                    }
                    out.push(Do::Found(found));
                    out.push(Do::Mark(mark));
                    // Takes that carried on when this card went get their
                    // first parts back, from where the recovery left them.
                    out.push(Do::Join {
                        mark,
                        places: vec![work.clone(), folder.join(KEEP)],
                    });
                    out.push(Do::Say(format!(
                        "audio tracks: each take is saved to a file as it records, on the SD card, in {}",
                        work.display()
                    )));
                    out.push(Do::RecordTo(work.clone()));
                    self.state = State::On { work, mark };
                    out
                }
            },
            _ => Vec::new(),
        }
    }

    /// Whether the card is in use for the takes (it isn't put away).
    pub fn holds(&self) -> bool {
        matches!(self.state, State::Recovering(..) | State::On { .. }) || self.forgetting.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("mpfree-card-takes-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn record_to(dos: &[Do]) -> Option<&Path> {
        dos.iter().find_map(|d| match d {
            Do::RecordTo(p) => Some(p.as_path()),
            _ => None,
        })
    }

    /// Ticks until the recovery's answer, with a time limit.
    fn until_recovered(c: &mut CardTakes) -> Vec<Do> {
        let t0 = Instant::now();
        loop {
            let dos = c.tick(Instant::now());
            if !dos.is_empty() {
                return dos;
            }
            assert!(t0.elapsed() < Duration::from_secs(10), "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_card_opened_for_saving_takes_the_takes_and_gives_them_back_when_it_closes() {
        let root = scratch("open");
        let (stick, mpfree) = (root.join("stick-work"), root.join("card/MPFree"));
        std::fs::create_dir_all(&mpfree).unwrap();
        let mut c = CardTakes::new(true);
        // The stick first; the card is asked for only with the window.
        assert!(c.stick_ready(stick.clone(), false).is_empty());
        let mut c = CardTakes::new(true);
        let dos = c.stick_ready(stick.clone(), true);
        assert!(matches!(dos.as_slice(), [Do::Ask]));
        assert!(!c.holds());
        // Opened for saving: the card's work folder is made and recovered
        // on a thread, and only then do the takes move there.
        let dos = c.opened(&mpfree, Some(&mpfree), None, Some(0x5EC0_1A2B));
        assert!(record_to(&dos).is_none());
        assert!(c.holds(), "the card stays open while it's recovered");
        let dos = until_recovered(&mut c);
        let work = mpfree.join(WORK);
        assert_eq!(record_to(&dos), Some(work.as_path()));
        assert!(dos.iter().any(|d| matches!(d, Do::Found(_))));
        assert!(work.is_dir());
        // Which card it is, said before the takes move there: its marker,
        // made in MPFree/, and its serial.
        let id = mpfree_stream::storage::read_marker(&mpfree)
            .unwrap()
            .expect("marked");
        let mark = dos
            .iter()
            .position(|d| matches!(d, Do::Mark(m) if *m == CardMark { id, serial: 0x5EC0_1A2B }));
        let to = dos.iter().position(|d| matches!(d, Do::RecordTo(_)));
        assert!(mark.is_some() && mark < to, "{dos:?}");
        // Takes that carried on when this card went are told it is in,
        // their parts looked for in its work folder and its Recordings.
        let join = dos.iter().position(|d| {
            matches!(d, Do::Join { mark, places }
                if mark.id == id && *places == [work.clone(), mpfree.join(KEEP)])
        });
        assert!(join.is_some() && join < to, "{dos:?}");
        assert!(c.holds());
        // Opened again (the browser's place): nothing changes.
        assert!(c
            .opened(&mpfree, Some(&mpfree), None, Some(0x5EC0_1A2B))
            .is_empty());
        // Closed: back to the stick.
        let dos = c.closed();
        assert_eq!(record_to(&dos), Some(stick.as_path()));
        assert!(!c.holds());
        // A card the browser opens later takes the takes again, the same
        // card by its marker, kept.
        assert!(record_to(&c.opened(&mpfree, Some(&mpfree), None, Some(0x5EC0_1A2B))).is_none());
        let dos = until_recovered(&mut c);
        assert_eq!(record_to(&dos), Some(work.as_path()));
        assert!(dos.iter().any(|d| matches!(d, Do::Mark(m) if m.id == id)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_take_cut_off_on_the_card_is_recovered_into_its_recordings_and_said() {
        let root = scratch("recover");
        let mpfree = root.join("MPFree");
        let work = mpfree.join(WORK);
        std::fs::create_dir_all(&work).unwrap();
        // A loop layer a cut-off run left in the card's work folder.
        let wav = mpfree_audiotracks::save::wav(&[0.25f32; 64], 2, 44_100);
        std::fs::write(work.join("loop_00000000000000000000000000000001.wav"), wav).unwrap();
        let mut c = CardTakes::new(true);
        c.stick_ready(root.join("stick"), true);
        c.opened(&mpfree, Some(&mpfree), None, Some(0x5EC0_1A2B));
        let dos = until_recovered(&mut c);
        assert!(mpfree
            .join(KEEP)
            .join("loop_00000000000000000000000000000001.wav")
            .exists());
        assert!(dos
            .iter()
            .any(|d| matches!(d, Do::Say(l) if l.ends_with("(on the SD card)"))));
        assert!(dos.iter().any(|d| matches!(d, Do::Tell(_))));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A take's part on the card: its recording file and checkpoint in
    /// the card's work folder, with a record on the stick naming the card
    /// (`.wav.hole` while the take waits for it, `.wav.joined` once whole),
    /// and the take's own file beside a hole record. Gives the stem.
    fn part(work: &Path, stick: &Path, n: u8, mark: CardMark, record: &str) -> String {
        use mpfree_stream::rec::{stem, Hole, RecFormat, RecId};
        let id = RecId([n; 16]);
        let s = stem("Take", &id);
        std::fs::create_dir_all(work).unwrap();
        std::fs::create_dir_all(stick).unwrap();
        let rec = work.join(format!("{s}.wav.recording"));
        std::fs::write(&rec, [0u8; 8192]).unwrap();
        std::fs::write(work.join(format!("{s}.wav.checkpoint")), [0u8; 8192]).unwrap();
        let h = Hole {
            id,
            frames: 16,
            fmt: RecFormat {
                float: true,
                channels: 2,
                rate: 48_000,
            },
            crc: 0,
            card: mark.id,
            serial: mark.serial,
            from: rec,
        };
        std::fs::write(stick.join(format!("{s}.wav.{record}")), h.encode().unwrap()).unwrap();
        if record == "hole" {
            std::fs::write(stick.join(format!("{s}.wav")), [0u8; 4096]).unwrap();
        }
        s
    }

    /// The card opened for saving after an Eject (found in CI, 2026-11-29):
    /// the parts of takes that carried on on the stick are no cut-off takes.
    /// One still waited for stays where it is, for the join; one whose take
    /// is whole already goes from the card's work folder, as does one made
    /// whole later while the card is open; nothing lands in its Recordings
    /// and nothing is told.
    #[test]
    fn the_parts_of_takes_that_carried_on_are_no_cut_off_takes_on_the_card() {
        let root = scratch("parts");
        let (stick, mpfree) = (root.join("stick-work"), root.join("card/MPFree"));
        let work = mpfree.join(WORK);
        std::fs::create_dir_all(&mpfree).unwrap();
        let id = mpfree_stream::storage::make_marker(&mpfree).unwrap();
        let mark = CardMark {
            id,
            serial: 0x5EC0_1A2B,
        };
        let waits = part(&work, &stick, 1, mark, "hole");
        let whole = part(&work, &stick, 2, mark, "joined");
        let mut c = CardTakes::new(true);
        c.stick_ready(stick.clone(), true);
        c.opened(&mpfree, Some(&mpfree), None, Some(mark.serial));
        let dos = until_recovered(&mut c);
        assert!(!dos.iter().any(|d| matches!(d, Do::Tell(_))), "{dos:?}");
        assert!(
            dos.iter().any(|d| matches!(d, Do::Found(f)
                if f.lines.is_empty() && f.reports.is_empty() && f.found.is_empty())),
            "{dos:?}"
        );
        let said: Vec<&str> = dos
            .iter()
            .filter_map(|d| match d {
                Do::Say(l) => Some(l.as_str()),
                _ => None,
            })
            .collect();
        assert!(said.iter().any(|l| l.contains("1 take whole on the USB stick no longer needs its first part")), "{said:?}");
        assert!(
            said.iter()
                .any(|l| l
                    .contains("1 take that carried on on the USB stick has its first part here")),
            "{said:?}"
        );
        assert!(work.join(format!("{waits}.wav.recording")).is_file());
        assert!(work.join(format!("{waits}.wav.checkpoint")).is_file());
        assert!(!work.join(format!("{whole}.wav.recording")).exists());
        assert!(!work.join(format!("{whole}.wav.checkpoint")).exists());
        assert!(!stick.join(format!("{whole}.wav.joined")).exists());
        assert_eq!(std::fs::read_dir(mpfree.join(KEEP)).unwrap().count(), 0);
        // The waiting take is made whole (its record renamed, as the join
        // does): its spare part goes now, while the card is open.
        std::fs::rename(
            stick.join(format!("{waits}.wav.hole")),
            stick.join(format!("{waits}.wav.joined")),
        )
        .unwrap();
        assert!(c.joined().is_empty());
        assert!(c.holds());
        let t0 = Instant::now();
        let said = loop {
            let dos = c.tick(Instant::now());
            if !dos.is_empty() {
                break dos;
            }
            assert!(t0.elapsed() < Duration::from_secs(10), "no answer");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(
            matches!(said.as_slice(), [Do::Say(l)] if l.contains("1 take whole on the USB stick")),
            "{said:?}"
        );
        assert!(!work.join(format!("{waits}.wav.recording")).exists());
        assert!(!stick.join(format!("{waits}.wav.joined")).exists());
        assert!(
            stick.join(format!("{waits}.wav")).is_file(),
            "the take stays"
        );
        // Closed, or read-only: nothing is removed after a join.
        c.closed();
        let later = part(&work, &stick, 3, mark, "joined");
        assert!(c.joined().is_empty());
        assert!(c.tick(Instant::now()).is_empty());
        assert!(work.join(format!("{later}.wav.recording")).is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_read_only_card_leaves_the_takes_on_the_stick() {
        let mut c = CardTakes::new(true);
        c.stick_ready(PathBuf::from("/stick"), true);
        let dos = c.opened(
            Path::new("/card/MPFree"),
            None,
            Some("the card is not exFAT"),
            None,
        );
        assert!(record_to(&dos).is_none());
        assert!(matches!(dos.as_slice(), [Do::Say(l)] if l.contains("not exFAT")));
        assert!(!c.holds());
        // Closing a card it never used changes nothing.
        assert!(c.closed().is_empty());
    }

    /// A card back read-only (a pulled card comes back marked as not
    /// safely removed): which card it is, by its marker, goes to the audio
    /// tracks for the takes waiting for their first part from it, and
    /// nothing is made or written on it.
    #[test]
    fn a_card_back_read_only_says_which_card_is_in() {
        let root = scratch("back");
        let mpfree = root.join("card/MPFree");
        std::fs::create_dir_all(&mpfree).unwrap();
        let id = mpfree_stream::storage::make_marker(&mpfree).unwrap();
        let mut c = CardTakes::new(true);
        c.stick_ready(root.join("stick"), true);
        let dos = c.opened(&mpfree, None, Some("not safely removed"), Some(0x5EC0_1A2B));
        assert!(record_to(&dos).is_none());
        let dos = until_recovered(&mut c);
        let want = CardMark {
            id,
            serial: 0x5EC0_1A2B,
        };
        assert!(
            matches!(dos.as_slice(), [Do::Mark(m), Do::Join { mark, places }]
                if *m == want && *mark == want
                    && *places == [mpfree.join(WORK), mpfree.join(KEEP)]),
            "{dos:?}"
        );
        assert!(!c.holds(), "a read-only card isn't held for the takes");
        assert!(!mpfree.join(WORK).exists() && !mpfree.join(KEEP).exists());
        // Gone before its marker is read: nothing is said.
        c.opened(&mpfree, None, Some("not safely removed"), Some(0x5EC0_1A2B));
        c.closed();
        assert!(c.tick(Instant::now()).is_empty());
        // A card with no marker holds no take's part: nothing is said,
        // and none is made on a card opened read-only. (Another card, so
        // the app's sources hold no file delete: CI's static step.)
        let unmarked = root.join("other/MPFree");
        std::fs::create_dir_all(&unmarked).unwrap();
        c.opened(
            &unmarked,
            None,
            Some("not safely removed"),
            Some(0x5EC0_1A2B),
        );
        let t0 = Instant::now();
        while c.marking.is_some() {
            assert!(c.tick(Instant::now()).is_empty());
            assert!(t0.elapsed() < Duration::from_secs(10), "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!unmarked.join(mpfree_stream::storage::MARKER).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_ejected_card_is_not_asked_for_again() {
        let mut c = CardTakes::new(true);
        let t0 = Instant::now();
        c.stick_ready(PathBuf::from("/stick"), true);
        c.not_opened(true, t0);
        assert!(matches!(
            c.state,
            State::Asked {
                again_at: Some(_),
                ..
            }
        ));
        // Ejected (opened meanwhile by the Browser): no ask opens it again
        // as it is taken out.
        assert!(c.ejected().is_empty());
        assert!(matches!(c.state, State::Off));
        assert!(c.tick(t0 + FIRST_WAIT * 64).is_empty());
    }

    #[test]
    fn a_window_that_failed_is_asked_again_further_apart_a_few_times() {
        let mut c = CardTakes::new(true);
        let t0 = Instant::now();
        c.stick_ready(PathBuf::from("/stick"), true);
        let mut at = t0;
        let mut waits = Vec::new();
        for _ in 0..TRIES {
            let dos = c.not_opened(true, at);
            assert!(matches!(dos.as_slice(), [Do::Say(_)]));
            // Not before it's due.
            assert!(c.tick(at).is_empty());
            let State::Asked {
                again_at: Some(due),
                ..
            } = c.state
            else {
                panic!("not asked again");
            };
            waits.push(due - at);
            assert!(matches!(c.tick(due).as_slice(), [Do::Ask]));
            assert!(c.tick(due).is_empty(), "asked once");
            at = due;
        }
        assert_eq!(waits.first(), Some(&FIRST_WAIT));
        assert!(waits.windows(2).all(|w| w[1] == w[0] * 2));
        // Then it stops asking.
        c.not_opened(true, at);
        assert!(matches!(c.state, State::Off));
        // An answer that won't change isn't asked again.
        let mut c = CardTakes::new(true);
        c.stick_ready(PathBuf::from("/stick"), true);
        c.not_opened(false, t0);
        assert!(matches!(c.state, State::Off));
        assert!(c.tick(t0 + Duration::from_secs(3600)).is_empty());
    }

    /// Switched off (as B2b landed, until B2c): the card is never asked
    /// for, a card the Browser opens takes nothing, and it isn't held.
    #[test]
    fn switched_off_the_card_takes_nothing() {
        let root = scratch("off");
        let mpfree = root.join("card/MPFree");
        std::fs::create_dir_all(&mpfree).unwrap();
        let mut c = CardTakes::new(false);
        assert!(c.stick_ready(root.join("stick"), true).is_empty());
        assert!(c
            .opened(&mpfree, Some(&mpfree), None, Some(0x5EC0_1A2B))
            .is_empty());
        assert!(c
            .opened(&mpfree, None, Some("read-only"), Some(0x5EC0_1A2B))
            .is_empty());
        assert!(c.marking.is_none(), "nothing read from the card");
        assert!(!c.holds());
        assert!(c.tick(Instant::now()).is_empty());
        assert!(c.closed().is_empty());
        assert!(!mpfree.join(WORK).exists(), "nothing made on the card");
        assert!(!mpfree.join(mpfree_stream::storage::MARKER).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_moves_before_the_sticks_own_folder_is_set_up() {
        let root = scratch("early");
        let mut c = CardTakes::new(true);
        // The browser opened the card before the stick's recovery was done.
        assert!(c.opened(&root, Some(&root), None, None).is_empty());
        assert!(!c.holds());
        let _ = std::fs::remove_dir_all(&root);
    }
}
