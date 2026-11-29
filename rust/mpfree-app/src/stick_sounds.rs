//! The kits' sounds left on the stick (sampler plan step 22c), the Sample
//! page's side of Dev's "Pads from the stick".
//!
//! A project's sound set to Prefer streaming, or one that doesn't fit in
//! memory, opens with none of its samples in memory
//! ([`mpfree_sampler::model::Source::not_loaded`]) when the switch is on
//! and its file can play from the stick ([`candidate`]). [`StickSounds`]
//! keeps each such sound's file and where it stands with the audio tracks'
//! stream thread, which opens it on one of the sampler's own sources and
//! holds its starts in the cache ([`SamplerAsk`]):
//!
//! - Each kit view the page builds says which sounds its pads play from
//!   the stick and how fast and from where ([`EngineView::stream_plans`]):
//!   a sound not asked for yet is opened, one asked to play faster or from
//!   a new start is held again ([`StickSounds::plan`]).
//! - A layer plays from the stick once its sound's starts are held
//!   ([`StickSounds::stream_of`], given to [`EngineView::set_streams`]).
//! - A sound that can't play from the stick loads whole
//!   ([`StickSounds::take_loads`]): a layer that reads it another way
//!   ([`EngineView::needs_loading`]), its file failing the stream thread's
//!   check, its starts not fitting or given back for room. Once loaded
//!   ([`StickSounds::loaded`]) it is closed on the stream thread.
//! - A sound whose file isn't there any more (the stick came out: the
//!   Sample page looks every few seconds, and a whole load can find it
//!   gone) is away ([`StickSounds::away`]): it closes on the stream
//!   thread, nothing loads it and its pads are silent, until the page
//!   finds it back ([`StickSounds::back`]) and it is asked for again (step
//!   22's canvas, board "The line").
//!
//! Nothing here allocates on the sound thread: the asks and answers travel
//! as the screen's actions and the sound loop's messages.

use std::path::{Path, PathBuf};

use mpfree_audiotracks::streaming::{SamplerAnswer, SamplerAsk};
use mpfree_sampler::engine::{EngineView, StreamPlan};
use mpfree_sampler::model::SourceId;
use mpfree_stream::msg::SAMPLER_SOURCES;
use mpfree_stream::policy::{Class, TopSpeed};

/// A sound file that could play from the stick at `rate` Hz: its id (the
/// file is named by it, `<32 hex digits>.wav`), channels and frames, read
/// from its header only. None if it is named another way (an older build's
/// 64-bit id, which loads whole and keeps that file), isn't a sound file
/// the stream layer reads, is at another rate (the sampler converts those
/// as they load), or isn't mono or stereo.
pub fn candidate(file: &str, path: &Path, rate: u32) -> Option<(SourceId, u8, u64)> {
    let hex = file.strip_suffix(".wav")?;
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let id = SourceId(u128::from_str_radix(hex, 16).ok()?);
    let mut f = std::fs::File::open(path).ok()?;
    let l = mpfree_stream::format::layout(&mut f).ok()?;
    let ok = l.rate == rate && (l.channels == 1 || l.channels == 2) && l.frames > 0 && !l.cut_short;
    ok.then_some((id, l.channels as u8, l.frames))
}

/// A sound left on the stick, as the open found it.
#[derive(Clone, Debug, PartialEq)]
pub struct OnStick {
    pub id: SourceId,
    pub path: PathBuf,
    pub rate: u32,
    pub channels: u8,
    pub frames: u64,
}

/// Where a sound left on the stick stands with the stream thread.
#[derive(Clone, Debug, PartialEq)]
enum State {
    /// Not asked for yet.
    New,
    /// Asked to open (the ask's number) for this top and these starts.
    Opening {
        ask: u32,
        top: f64,
        starts: Vec<u64>,
    },
    /// Open at `gen`, its starts for `top` and `starts` held (or not yet,
    /// while `asked` to hold them again).
    Open {
        gen: u32,
        held: bool,
        asked: bool,
        top: f64,
        starts: Vec<u64>,
    },
    /// It can't play from the stick: it loads whole.
    Whole,
    /// Its file isn't there (the stick came out): it is closed on the
    /// stream thread and nothing loads it until it is back.
    Away,
}

#[derive(Clone, Debug)]
struct Sound {
    on: OnStick,
    /// The sampler's stream source it opens on.
    source: u16,
    state: State,
}

/// The kits' sounds left on the stick and where each stands.
#[derive(Debug, Default)]
pub struct StickSounds {
    sounds: Vec<Sound>,
    asks: Vec<SamplerAsk>,
    loads: Vec<OnStick>,
    /// Sounds that were to load whole with every sampler source taken
    /// ([`StickSounds::add`]) whose file wasn't there: they load when it
    /// is back.
    gone: Vec<OnStick>,
    next_ask: u32,
    /// Lines for the log.
    pub lines: Vec<String>,
}

impl StickSounds {
    pub fn new() -> StickSounds {
        StickSounds::default()
    }

    /// Keep `on` (an open found it on the stick). A sound already kept
    /// stays as it is. With every sampler source taken it loads whole.
    pub fn add(&mut self, on: OnStick) {
        if self.sounds.iter().any(|s| s.on.id == on.id) {
            return;
        }
        let taken = |n: u16| self.sounds.iter().any(|s| s.source == n);
        match SAMPLER_SOURCES.map(|n| n as u16).find(|&n| !taken(n)) {
            Some(source) => self.sounds.push(Sound {
                on,
                source,
                state: State::New,
            }),
            None => {
                self.lines.push(format!(
                    "sample: every one of the {} sounds the pads may play from the stick is taken, so one loads whole",
                    SAMPLER_SOURCES.len()
                ));
                self.loads.push(on);
            }
        }
    }

    /// Only the sounds `keep` names stay (the kits changed): the others
    /// close on the stream thread.
    pub fn keep_only(&mut self, keep: impl Fn(SourceId) -> bool) {
        let mut i = 0;
        while i < self.sounds.len() {
            if keep(self.sounds[i].on.id) {
                i += 1;
            } else {
                let s = self.sounds.swap_remove(i);
                self.close(&s);
            }
        }
        self.loads.retain(|l| keep(l.id));
        self.gone.retain(|l| keep(l.id));
    }

    /// Where `id`'s file is, while it is left on the stick: a save into
    /// another folder copies it from there.
    pub fn path(&self, id: SourceId) -> Option<&Path> {
        self.sounds
            .iter()
            .map(|s| &s.on)
            .chain(&self.loads)
            .chain(&self.gone)
            .find(|o| o.id == id)
            .map(|o| o.path.as_path())
    }

    /// The stream source `id` plays from, once its starts are held: for
    /// [`EngineView::set_streams`].
    pub fn stream_of(&self, id: SourceId) -> Option<u16> {
        self.sounds
            .iter()
            .find(|s| s.on.id == id)
            .filter(|s| matches!(s.state, State::Open { held: true, .. }))
            .map(|s| s.source)
    }

    /// After a kit's view is built and given its streams: open the sounds
    /// its pads play from the stick that aren't open yet, hold again those
    /// it reads faster or from a start not held, and load whole those it
    /// needs in memory. True if a sound's place changed at once (one
    /// loading whole now), so other kits' views may need building again.
    pub fn plan(&mut self, view: &EngineView) -> bool {
        let plans = view.stream_plans();
        for p in &plans {
            self.ask_for(p);
        }
        let mut changed = false;
        for id in view.needs_loading() {
            let planned = plans.iter().any(|p| p.source == id);
            changed |= self.needs_whole(id, planned);
        }
        changed
    }

    fn ask_for(&mut self, p: &StreamPlan) {
        let Some(i) = self.sounds.iter().position(|s| s.on.id == p.source) else {
            return;
        };
        let s = &mut self.sounds[i];
        match &mut s.state {
            State::New => {
                self.next_ask = self.next_ask.wrapping_add(1);
                let ask = self.next_ask;
                self.asks.push(SamplerAsk::Open {
                    ask,
                    source: s.source,
                    path: s.on.path.clone(),
                    channels: usize::from(s.on.channels),
                    frames: s.on.frames,
                    rate: s.on.rate,
                    class: Class::KitSound,
                    top: TopSpeed::new(p.top),
                    starts: p.starts.clone(),
                });
                s.state = State::Opening {
                    ask,
                    top: p.top,
                    starts: p.starts.clone(),
                };
            }
            State::Open {
                gen,
                asked: asked @ false,
                top,
                starts,
                ..
            } if p.top > *top || p.starts.iter().any(|a| !starts.contains(a)) => {
                // Held again for every kit that plays it: the fastest and
                // every start.
                *top = top.max(p.top);
                for &a in &p.starts {
                    if !starts.contains(&a) {
                        starts.push(a);
                    }
                }
                starts.sort_unstable();
                *asked = true;
                self.asks.push(SamplerAsk::Hold {
                    source: s.source,
                    gen: *gen,
                    top: TopSpeed::new(*top),
                    starts: starts.clone(),
                });
            }
            _ => {}
        }
    }

    /// `id` must be in memory (the Sample page edits it, or the switch
    /// went off): it loads whole now, whatever stands, unless it is away.
    /// True if it wasn't loading whole already.
    pub fn load(&mut self, id: SourceId) -> bool {
        match self.sounds.iter().position(|s| s.on.id == id) {
            Some(i) if self.sounds[i].state != State::Away => self.go_whole(i, None),
            _ => false,
        }
    }

    /// Sound `id`'s file isn't there now (the stick came out): it closes
    /// on the stream thread, and nothing plays or loads it until it is
    /// [`StickSounds::back`]. True if it wasn't away already; false for a
    /// sound not kept here (loaded whole meanwhile).
    pub fn away(&mut self, id: SourceId) -> bool {
        let Some(s) = self.sounds.iter_mut().find(|s| s.on.id == id) else {
            return false;
        };
        if s.state == State::Away {
            return false;
        }
        if let State::Open { gen, .. } = s.state {
            self.asks.push(SamplerAsk::Close {
                source: s.source,
                gen,
            });
        }
        s.state = State::Away;
        self.loads.retain(|l| l.id != id);
        true
    }

    /// Loading `on` whole found its file gone: it is away, kept here or
    /// not (one that was to load with every sampler source taken). True if
    /// it wasn't away already.
    pub fn gone_whole(&mut self, on: OnStick) -> bool {
        if self.sounds.iter().any(|s| s.on.id == on.id) {
            return self.away(on.id);
        }
        if self.gone.iter().any(|g| g.id == on.id) {
            return false;
        }
        self.gone.push(on);
        true
    }

    /// Sound `id`'s file is there again (the stick is back): it is asked
    /// for as it was when the project opened, by the next view that plays
    /// it, or loads whole if it was to. True if it was away.
    pub fn back(&mut self, id: SourceId) -> bool {
        if let Some(s) = self
            .sounds
            .iter_mut()
            .find(|s| s.on.id == id && s.state == State::Away)
        {
            s.state = State::New;
            return true;
        }
        match self.gone.iter().position(|g| g.id == id) {
            Some(i) => {
                let on = self.gone.swap_remove(i);
                self.loads.push(on);
                true
            }
            None => false,
        }
    }

    /// Whether sound `id`'s file was found gone: its pads are silent.
    pub fn is_away(&self, id: SourceId) -> bool {
        self.sounds
            .iter()
            .any(|s| s.on.id == id && s.state == State::Away)
            || self.gone.iter().any(|g| g.id == id)
    }

    /// Every sound kept here, away or not, and each that waits in `gone`:
    /// what the Sample page looks for on the stick.
    pub fn watched(&self) -> Vec<OnStick> {
        self.sounds
            .iter()
            .map(|s| s.on.clone())
            .chain(self.gone.iter().cloned())
            .collect()
    }

    /// A layer needs `id` in memory: it loads whole, unless it is still
    /// being opened or held again for layers that play it from the stick
    /// (`planned`: they do once it is held) or is loading whole already.
    /// True if it loads whole now.
    fn needs_whole(&mut self, id: SourceId, planned: bool) -> bool {
        match self.sounds.iter().position(|s| s.on.id == id) {
            Some(i) => match self.sounds[i].state {
                State::New if !planned => self.go_whole(i, None),
                State::Open { asked: false, .. } => self.go_whole(i, None),
                _ => false,
            },
            None => false,
        }
    }

    /// Sound `i` loads whole (said with `why`, if any), once, and closes
    /// on the stream thread if it is open there. True if it wasn't loading
    /// whole already.
    fn go_whole(&mut self, i: usize, why: Option<String>) -> bool {
        let s = &mut self.sounds[i];
        if s.state == State::Whole {
            return false;
        }
        if let State::Open { gen, .. } = s.state {
            self.asks.push(SamplerAsk::Close {
                source: s.source,
                gen,
            });
        }
        s.state = State::Whole;
        if let Some(why) = why {
            self.lines.push(format!(
                "sample: a sound left on the stick loads whole: {why}"
            ));
        }
        self.loads.push(s.on.clone());
        true
    }

    /// The stream thread's answer. True if a sound's place changed, so the
    /// kits that use it need their views built again.
    pub fn answer(&mut self, a: SamplerAnswer) -> bool {
        match a {
            SamplerAnswer::Open {
                ask,
                source,
                gen,
                held,
            } => {
                let Some(i) = self.sounds.iter().position(|s| {
                    s.source == source
                        && matches!(s.state, State::Opening { ask: a, .. } if a == ask)
                }) else {
                    // An answer for a sound that went since: it closes.
                    self.asks.push(SamplerAsk::Close { source, gen });
                    return false;
                };
                let State::Opening { top, starts, .. } =
                    std::mem::replace(&mut self.sounds[i].state, State::New)
                else {
                    unreachable!("matched above")
                };
                self.sounds[i].state = State::Open {
                    gen,
                    held,
                    asked: false,
                    top,
                    starts,
                };
                if !held {
                    self.go_whole(
                        i,
                        Some("its starts don't fit in the stick's cache".to_string()),
                    );
                }
                true
            }
            SamplerAnswer::Failed { ask, source, why } => {
                match self.sounds.iter().position(|s| {
                    s.source == source
                        && matches!(s.state, State::Opening { ask: a, .. } if a == ask)
                }) {
                    Some(i) => self.go_whole(i, Some(why)),
                    None => false,
                }
            }
            SamplerAnswer::Held { source, gen, held } => {
                let Some(i) = self.open_at(source, gen) else {
                    return false;
                };
                if let State::Open { held: h, asked, .. } = &mut self.sounds[i].state {
                    *h = held;
                    *asked = false;
                }
                if !held {
                    self.go_whole(
                        i,
                        Some("its starts don't fit in the stick's cache".to_string()),
                    );
                }
                true
            }
            SamplerAnswer::GivenBack { source, gen } => match self.open_at(source, gen) {
                Some(i) => {
                    self.go_whole(
                        i,
                        Some("the stick's cache needed its starts' room".to_string()),
                    );
                    true
                }
                None => false,
            },
        }
    }

    fn open_at(&self, source: u16, gen: u32) -> Option<usize> {
        self.sounds.iter().position(|s| {
            s.source == source && matches!(s.state, State::Open { gen: g, .. } if g == gen)
        })
    }

    /// `id` is in memory now (loaded whole, or the kits no longer use it):
    /// it is no longer on the stick, and closes there.
    pub fn loaded(&mut self, id: SourceId) {
        self.loads.retain(|l| l.id != id);
        if let Some(i) = self.sounds.iter().position(|s| s.on.id == id) {
            let s = self.sounds.swap_remove(i);
            self.close(&s);
        }
    }

    fn close(&mut self, s: &Sound) {
        if let State::Open { gen, .. } = s.state {
            self.asks.push(SamplerAsk::Close {
                source: s.source,
                gen,
            });
        }
    }

    /// What to ask the stream thread, oldest first.
    pub fn take_asks(&mut self) -> Vec<SamplerAsk> {
        std::mem::take(&mut self.asks)
    }

    /// The sounds to load whole, each once.
    pub fn take_loads(&mut self) -> Vec<OnStick> {
        std::mem::take(&mut self.loads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mpfree_sampler::model::{Layer, Pad, Project, Region, Source};

    const RATE: u32 = 48_000;

    /// A kit whose pad 0 plays `s` left on the stick straight through, pad 1
    /// an octave up, and pad 2 backwards (which the stick can't play), if
    /// `reversed`.
    fn kit(s: &Source, reversed: bool) -> Project {
        let off = Source::not_loaded("long", s.id(), RATE, 2, s.frames()).unwrap();
        let mut p = Project::new();
        p.add_source(off);
        let one = Region::whole(s);
        let mut up = Region::whole(s);
        up.tune_cents = 1_200;
        p.set_pad(0, Some(Pad::new("one", Layer::new(one))), None)
            .unwrap();
        p.set_pad(1, Some(Pad::new("up", Layer::new(up))), None)
            .unwrap();
        if reversed {
            let mut back = Region::whole(s);
            back.reverse = true;
            p.set_pad(2, Some(Pad::new("back", Layer::new(back))), None)
                .unwrap();
        }
        p
    }

    fn sound() -> Source {
        let data: Vec<f32> = (0..2 * 96_000).map(|i| (i % 97) as f32 / 97.0).collect();
        Source::new("long", RATE, 2, data).unwrap()
    }

    fn on_stick(s: &Source) -> OnStick {
        OnStick {
            id: s.id(),
            path: PathBuf::from(format!("/stick/samples/{}.wav", s.id())),
            rate: RATE,
            channels: 2,
            frames: s.frames(),
        }
    }

    /// The view as the page builds it: its streams from what is held.
    fn view(p: &Project, st: &StickSounds) -> EngineView {
        let mut v = EngineView::build(p, RATE);
        v.set_streams(|id| st.stream_of(id));
        v
    }

    #[test]
    fn a_sound_left_on_the_stick_opens_then_plays_from_there_once_its_starts_are_held() {
        let s = sound();
        let p = kit(&s, false);
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        // Not held yet: no layer plays from the stick, and it isn't loaded
        // whole while it opens.
        let v = view(&p, &st);
        assert!(!st.plan(&v));
        assert!(st.take_loads().is_empty());
        let asks = st.take_asks();
        let (ask, source) = match &asks[..] {
            [SamplerAsk::Open {
                ask,
                source,
                channels: 2,
                rate: RATE,
                class: Class::KitSound,
                top,
                starts,
                ..
            }] => {
                // Pad 1 reads it an octave up, with a little more for wow.
                assert!(top.get() >= 2.0, "{top:?}");
                assert_eq!(starts, &[0]);
                (*ask, *source)
            }
            _ => panic!("{asks:?}"),
        };
        assert!(SAMPLER_SOURCES.contains(&usize::from(source)));
        assert_eq!(st.stream_of(s.id()), None);
        // Held: its layers play from the stick on the next view, and
        // nothing more is asked.
        assert!(st.answer(SamplerAnswer::Open {
            ask,
            source,
            gen: 3,
            held: true
        }));
        assert_eq!(st.stream_of(s.id()), Some(source));
        let v = view(&p, &st);
        assert!(v.needs_loading().is_empty());
        assert!(!st.plan(&v));
        assert!(st.take_asks().is_empty());
        assert!(st.take_loads().is_empty());
        assert_eq!(
            st.path(s.id()),
            Some(Path::new(&format!("/stick/samples/{}.wav", s.id())))
        );
        // The kits no longer use it: it closes.
        st.keep_only(|_| false);
        assert_eq!(st.take_asks(), vec![SamplerAsk::Close { source, gen: 3 }]);
        assert_eq!(st.stream_of(s.id()), None);
    }

    #[test]
    fn a_sound_the_stick_cant_serve_loads_whole_once_and_closes() {
        let s = sound();
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        let v = view(&kit(&s, false), &st);
        st.plan(&v);
        let ask = match st.take_asks()[..] {
            [SamplerAsk::Open { ask, .. }] => ask,
            ref other => panic!("{other:?}"),
        };
        let source = SAMPLER_SOURCES.start as u16;
        // Its starts don't fit: it loads whole, and closes.
        assert!(st.answer(SamplerAnswer::Open {
            ask,
            source,
            gen: 1,
            held: false
        }));
        assert_eq!(st.take_loads(), vec![on_stick(&s)]);
        assert_eq!(st.take_asks(), vec![SamplerAsk::Close { source, gen: 1 }]);
        assert!(
            st.lines.iter().any(|l| l.contains("don't fit")),
            "{:?}",
            st.lines
        );
        // Asked for again by the next view: still loading, so not again.
        let v = view(&kit(&s, false), &st);
        assert!(!st.plan(&v));
        assert!(st.take_loads().is_empty() && st.take_asks().is_empty());
        // Loaded: no longer on the stick.
        st.loaded(s.id());
        assert_eq!(st.path(s.id()), None);
        assert!(st.take_asks().is_empty(), "closed already");
    }

    #[test]
    fn a_failed_open_a_layer_read_backwards_and_starts_given_back_each_load_it_whole() {
        let s = sound();
        // The open fails: nothing to close.
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        st.plan(&view(&kit(&s, false), &st));
        let ask = match st.take_asks()[..] {
            [SamplerAsk::Open { ask, .. }] => ask,
            ref other => panic!("{other:?}"),
        };
        let source = SAMPLER_SOURCES.start as u16;
        assert!(st.answer(SamplerAnswer::Failed {
            ask,
            source,
            why: "it is at 44100 Hz, the sound at 48000 Hz".into()
        }));
        assert_eq!(st.take_loads().len(), 1);
        assert!(st.take_asks().is_empty());
        assert!(st.lines.last().unwrap().contains("44100 Hz"));

        // Held, but a pad reads it backwards: it loads whole.
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        let p = kit(&s, true);
        st.plan(&view(&p, &st));
        let ask = match st.take_asks()[..] {
            [SamplerAsk::Open { ask, .. }] => ask,
            ref other => panic!("{other:?}"),
        };
        assert!(st.answer(SamplerAnswer::Open {
            ask,
            source,
            gen: 2,
            held: true
        }));
        assert!(st.plan(&view(&p, &st)), "loads whole now");
        assert_eq!(st.take_loads().len(), 1);
        assert_eq!(st.take_asks(), vec![SamplerAsk::Close { source, gen: 2 }]);

        // Held, then given back for room: it loads whole; a stale answer
        // changes nothing.
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        st.plan(&view(&kit(&s, false), &st));
        let ask = match st.take_asks()[..] {
            [SamplerAsk::Open { ask, .. }] => ask,
            ref other => panic!("{other:?}"),
        };
        st.answer(SamplerAnswer::Open {
            ask,
            source,
            gen: 4,
            held: true,
        });
        assert!(!st.answer(SamplerAnswer::GivenBack { source, gen: 3 }));
        assert!(st.answer(SamplerAnswer::GivenBack { source, gen: 4 }));
        assert_eq!(st.take_loads().len(), 1);
        assert_eq!(st.stream_of(s.id()), None);
    }

    #[test]
    fn a_sound_no_pad_can_play_from_the_stick_loads_whole_at_once() {
        let s = sound();
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        // Only read backwards.
        let mut p = kit(&s, true);
        p.set_pad(0, None, None).unwrap();
        p.set_pad(1, None, None).unwrap();
        assert!(st.plan(&view(&p, &st)));
        assert_eq!(st.take_loads(), vec![on_stick(&s)]);
        assert!(st.take_asks().is_empty(), "nothing opened");
        assert!(!st.plan(&view(&p, &st)), "once");
    }

    #[test]
    fn a_kit_that_reads_it_faster_or_from_a_new_start_holds_it_again() {
        let s = sound();
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        // A kit playing it only at its own speed.
        let mut slow = kit(&s, false);
        slow.set_pad(1, None, None).unwrap();
        st.plan(&view(&slow, &st));
        let (ask, top) = match st.take_asks()[..] {
            [SamplerAsk::Open { ask, top, .. }] => (ask, top),
            ref other => panic!("{other:?}"),
        };
        assert!(top.get() < 1.5, "{top:?}");
        let source = SAMPLER_SOURCES.start as u16;
        st.answer(SamplerAnswer::Open {
            ask,
            source,
            gen: 1,
            held: true,
        });
        // Another kit reads it an octave up, and from frame 1000: held
        // again for both, and it plays from the stick meanwhile.
        let mut fast = kit(&s, false);
        let mut later = Region::whole(&s);
        later.start = 1_000;
        fast.set_pad(3, Some(Pad::new("later", Layer::new(later))), None)
            .unwrap();
        st.plan(&view(&fast, &st));
        match &st.take_asks()[..] {
            [SamplerAsk::Hold {
                source: 0..,
                gen: 1,
                top,
                starts,
            }] => {
                assert!(top.get() >= 2.0, "{top:?}");
                assert_eq!(starts, &[0, 1_000]);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(st.stream_of(s.id()), Some(source));
        // Asked once: the next view asks nothing until it is answered.
        st.plan(&view(&fast, &st));
        assert!(st.take_asks().is_empty());
        assert!(st.answer(SamplerAnswer::Held {
            source,
            gen: 1,
            held: true
        }));
        st.plan(&view(&fast, &st));
        st.plan(&view(&slow, &st));
        assert!(st.take_asks().is_empty() && st.take_loads().is_empty());
    }

    #[test]
    fn a_sound_whose_file_went_is_away_until_it_is_back_then_asked_for_again() {
        let s = sound();
        let p = kit(&s, false);
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        st.plan(&view(&p, &st));
        let ask = match st.take_asks()[..] {
            [SamplerAsk::Open { ask, .. }] => ask,
            ref other => panic!("{other:?}"),
        };
        let source = SAMPLER_SOURCES.start as u16;
        st.answer(SamplerAnswer::Open {
            ask,
            source,
            gen: 5,
            held: true,
        });
        assert_eq!(st.stream_of(s.id()), Some(source));
        // The stick came out: it closes, and no layer plays it.
        assert!(st.away(s.id()));
        assert!(!st.away(s.id()), "once");
        assert!(st.is_away(s.id()));
        assert_eq!(st.take_asks(), vec![SamplerAsk::Close { source, gen: 5 }]);
        assert_eq!(st.stream_of(s.id()), None);
        // Nothing asks for it or loads it meanwhile, not even an edit.
        assert!(!st.plan(&view(&p, &st)));
        assert!(!st.load(s.id()));
        assert!(st.take_asks().is_empty() && st.take_loads().is_empty());
        assert_eq!(st.watched(), vec![on_stick(&s)], "still looked for");
        // Back: the next view asks for it again.
        assert!(st.back(s.id()));
        assert!(!st.back(s.id()), "once");
        assert!(!st.is_away(s.id()));
        st.plan(&view(&p, &st));
        assert!(matches!(
            st.take_asks()[..],
            [SamplerAsk::Open { source: s2, .. }] if s2 == source
        ));

        // Loading whole when it went: away, and asked for again once back.
        let mut st = StickSounds::new();
        st.add(on_stick(&s));
        assert!(st.load(s.id()));
        assert_eq!(st.take_loads(), vec![on_stick(&s)]);
        assert!(st.gone_whole(on_stick(&s)));
        assert!(!st.gone_whole(on_stick(&s)), "once");
        assert!(st.is_away(s.id()) && st.take_asks().is_empty());
        assert!(st.back(s.id()));
        assert!(st.load(s.id()), "it can load whole again");

        // One that was to load with every source taken waits, and loads
        // once back.
        let mut st = StickSounds::new();
        let mut other = on_stick(&s);
        other.id = SourceId(7);
        assert!(st.gone_whole(other.clone()));
        assert!(st.is_away(other.id));
        assert_eq!(st.watched(), vec![other.clone()]);
        assert!(st.back(other.id));
        assert_eq!(st.take_loads(), vec![other.clone()]);
        assert!(!st.is_away(other.id));
        // A sound loaded whole meanwhile isn't kept: nothing to put away.
        assert!(!st.away(other.id));
    }

    #[test]
    fn only_a_file_named_by_its_id_at_the_engines_rate_can_stay_on_the_stick() {
        let dir = std::env::temp_dir().join(format!("mpfree-stick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = sound();
        let name = mpfree_sampler::wav::file_name(&s);
        let path = dir.join(&name);
        std::fs::write(&path, mpfree_sampler::wav::bytes(&s)).unwrap();
        assert_eq!(candidate(&name, &path, RATE), Some((s.id(), 2, s.frames())));
        // At another rate, it converts as it loads.
        assert_eq!(candidate(&name, &path, 44_100), None);
        // An older build's name, or another, loads whole.
        let old = dir.join("00112233aabbccdd.wav");
        std::fs::copy(&path, &old).unwrap();
        assert_eq!(candidate("00112233aabbccdd.wav", &old, RATE), None);
        assert_eq!(candidate("Kick.wav", &path, RATE), None);
        // Not a sound file.
        let junk = dir.join(format!("{:032x}.wav", 7));
        std::fs::write(&junk, b"not audio").unwrap();
        assert_eq!(candidate(&format!("{:032x}.wav", 7), &junk, RATE), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
