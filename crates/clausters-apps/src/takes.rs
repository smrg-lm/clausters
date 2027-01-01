//! **A take as it is handed over**: what a reader's take is made of when an
//! engine the application holds reads it, a sound file's header as a caller
//! reads it, and what is asked of a file heard on its own ([`Listen`]).
//!
//! These are what an editor says of its takes to whoever plays or reads
//! them, so they sit below every application: an audio editor answers its
//! parts back to back, a multitrack answers a track's regions placed on it,
//! and the editing context (`crate::editing`) carries either to the engine
//! it holds without the editors knowing the context.

use std::collections::BTreeMap;
use std::sync::Arc;

use clausters_document::file::Part;
use clausters_document::multitrack::read::PlacedList;
use clausters_document::parts::{FileList, TakeFile, Tree};
use clausters_document::timebase::Second;
use clausters_document::{Lifetime, Point, Range, SourceId, SourceRef};

/// **What a reader's take is made of**: an audio editor's parts back to
/// back, or a multitrack's track, its regions placed on it.
#[derive(Clone, Debug)]
pub enum HeldList {
    /// The parts of a take over files, shared with the editor's take and
    /// counted at the list's rate.
    Parts(FileList),
    /// A track's regions, each a window onto a source, summed where they
    /// overlap.
    Placed(PlacedList),
}

/// **A reader's take, as an engine the application holds reads it**: its
/// parts or its regions, at the engine's rate, and the revision they are of.
#[derive(Clone, Debug)]
pub struct HeldTake {
    /// What reads it, as its member names it: an audio editor's file, a
    /// multitrack's track, as its playback names it.
    pub reader: u64,
    /// The take's revision: the same number is the same list.
    pub revision: u64,
    /// What the take is made of.
    pub list: HeldList,
    /// How many channels the take is.
    pub channels: u32,
    /// The rate it is read at: the engine's.
    pub rate: f64,
    /// **The gain curve it is heard through**, in seconds of the take, when
    /// one not applied yet is heard as the take plays; of a take made of
    /// parts alone.
    pub gain: Option<HeardGain>,
    /// **How many times as fast as it was recorded it is heard**, at its own
    /// pitch; of a take made of parts alone.
    pub speed: f64,
    /// **The transport it takes over on while it rolls**, where the nodes that
    /// play it change with it: the engine reads it ahead and lands it with
    /// what it is asked next, on one sample. None for a take whose readers
    /// stay, which fade into it where they are.
    pub lands_on: Option<i32>,
}

/// **A gain curve heard over a take**: its points, and the channels it is
/// heard on, every one with none named.
#[derive(Clone, Debug)]
pub struct HeardGain {
    pub points: Arc<[Point<Second>]>,
    pub channels: Option<Arc<[u32]>>,
}

impl HeldTake {
    /// **A whole file as a take**: the file at `path`, whose header is
    /// `header`, read by `reader` at `rate`.
    #[must_use]
    pub fn of_file(reader: u64, path: &str, header: &Header, rate: f64) -> HeldTake {
        let source = SourceId(0);
        let whole = Part {
            source: SourceRef {
                source,
                lifetime: Lifetime::Temporary,
                generation: 0,
                range: Some(Range {
                    start: 0,
                    end: header.frames,
                }),
            },
            fade_in: 0,
            fade_out: 0,
            fade_in_shape: Default::default(),
            fade_out_shape: Default::default(),
            channels: None,
        };
        let file = TakeFile {
            path: path.into(),
            peaks: None,
            channels: header.channels,
            frames: header.frames,
            rate: header.rate,
            version: 0,
        };
        HeldTake {
            reader,
            revision: 0,
            list: HeldList::Parts(FileList {
                channels: header.channels,
                rate: header.rate,
                tree: Tree::from_counted([(whole, header.frames)]),
                files: Arc::new(BTreeMap::from([(source, file)])),
            }),
            channels: header.channels,
            rate,
            gain: None,
            speed: 1.0,
            lands_on: None,
        }
    }
}

/// **What is asked of a sound file heard on its own**, before any document
/// holds it: a file dialog's selection, played on a transport and at a level
/// that are no application's.
#[derive(Clone, Debug, PartialEq)]
pub enum Listen {
    /// What the file at this path is.
    About(String),
    /// The file at `path` played from its start, at the linear gain `level`.
    Play { path: String, level: f64 },
    /// What sounds stopped.
    Stop,
    /// The level of what sounds, a linear gain.
    Level(f64),
    /// Stopped, and everything made for it let go.
    Close,
}

/// **What a file heard on its own says back** ([`Listen`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// What the file at `path` is, or why it cannot be read.
    About {
        path: String,
        header: Result<Header, String>,
    },
    /// The file at this path plays.
    Playing(String),
    /// Nothing plays now: asked to stop, at the file's end, or for the reason
    /// given.
    Stopped(Option<String>),
}

/// A sound file's header, as an editing context's caller reads it
/// (`crate::editing::Caller::header`).
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    /// Frames per channel.
    pub frames: u64,
    /// Channels.
    pub channels: u32,
    /// The rate it was written at.
    pub rate: f64,
    /// Its container (`wav`, `w64`, `rf64`, `flac`, ...).
    pub codec: String,
    /// Its sample format (`float`, `int24`, `int16`, ...), where it says.
    pub sample_format: Option<String>,
    /// The tags it holds, named.
    pub tags: Vec<(String, String)>,
    /// **Its Broadcast Wave time reference**: the frame of the day, at its
    /// own rate, its first frame was recorded at; `None` where it states
    /// none.
    pub time_reference: Option<u64>,
}
