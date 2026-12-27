//! What was copied: one mechanism, whatever the payload.
//!
//! A clipboard that is a `String` can carry a notes block and nothing else --
//! and the moment it has to carry samples, the only way to keep it a string is
//! base64 inside JSON, which is the re-encode the project's bulk rule exists to
//! forbid: 4/3 the memory, on the one payload that is large by definition. So
//! the clipboard becomes a **typed document with a kind**, and the split it
//! draws is the one `/buffer_set` and `/buffer_setRange` already draw: a payload
//! whose size follows the *parameters* stays structure, and a payload whose size
//! follows the *audio* rides beside it as little-endian `f32`.
//!
//! # The structure names blobs; it does not hold them
//!
//! [`Clipboard`] serializes whole as JSON, and a bulk payload appears in it as
//! an **index** into the blobs travelling alongside -- the same convention a
//! GuiDef's `"blob": <index>` prop already uses. That is what lets one
//! clipboard cross a wire, a window boundary and a process without anything
//! being re-encoded on the way. [`Clipboard::blobs`] says how many must
//! accompany it, so a receiver can tell a truncated paste from an empty one.
//!
//! # A block carries its sample rate and is never resampled here
//!
//! Resampling is an **edit**, and an edit is something an owner performs and
//! logs. A paste that quietly resampled would change data nobody asked it to
//! change, in a step nothing records. So the rate travels with the block, the
//! crate never touches it, and [`Clipboard::sample_rate`] is what a paste reads
//! before deciding whether to convert, refuse or ask.
//!
//! # A string is still one of the kinds
//!
//! The notes block that travels as a string today keeps working:
//! [`Clipboard::parse`] takes what is on the clipboard and gives back a typed
//! one either way, reading anything that is not a clipboard document as
//! [`Content::Text`]. The compatibility is an explicit door rather than an
//! untagged guess, because a guess would read a *stored string that happens to
//! look like JSON* as a structure.

use serde::{Deserialize, Serialize};

use crate::{Member, NodeId};

/// The publication that owns a remote buffer, independent of its source view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BufferLocation {
    /// The client connection identity.
    pub connection: u64,
    /// The connection incarnation.
    pub generation: u64,
    /// A unique immutable publication, not a buffer number.
    pub publication: u64,
}

/// **One span of a file** a clipboard of segments names: where the file is,
/// which frames of it, the fades at its two ends and its channel map -- a
/// [`crate::file::Part`] with its source named by **location** rather than
/// by a document's id, so it means the same thing in any document it is pasted
/// into.
///
/// It carries the file's shape too, so a paste adds the source to a document's
/// table without reading the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentPart {
    /// The file, by an absolute path: what a part over it names in another
    /// document, whose folder is somewhere else.
    pub path: String,
    /// The first frame of the file it reads.
    pub start: u64,
    /// How many frames it contributes.
    pub frames: u64,
    /// Frames of fade at its head and at its tail.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out: u64,
    /// The shape of each fade.
    #[serde(default, skip_serializing_if = "crate::file::SeamShape::is_linear")]
    pub fade_in_shape: crate::file::SeamShape,
    #[serde(default, skip_serializing_if = "crate::file::SeamShape::is_linear")]
    pub fade_out_shape: crate::file::SeamShape,
    /// Which channel of the file each channel of the copy reads; the identity
    /// when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<Vec<i32>>,
    /// The file's own shape: its channels, its frames and its rate.
    pub source_channels: u32,
    pub source_frames: u64,
    pub source_rate: f64,
}

/// **A copy of segments an application keeps**: the number it keeps it
/// under, and the files it reads, each once -- what keeps a render the copy
/// reads from being deleted while the copy is on the clipboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldCopy {
    pub id: u64,
    pub files: Vec<String>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// What was copied.
///
/// **Not [`crate::multitrack::Content`]**, which is what fills a region. This
/// one is the crate root's `Content`; that one is reached through its module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Content {
    /// Text, which is what the host-wide clipboard was before it had kinds --
    /// a field's contents, and the flat notes block that still travels this
    /// way.
    Text {
        /// The string.
        text: String,
    },
    /// A multitrack of the tree: notes, clips, whole subtrees. They are **placed
    /// members**, so a copied selection keeps the relative offsets it had and
    /// the recursion is the tree's own rather than a second shape.
    Elements {
        /// What was copied, in the order it was taken.
        members: Vec<Member>,
    },
    /// **Regions of a multitrack, whole**: every property each one has, so
    /// what a region gains later travels with a copy of it with no change
    /// here. A copy of boxes, and the content rows of an area's copy.
    Regions {
        /// The rows, one per track a region was taken from.
        rows: Vec<RegionRow>,
        /// The index of the topmost track a region was taken from, so a paste
        /// with no track chosen lands on the tracks the block came from.
        #[serde(default)]
        from: usize,
        /// **The multitrack it was taken from**: a region names its source by
        /// the multitrack's own id, so a paste reads that table as it is only
        /// where it is the same one.
        #[serde(default)]
        origin: String,
        /// **Where each source the regions read is**, so a paste into another
        /// multitrack finds the same file in its own table.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sources: Vec<CarriedSource>,
        /// **The curve rows**: spans of the tracks' curves, each named by the
        /// port it drives, so a paste writes each onto the curve of the same
        /// port where it lands. An area's curve lanes, and the curves under
        /// a copy of regions while automation follows.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        curves: Vec<CurveRow>,
        /// **How long the copied area is**, in seconds, for a copy of an
        /// area: what an overwrite clears and an insert opens where it lands.
        /// `None` for a copy of regions, which is as long as they are.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<crate::timebase::Second>,
    },
    /// **A passage of a symbolic score**: a sheet of its own, holding the
    /// stretch copied on its staves and in its voices (the notation layer's
    /// `excerpt`, whose shape it is and which reads it). Written values, not
    /// events: a paste writes them in the measures it lands on.
    Score {
        /// The sheet, as the notation layer writes it.
        sheet: serde_json::Value,
    },
    /// **Notes of a sequence, whole**: every key and every curve each one
    /// has, so a copy of a note slides as the note does.
    Events {
        /// The sequence they make alone, in the format of the one they were
        /// taken from, the first of them on beat 0.
        sequence: crate::events::EventSequence,
        /// **The same notes as a roll with no sequence behind it takes them**:
        /// its `notes` list (`start dur pitch velocity channel`), on the axis
        /// of the roll they were copied from.
        notes: Vec<f64>,
    },
    /// Data at constant rate: an audio block, a control block.
    Samples {
        /// How many channels are interleaved in the blob.
        channels: u32,
        /// Frames per channel.
        frames: u64,
        /// The rate this was taken at. **Carried, never acted on** -- see the
        /// module docs.
        sample_rate: f64,
        /// Which of the accompanying blobs holds it: interleaved
        /// little-endian `f32`.
        blob: usize,
    },
    /// A spectral region: an analysis, not a picture of one.
    Spectral {
        /// Analysis frames in the block.
        frames: u32,
        /// Bins per frame.
        bins: u32,
        /// Values per bin: 1 for magnitudes, 2 for interleaved real and
        /// imaginary. A region that has to be resynthesized keeps its phase,
        /// and one that only has to be measured need not.
        values_per_bin: u32,
        /// The analysis hop, in frames of the source.
        hop: u32,
        /// The analysis window length, in frames of the source.
        window: u32,
        /// The rate the source was analyzed at. Carried, never acted on.
        sample_rate: f64,
        /// Which blob holds it: frame-major little-endian `f32`.
        blob: usize,
    },
    /// **Spans of files, named rather than carried**: what an editor whose
    /// takes live on disk copies. A copy of an hour is a few parts, and a
    /// paste is an edit of a list -- in the same window, another window or
    /// another document, since each part names its file by location. No sample
    /// travels and no blob goes beside it, so it crosses as text.
    Segments {
        /// How many channels the copy has.
        channels: u32,
        /// Its frames, the parts' together.
        frames: u64,
        /// The rate it was taken at. Carried, never acted on.
        sample_rate: f64,
        /// The spans, in reading order; none for a copy the application
        /// that made it holds (`held`).
        #[serde(default)]
        parts: Vec<SegmentPart>,
        /// **A copy held by the application that made it**, by reference:
        /// its parts are shared with the take they were copied from, so a
        /// copy of a span pasted many times costs what any other does, and
        /// a paste in that application reads them from where they are kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        held: Option<HeldCopy>,
        /// **How many of its first frames come before what was copied**: the
        /// sound a region of a spectrum has before its own start. A mix puts
        /// that start at the position, so a region mixed where it was taken
        /// from lies on itself.
        #[serde(default, skip_serializing_if = "is_zero")]
        lead: u64,
    },
    /// **A block a server holds**, named rather than carried: what an editor
    /// copies when its samples are the server's (a take of minutes, drawn
    /// from a summary). The copy is made on the server into a buffer of its
    /// own, so a paste on that server copies it again from there and no
    /// sample crosses the wire either way.
    Buffer {
        /// How many channels are interleaved in it.
        channels: u32,
        /// Frames per channel.
        frames: u64,
        /// The rate it was taken at. Carried, never acted on.
        sample_rate: f64,
        /// The server buffer holding it.
        buffer: i32,
        /// The owning exchange. Legacy unscoped buffers cannot cross an
        /// application clipboard boundary without explicit publication.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        location: Option<BufferLocation>,
    },
}

impl Content {
    /// The kind's name on the wire -- what a reader dispatches on, and what a
    /// reader that does not understand this kind reports.
    pub fn kind(&self) -> &'static str {
        match self {
            Content::Text { .. } => "text",
            Content::Elements { .. } => "elements",
            Content::Regions { .. } => "regions",
            Content::Score { .. } => "score",
            Content::Events { .. } => "events",
            Content::Samples { .. } => "samples",
            Content::Spectral { .. } => "spectral",
            Content::Segments { .. } => "segments",
            Content::Buffer { .. } => "buffer",
        }
    }
}

/// **One row of a copy of regions**: the regions taken from one track, each
/// whole, their positions measured from the copy's start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionRow {
    /// The track, counted from the topmost one taken, so a block keeps its
    /// gaps between tracks wherever it lands.
    pub track: usize,
    /// The regions, whole.
    pub regions: Vec<crate::multitrack::Region>,
}

/// **One curve row of a copy**: a span of one track's curve, named by what
/// it drives rather than by the curve's id, since a paste lands on another
/// track's curve of the same port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurveRow {
    /// The track, counted from the topmost one taken, as a region row's.
    pub track: usize,
    /// The node inside the track the curve drives a port of; `None` for its
    /// strip (`multitrack::target::CurveTarget`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The port.
    pub port: String,
    /// Where the span starts, in seconds from the copy's start.
    pub start: crate::timebase::Second,
    /// Where it ends.
    pub end: crate::timebase::Second,
    /// Its points, measured from the span's start, with a point at each end
    /// on the value the curve had there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<crate::Point<crate::timebase::Second>>,
}

/// **A source a copy of regions reads**, by its id in the multitrack it was
/// taken from and the file it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarriedSource {
    /// Its id where the copy was taken.
    pub source: crate::SourceId,
    /// The file it is.
    pub path: String,
}

/// The clipboard: one typed document, plus where it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clipboard {
    /// What was copied.
    ///
    /// **Not [`crate::multitrack::Content`]**, which is what fills a region. This
    /// one is the crate root's `Content`; that one is reached through its module.
    pub content: Content,
    /// The element it was taken from, when that is known. A paste reads it to
    /// decide whether it is pasting into the same kind of place; nothing here
    /// requires it, because a clipboard outlives the document it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<NodeId>,
}

impl Clipboard {
    /// Text -- a field's contents, or the flat notes block.
    pub fn text(text: impl Into<String>) -> Self {
        Self::of(Content::Text { text: text.into() })
    }

    /// A multitrack of the tree.
    pub fn elements(members: impl IntoIterator<Item = Member>) -> Self {
        Self::of(Content::Elements {
            members: members.into_iter().collect(),
        })
    }

    /// An audio or control block. `blob` names which accompanying payload
    /// holds the interleaved samples.
    pub fn samples(channels: u32, frames: u64, sample_rate: f64, blob: usize) -> Self {
        Self::of(Content::Samples {
            channels,
            frames,
            sample_rate,
            blob,
        })
    }

    /// A spectral region. See [`Content::Spectral`] for what each number means.
    pub fn spectral(
        frames: u32,
        bins: u32,
        values_per_bin: u32,
        hop: u32,
        window: u32,
        sample_rate: f64,
        blob: usize,
    ) -> Self {
        Self::of(Content::Spectral {
            frames,
            bins,
            values_per_bin,
            hop,
            window,
            sample_rate,
            blob,
        })
    }

    /// Spans of files, in reading order, `channels` wide at `sample_rate`.
    /// The frames are the parts' together.
    pub fn segments(channels: u32, sample_rate: f64, parts: Vec<SegmentPart>) -> Self {
        let frames = parts.iter().map(|p| p.frames).sum();
        Self::of(Content::Segments {
            channels,
            frames,
            sample_rate,
            parts,
            held: None,
            lead: 0,
        })
    }

    /// **A copy of segments an application keeps**, `frames` long, `channels`
    /// wide at `sample_rate`: [`HeldCopy`].
    pub fn held_segments(channels: u32, frames: u64, sample_rate: f64, held: HeldCopy) -> Self {
        Self::of(Content::Segments {
            channels,
            frames,
            sample_rate,
            parts: Vec::new(),
            held: Some(held),
            lead: 0,
        })
    }

    /// The same copy of segments, its first `frames` before what was copied.
    #[must_use]
    pub fn leading(mut self, frames: u64) -> Self {
        if let Content::Segments { lead, .. } = &mut self.content {
            *lead = frames;
        }
        self
    }

    /// How many of its first frames come before what was copied.
    pub fn lead(&self) -> u64 {
        match &self.content {
            Content::Segments { lead, .. } => *lead,
            _ => 0,
        }
    }

    /// The files a clipboard of segments names, each once: a root that keeps
    /// a render alive ([`crate::file::DocumentFile::release_renders`]).
    pub fn files(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        if let Content::Segments { parts, held, .. } = &self.content {
            let held = held.iter().flat_map(|h| h.files.iter());
            for path in parts.iter().map(|p| &p.path).chain(held) {
                if !out.contains(&path.as_str()) {
                    out.push(path);
                }
            }
        }
        out
    }

    fn of(content: Content) -> Self {
        Self {
            content,
            origin: None,
        }
    }

    /// Records which element this was taken from.
    pub fn from_node(mut self, node: NodeId) -> Self {
        self.origin = Some(node);
        self
    }

    /// The kind's name -- see [`Content::kind`].
    pub fn kind(&self) -> &'static str {
        self.content.kind()
    }

    /// How many bulk payloads must travel alongside this clipboard.
    ///
    /// What a receiver checks: a sample block that arrived with no blob is a
    /// **truncated** paste, and pasting silence would be worse than declining.
    pub fn blobs(&self) -> usize {
        match &self.content {
            Content::Samples { blob, .. } | Content::Spectral { blob, .. } => {
                blob.saturating_add(1)
            }
            Content::Text { .. }
            | Content::Elements { .. }
            | Content::Events { .. }
            | Content::Regions { .. }
            | Content::Score { .. }
            | Content::Segments { .. }
            | Content::Buffer { .. } => 0,
        }
    }

    /// The rate this block was taken at, for the kinds that have one.
    ///
    /// What a paste reads before deciding. The crate offers no conversion at
    /// all, deliberately: resampling is an edit, and an edit is something an
    /// owner performs and logs.
    pub fn sample_rate(&self) -> Option<f64> {
        match &self.content {
            Content::Samples { sample_rate, .. }
            | Content::Spectral { sample_rate, .. }
            | Content::Segments { sample_rate, .. }
            | Content::Buffer { sample_rate, .. } => Some(*sample_rate),
            Content::Text { .. }
            | Content::Elements { .. }
            | Content::Events { .. }
            | Content::Regions { .. }
            | Content::Score { .. } => None,
        }
    }

    /// How many `f32` values the accompanying blob should hold, for the kinds
    /// that have one -- what validates a payload against its header.
    pub fn values(&self) -> Option<usize> {
        match &self.content {
            Content::Samples {
                channels, frames, ..
            } => usize::try_from(*frames)
                .ok()?
                .checked_mul(*channels as usize),
            Content::Spectral {
                frames,
                bins,
                values_per_bin,
                ..
            } => (*frames as usize)
                .checked_mul(*bins as usize)?
                .checked_mul(*values_per_bin as usize),
            Content::Text { .. }
            | Content::Elements { .. }
            | Content::Events { .. }
            | Content::Regions { .. }
            | Content::Score { .. }
            | Content::Segments { .. }
            | Content::Buffer { .. } => None,
        }
    }

    /// Whether there is nothing to paste.
    pub fn is_empty(&self) -> bool {
        match &self.content {
            Content::Text { text } => text.is_empty(),
            Content::Elements { members } => members.is_empty(),
            Content::Regions { rows, curves, .. } => {
                rows.iter().all(|row| row.regions.is_empty()) && curves.is_empty()
            }
            Content::Score { sheet } => sheet.is_null(),
            Content::Events { sequence, .. } => sequence.events.is_empty(),
            Content::Samples {
                channels, frames, ..
            } => *channels == 0 || *frames == 0,
            Content::Spectral { frames, bins, .. } => *frames == 0 || *bins == 0,
            Content::Segments {
                channels, frames, ..
            } => *channels == 0 || *frames == 0,
            Content::Buffer {
                channels, frames, ..
            } => *channels == 0 || *frames == 0,
        }
    }

    /// Reads whatever is on the clipboard.
    ///
    /// A clipboard document if it is one, and [`Content::Text`] otherwise --
    /// which is what keeps everything that travelled as a string working. The
    /// fallback is an explicit door rather than an untagged guess: a guess
    /// would read a *stored string that happens to be JSON* as a structure, and
    /// silently paste a document where the person copied a line of text.
    pub fn parse(raw: &str) -> Self {
        serde_json::from_str::<Clipboard>(raw).unwrap_or_else(|_| Self::text(raw))
    }

    /// The clipboard as the string that carries it.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Samples as the bytes that carry them: little-endian `f32`, the one encoding
/// bulk uses everywhere in this project.
///
/// Here rather than in each client for the ordinary reason: three languages
/// writing the same byte order three times is three places for it to be wrong,
/// and the one that is wrong sounds like noise rather than failing.
pub fn encode_samples(values: &[f32]) -> Vec<u8> {
    clausters_core::wire::osc::sample_blob(values)
}

/// The inverse of [`encode_samples`]. Trailing bytes that do not make a whole
/// `f32` are dropped rather than guessed at.
pub fn decode_samples(bytes: &[u8]) -> Vec<f32> {
    clausters_core::wire::osc::blob_samples(bytes).collect()
}

#[cfg(test)]
mod tests;
