//! What goes between the sound thread's [`crate::player::Player`] and the
//! coordinator, through two bounded channels made at start.
//!
//! **Neither side ever blocks on them.** The sound thread can't, and the
//! coordinator only polls (`try_recv`, `try_send`), so a send never has to
//! wake a waiting thread, and std's bounded channel then takes no lock and
//! allocates nothing: its buffer is made with the channel.
//!
//! **Who owns a chunk.** The sound thread owns its cache outright; the
//! coordinator owns only the buffers in flight, passed by message, and
//! every buffer comes back ([`FromPlayer::Back`]), so neither side frees
//! one the other made. The coordinator chooses which cache slot a unit
//! goes in and keeps a mirror of the cache: only its own messages change
//! the cache, and they are applied in order, so the mirror is exact.

/// Source ids, split by engine: `0..256` are the audio tracks' takes, by
/// their take id (`mpfree_audiotracks::MAX_TAKES`), and `256..512` the
/// sampler's streamed sounds ([`SAMPLER_SOURCES`]; sampler plan step 22,
/// one player shared by both). Each holds its read state, and a file
/// handle only while open: the sampler's worst case opens 65 (its 64
/// voices and an audition, each on a sound of its own), beside 16 stems,
/// takes and clips. Registered sounds, which cost only their details,
/// have limits of their own ([`crate::policy::registry`]).
pub const MAX_SOURCES: usize = 512;

/// The sampler's source ids ([`MAX_SOURCES`]): above the audio tracks'
/// takes.
pub const SAMPLER_SOURCES: std::ops::Range<usize> = 256..MAX_SOURCES;

/// Cursors (voices reading a source) at once, at most; a cursor's id is
/// below this. The sampler's worst case is 130: 64 voices and an
/// audition, each with room for a release fade still sounding while a
/// steal starts its next ([`SAMPLER_CURSORS`]). Beside it: 16 stems, the
/// audio tracks' lanes (`0..16`, two a track) and the launcher's clips. A
/// cursor past it is counted, never played silently
/// ([`crate::player::Stats::over_limit`]). The sampler's numbers are the
/// workstation's until the device round measures them.
pub const MAX_CURSORS: usize = 256;

/// The sampler's cursor ids ([`MAX_CURSORS`]): its 130 after the audio
/// tracks' 16.
pub const SAMPLER_CURSORS: std::ops::Range<usize> = 16..146;

const _: () = assert!(SAMPLER_CURSORS.end <= MAX_CURSORS);

use std::sync::Arc;

/// Who asked: the project's generation, the source, and the source's
/// generation. A message for an older generation of either is dropped
/// (counted), never applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag {
    pub project: u32,
    pub source: u16,
    pub gen: u32,
}

/// Coordinator to sound thread.
#[derive(Debug)]
pub enum ToPlayer {
    /// A new project: every source is forgotten and the cache emptied.
    Project(u32),
    /// Source `tag.source` is now this sound (`tag.gen` newer than any
    /// before it): its old cached audio, if any, is gone.
    Open {
        tag: Tag,
        channels: u16,
        frames: u64,
    },
    /// Source `tag.source` is now this sound, held whole in memory (the
    /// generation rule as for `Open`). Reads are served straight from
    /// `data` (interleaved, `channels` channels). The sound thread never
    /// drops it: it goes back ([`FromPlayer::Resident`]) when the source is
    /// closed or replaced, or if this message is refused.
    Resident {
        tag: Tag,
        channels: u16,
        data: Arc<[f32]>,
    },
    /// The source is unloaded: its cache slots go free, and reads of it
    /// give silence (not counted as missed).
    Close { tag: Tag },
    /// Unit `unit` of the source, decoded to float, to copy into cache slot
    /// `slot` (whatever was there goes). `buf[..len]` holds it; `len` must
    /// be the unit's whole length, or the fill is refused as short.
    Fill {
        tag: Tag,
        unit: u32,
        slot: u32,
        /// The request's number, for the coordinator's books.
        request: u32,
        buf: Vec<f32>,
        len: usize,
    },
    /// Slot `slot` goes free (the coordinator wants its room).
    Free { slot: u32 },
    /// A file still being written now has `frames` frames (more than
    /// before; the same generation). Units wholly below the old end stay;
    /// the one cut short at the old end goes, to be filled again whole.
    Grow { tag: Tag, frames: u64 },
}

/// Where a cursor plays and how it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The frame it plays now.
    pub frame: u64,
    /// File frames moved per output frame.
    pub speed: f64,
    /// A loop it goes round: frames `start..end`.
    pub looping: Option<(u64, u64)>,
    /// The frame it stops at (a region's end), if before the sound's end.
    pub end: Option<u64>,
}

/// Where one cursor plays a source, posted once a planning round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Where {
    pub tag: Tag,
    pub cursor: u16,
    /// The sound thread's planning round: a cursor not heard of for two
    /// rounds has stopped, and its window is no longer wanted.
    pub round: u32,
    pub place: Place,
}

/// Sound thread to coordinator.
#[derive(Debug)]
pub enum FromPlayer {
    Where(Where),
    /// A plan round in which no cursor played: the round number, so the
    /// coordinator stops counting on cursors last heard of before it
    /// (with nothing playing there is no [`Where`] to carry it). Sent
    /// only when there is room, never held.
    Round(u32),
    /// A buffer back, done with.
    Back(Vec<f32>),
    /// A memory source's frames back: closed, replaced or refused.
    Resident(Arc<[f32]>),
    /// A fill was not applied: `stale` (an older generation) or short.
    Refused {
        tag: Tag,
        unit: u32,
        slot: u32,
        short: bool,
    },
}
