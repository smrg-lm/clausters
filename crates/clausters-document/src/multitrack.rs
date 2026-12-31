//! The multitrack: what a multitrack editor edits, written down.
//!
//! Source, **region**, **take lane**, **track**, **automation** -- the field's own
//! vocabulary, not this project's invention, and the layer that was missing.
//! Until now a multitrack was a *projection* out of a general tree: a row was
//! what a view made of an aggregate, and the state a multitrack actually has --
//! which track a thing is on, its order, its layer, its identity -- had nowhere
//! to live but the widget tree, which is drawn, and drawing frees.
//!
//! # A region is one object
//!
//! A model can split the slot in time (position, length, fades) from what
//! fills it (the source, its offset, its playrate), with several fillings per
//! slot to choose among. We do not, and the reason is not the cost of the
//! extra level: **a track holding several take lanes is already the comping
//! mechanism**, so the split would give a second one at a different level for
//! the same job.
//!
//! So a region carries both halves as **fields on one object**: [`Region`] is
//! the span on the timeline, and [`Content`] is what fills it. The distinction
//! between the two is kept -- as types rather than as a nesting, which is where
//! [`crate::timebase`] does its work, since the two halves are measured on two
//! different axes and nothing used to say so.
//!
//! What that costs is stated rather than discovered: swapping what fills a
//! region does not keep its fades, because there is no slot to keep them in.
//!
//! # A region is not a clip
//!
//! `Region` is this model's word and **clip** is the picture's. A clip, a track
//! row, a waveform are what a host draws; a region is what an intent names.
//! A model can merge the two and call both a clip; they are kept apart here,
//! because the multitrack's defects came precisely from the thing drawn and
//! the thing addressed being one object.
//!
//! # Identity, and what an id identifies
//!
//! Every region has its own [`NodeId`], separate from the source's. That is the
//! answer to the oldest open decision in `PLAN.md` -- *may one element be placed
//! twice* -- and it is what makes a source referenced from six places
//! *referenced* rather than copied. Six regions, one source, six identities: an
//! intent naming one names one appearance.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use clausters_core::dsp::channel_matrix::ChannelMatrix;
pub use clausters_core::dsp::stretch::RealTimeStretch;

use crate::timebase::{Axis, Beat, Second};
use crate::{NodeId, Opaque, Seconds, SourceId, SourceRef};

pub use crate::marker::Marker;
pub use effects::{ChainOwner, Effect};
pub use links::{EditLink, LinkSet, MixLink};
pub use routing::{Bus, Feed, Output, Send, Tap};

/// **The widest a bus is**, in channels: a track's width
/// (`clausters_core::graphs::mixer::MAX_TRACK_CHANNELS`).
pub const MAX_BUS_CHANNELS: usize = 8;

pub mod area;
pub mod beats;
pub mod behaviour;
pub mod comping;
pub mod copy;
pub mod counted;
pub mod curve_regions;
pub mod edit;
pub mod effects;
pub mod handle;
pub mod ids;
pub mod import;
pub mod links;
pub mod lock;
pub mod nodes;
pub mod parameters;
pub mod picture;
pub mod presets;
pub mod reach;
pub mod read;
pub mod recording;
pub mod regions;
pub mod render;
pub mod routing;
pub mod sections;
pub mod snapshots;
pub mod tables;
pub mod target;
pub mod templates;
pub mod trims;

/// Anything a newer writer wrote that this build has no field for, carried so a
/// round trip through an older reader does not lose it.
///
/// The struct-level twin of [`crate::Body::Unknown`], and the same rule: what
/// cannot be interpreted is carried, not dropped. Serde's default is to discard
/// unknown fields silently, which for a format with two writers in two
/// languages is a way to lose a multitrack.
pub type Extra = Map<String, Value>;

/// **A region's fade**: how long it lasts and the shape of the one envelope
/// segment it is.
///
/// A region's two fades make a **trapezoid** over the box -- from silence to
/// full level over the fade in, full level, and back to silence over the fade
/// out -- and each sloped side is an envelope segment like any other: one of
/// the shapes of `clausters_core::math::envshape` (`lin`, `exp`, `sin`, `wel`,
/// `curve` ...), the very vocabulary an automation's segments and `EnvGen`
/// speak, played by the same function the picture draws with. A fade in is
/// the segment from 0 to 1, a fade out the one from 1 to 0.
///
/// The default shape is `wel`, **equal power**: a quarter sine, quick at first
/// and slow at the end of a rise, so a fade out against a fade in of the same
/// length keeps the summed power constant -- which is what an overlap of two
/// regions plays as its crossfade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fade {
    /// How long the fade lasts, in seconds.
    pub length: Second,
    /// The segment's shape, by the name a client writes it with (`"wel"`,
    /// `"lin"`, `"curve"` ...). A name this build does not know reads as the
    /// default.
    #[serde(
        default = "equal_power",
        with = "shape_name",
        skip_serializing_if = "is_equal_power"
    )]
    pub shape: i32,
    /// The curvature, for the `curve` shape; 0 otherwise.
    #[serde(default, skip_serializing_if = "crate::value::omit_zero")]
    pub curve: f64,
    /// **Written by the automatic crossfade** rather than by a hand or a
    /// script ([`Defaults::crossfade`]): a later edit that moves the overlap
    /// moves this fade with it, and one that ends the overlap takes it away and
    /// gives the region its own edge back. A length anybody states is not one;
    /// a shape chosen on it is kept and its length still follows the overlap.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub crossfade: bool,
    /// **Written by a cut**, for the edge its two halves share: a butt edge
    /// for as long as the other half reads on beside it, so a cut where nothing
    /// moved is not heard. Once it does not (it was removed, it went elsewhere,
    /// it reads another part) the fade goes and the region has its own edge
    /// back. A length anybody states is not one, 0 among them.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub cut: bool,
}

fn equal_power() -> i32 {
    clausters_core::math::envshape::SHAPE_WELCH
}

fn is_equal_power(shape: &i32) -> bool {
    crate::value::omits() && *shape == equal_power()
}

/// A shape number written as its name, and read back from it.
mod shape_name {
    use clausters_core::math::envshape::{SHAPE_HOLD, SHAPE_STEP, shape_name};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(shape: &i32, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(shape_name(*shape))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<i32, D::Error> {
        // Anything that is not a known name -- a client's own object from
        // before the shape was a segment's, a typo -- is the default, rather
        // than a multitrack that will not open.
        let value = serde_json::Value::deserialize(input)?;
        let name = value.as_str().unwrap_or_default();
        Ok((SHAPE_STEP..=SHAPE_HOLD)
            .find(|n| shape_name(*n) == name)
            .unwrap_or(super::equal_power()))
    }
}

impl Default for Fade {
    fn default() -> Self {
        Self::of(Second(DEFAULT_FADE))
    }
}

impl Fade {
    /// A fade of this length, equal power.
    pub fn of(length: Second) -> Self {
        Self {
            length,
            shape: equal_power(),
            curve: 0.0,
            crossfade: false,
            cut: false,
        }
    }

    /// The edge a cut leaves on each of its halves ([`Fade::cut`]).
    pub(crate) fn of_a_cut() -> Self {
        Self {
            cut: true,
            ..Self::of(Second::ZERO)
        }
    }

    /// The same, with this segment shape and curvature.
    pub fn shaped(mut self, shape: i32, curve: f64) -> Self {
        self.shape = shape;
        self.curve = curve;
        self
    }
}

/// **One edge of a region as it sounds**: the fade there, resolved against
/// the multitrack's default and cut to the region -- its length in seconds and
/// its segment's shape. A length of 0 is a butt edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub length: f64,
    pub shape: i32,
    pub curve: f64,
}

impl Edge {
    /// **The fade that sounds at this edge with another shape**: `own`, the
    /// region's, which stays a crossfade's if it is one, or one of its own as
    /// long as the multitrack's default gives it.
    pub fn shaped(&self, own: &Option<Fade>, shape: i32, curve: f64) -> Fade {
        own.clone()
            .unwrap_or_else(|| Fade::of(Second(self.length)))
            .shaped(shape, curve)
    }
}

/// **A window onto a source**: which one, from where, for how long.
///
/// The multitrack's own, and deliberately not the general tree's
/// [`crate::SegmentRef`]. That one may be onto a **node** of its document
/// ([`crate::SegmentSource::Node`]), because the general tree holds content of
/// its own for a window to read. A multitrack holds none: what a region reads
/// is in the multitrack's source table -- a recording, a buffer, a sequence of
/// notes -- and is named by a [`SourceRef`]. So the type says so, and a window
/// onto a node is not something a region can be.
///
/// On the wire it is the object a window onto samples always was, so every
/// multitrack written before this type existed reads unchanged.
///
/// **Both numbers are the source's own seconds**, which were fixed when it
/// was made and which no tempo change moves. They are not the timeline's: a
/// playrate scales one against the other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    /// The source this window is onto.
    pub source: SourceRef,
    /// Where it opens, in the source's seconds.
    #[serde(default)]
    pub start: f64,
    /// How long it lasts, in the source's seconds.
    ///
    /// **How much of the source the window reaches, never how much the region
    /// shows.** A region is a view onto its whole source: a trim hides what is
    /// behind an edge and pulling the edge back shows it again, so a trim or a
    /// split moves `start` and the region's own position and length, and
    /// leaves this alone. It is the whole take for a window over a file or a
    /// buffer, and the sum of the segments for a join, whose edges cannot be
    /// pulled past them. `start + duration` is therefore not the end of what
    /// plays: the region's length is. Decided 2026-09-13 after a join read
    /// this as what a trimmed box shows and asked for samples past its take.
    pub duration: Seconds,
}

/// What fills a region.
///
/// **Not [`crate::clipboard::Content`]**, which is what was *copied*. Two
/// nouns, two modules, and each is the right word where it stands: this one is
/// the `content` field of a region, and the wire tags it `fill`. Only the
/// clipboard's is re-exported at the crate root, so an unqualified `Content` is
/// always that one.
///
/// The half that fills the slot: a window onto a source, and nothing else
/// this build knows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "fill", rename_all = "lowercase")]
pub enum Content {
    /// A **window** onto a source.
    ///
    /// [`Window`] says which source, where the window opens and how long it
    /// lasts, in the units that source is addressed and measured in. A region
    /// adds the two things a *placement* of that window has and the window
    /// itself does not.
    Window {
        /// Which source, from where, for how long.
        window: Window,
        /// How fast the window is read, `1.0` being as recorded. A property of
        /// this placement: two regions over one source may play it at two
        /// rates, which is the ordinary case for a sampled instrument and the
        /// reason it is not on the source.
        #[serde(default = "one", skip_serializing_if = "crate::value::omit_one")]
        playrate: f64,
        /// The arguments of **this** evaluation, for a window onto something
        /// generated: a function placed twice is two evaluations, possibly with
        /// different arguments, and the document carries them without reading
        /// them. Empty for a window onto a recording, which evaluates nothing.
        #[serde(default, skip_serializing_if = "Opaque::is_empty")]
        args: Opaque,
        /// Whether the window **wraps**: past the end of the source it begins
        /// again, and before the beginning it shows the source's own tail.
        ///
        /// A property of this placement rather than of the source, for the
        /// reason `playrate` is: two regions over one recording may loop and
        /// not loop. It is what a box longer than what it reads *means* -- the
        /// alternative being that the box simply stops, which is what a box
        /// that does not loop does -- so it is here rather than in a view: it
        /// changes what sounds, and what sounds is the multitrack's.
        #[serde(
            rename = "loop",
            default,
            skip_serializing_if = "crate::value::omit_false"
        )]
        looping: bool,
    },
    /// A fill this build does not know, preserved whole.
    ///
    /// Among them, by decision, what the multitrack once held and does not:
    /// a `composite` (the general tree placed as one region) and a window
    /// onto a node of the general document. Both were `clausters.form`'s
    /// structure inside this one, and a multitrack has no nodes -- its
    /// regions are sources placed in seconds. A file that wrote either still
    /// reads, and the region is carried as it was written, drawn as a named
    /// box and played by nothing.
    #[serde(untagged)]
    Unknown(Value),
}

/// **The width a track is unless it says otherwise**, in channels: what a
/// new track is, and what the multitrack is.
pub const TRACK_CHANNELS: usize = 2;

fn stereo() -> usize {
    TRACK_CHANNELS
}

fn is_stereo(channels: &usize) -> bool {
    crate::value::omits() && *channels == TRACK_CHANNELS
}

/// Unity: a playrate that changes nothing, a fader that does nothing.
fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    crate::value::omits() && *value == 1.0
}

impl Content {
    /// A window onto a source, read as recorded and evaluating nothing.
    pub fn window(window: Window) -> Self {
        Self::Window {
            window,
            playrate: 1.0,
            args: Opaque::none(),
            looping: false,
        }
    }

    /// The window this content is, when it is one.
    pub fn as_window(&self) -> Option<&Window> {
        match self {
            Content::Window { window, .. } => Some(window),
            _ => None,
        }
    }

    /// The source this content windows, when it is a window.
    pub fn source(&self) -> Option<SourceId> {
        Some(self.as_window()?.source.source)
    }
}

/// One placed thing on a take lane: a span of the timeline, and what fills it.
///
/// The span is the region's own -- position, length, fades, layer -- and it is
/// measured in **seconds**, the multitrack's axis: where a thing sits is
/// physical time, and no tempo change moves it. What fills it is measured
/// along its own source -- the seconds of a recording, which a playrate scales
/// against the timeline's -- which is why the two halves cannot be added and
/// why they are two types.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Region {
    /// Its identity, and not its source's.
    pub id: NodeId,
    /// A referenceable label -- the same rule as [`crate::Node::name`]: a
    /// second way to refer to the region, never a second identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where it starts on the timeline, in seconds.
    pub position: Second,
    /// How long it occupies, in seconds. Not the content's length: a region may
    /// show part of what it holds, and trimming moves this without touching the
    /// source.
    pub length: Second,
    /// Which of the overlapping regions on this take lane is **drawn** on top,
    /// and is the one a press takes. Every one of them sounds: a lane's regions
    /// are summed.
    ///
    /// Overlap is legal and ordinary -- a crossfade *is* an overlap -- so the
    /// stack needs an order that survives a save. Higher is nearer the front,
    /// and of two on one layer the later one is ([`TakeLane::stacked`]).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub layer: u32,
    /// The fade in from the region's start. `None` is **the multitrack's
    /// default** ([`Defaults::fade`]), which is how every region is added with
    /// one without any writer having to put it there; a region that wants a
    /// butt edge says so with a fade of length 0. Read it through
    /// [`Region::fades`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<Fade>,
    /// The fade out ending at the region's end, by the same rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<Fade>,
    /// Silenced without being removed. The region's own, not its track's.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub muted: bool,
    /// **The region's level**: a linear gain, unity by default and written
    /// only when it is not. The clip's strip's `gain`, before the track's
    /// fader, so the two multiply: the first corrects the take, the second
    /// mixes it. Drawn as the top of the box's fade trapezoid.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub level: f64,
    /// **The region's pan**, -1 (left) to 1 (right), before the track's: the
    /// clip's strip's `pan`, a law over a mono source and a balance over a
    /// stereo one, as every strip's is.
    #[serde(default, skip_serializing_if = "crate::value::omit_zero")]
    pub pan: f64,
    /// The color the box is drawn in, as a CSS color string; `None` is the
    /// track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// **The region's snap point**: the instant inside it that lands on a
    /// grid line, an edge or a marker when it is moved, in seconds from its
    /// start, rather than its start. Over the material it was set on, as a
    /// curve's points are: a left trim moves it with the material, and a
    /// reverse mirrors it. Its start (0) unless it says otherwise.
    #[serde(default, skip_serializing_if = "crate::value::omit_zero_second")]
    pub snap: Second,
    /// **What of the region is held where it is**: its position, its length,
    /// or everything ([`Lock`]). An edit that changes what a lock holds is
    /// refused ([`lock::check`]); a verb over several regions leaves a locked
    /// one as it is.
    #[serde(default, skip_serializing_if = "Lock::is_open")]
    pub lock: Lock,
    /// **Which axis the region is fixed on** when the tempo map changes
    /// ([`Timebase`]); `None` is its track's ([`Track::timebase`]), and
    /// time when the track states none either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timebase: Option<Timebase>,
    /// **Read backwards**: the window is read from its `start` toward the
    /// source's beginning, a property of the reading and not a render. The
    /// window's `start` is then the second of the source the region's own
    /// zero reads, as it always is, so a trim and a split slide it the same
    /// way at a reading speed that is negative ([`Region::rate`]).
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub reverse: bool,
    /// **Kept at its pitch**: its playrate changes how long its content
    /// lasts and not how high it sounds, which is a stretch the reader
    /// makes (`clausters_core::dsp::stretch`). Off, the content is read as a
    /// tape is and its pitch follows its playrate.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub keep_pitch: bool,
    /// **Its transposition**, in semitones, over whatever the playrate does
    /// to the pitch: how high the content sounds, apart from how long it
    /// lasts.
    #[serde(default, skip_serializing_if = "crate::value::omit_zero")]
    pub pitch: f64,
    /// **Its formants kept** when it is transposed: the spectral envelope
    /// stays where it is and only the partials move. The offline tier keeps
    /// them; the real-time tier moves them with the pitch.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub formants: bool,
    /// **How the source's channels become the region's** ([`Matrix`]): the
    /// field's channel modes (swap, mono, left or right only) and a polarity
    /// inverted, as one matrix of the core's
    /// (`clausters_core::dsp::channel_matrix`). `None` is the source's
    /// channels as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<Matrix>,
    /// **The region group it belongs to**: regions, on one track or on
    /// several, selected and edited as one. A number the regions of one group
    /// share, and nothing else names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u64>,
    /// **The linked copies it is one of**: an edit to what one of them reads
    /// (its content, its reverse, its matrix) is made to all of them. A copy
    /// is independent unless linking is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<u64>,
    /// The curves that act on **this placement alone** -- its own gain, its pan,
    /// the parameters of whatever fills it.
    ///
    /// The same [`Automation`] a track carries, in the other place it belongs,
    /// and the difference is only *where it hangs*: a track's curve runs the
    /// length of the track and is drawn in a row beside it, a region's runs the
    /// length of the region and is drawn **inside** it. Both exist and neither
    /// stands in for the other -- a clip that has curves is a small track acting
    /// on itself alone.
    ///
    /// One type in two places rather than two types, because what a curve *is*
    /// does not change with its scope: a target in the caller's terms, points in
    /// seconds, and whether it is shown. A second type would be a
    /// second vocabulary, a second domain and a second editor for the same
    /// picture.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub automation: Vec<Automation<Second>>,
    /// **The region's effects**, in the order they process it: inserts on
    /// its clip, before its level and its pan ([`effects`]).
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub effects: Vec<Effect>,
    /// **The processes rendered into what it reads**, over what it read
    /// before ([`render::Processed`]): a list to change, take one out of or
    /// clear. `None` for a region nothing was applied to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processed: Option<render::Processed>,
    /// **The MIDI output its notes go out of**, by its port's name, whether
    /// it is open or not, on a track of any kind. `None` is its track's
    /// ([`Track::midi_output`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_output: Option<String>,
    /// What fills it.
    pub content: Content,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

fn is_zero_u32(n: &u32) -> bool {
    crate::value::omits() && *n == 0
}

/// **What of a region is held where it is**: three locks the field keeps
/// apart, each its own switch. A lock refuses an edit that would change
/// what it holds ([`lock::check`]), and is itself changed by an edit like
/// any other property: an edit that states a different lock is the lock
/// being changed, and may change what it held with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    /// Where it is: its position, its take lane and its track.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub position: bool,
    /// How long it is.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub length: bool,
    /// **Everything**: where it is, how long it is, what it reads and how it
    /// sounds. A region locked so is not edited at all.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub everything: bool,
}

impl Lock {
    /// No lock: every edit reaches the region.
    pub const OPEN: Lock = Lock {
        position: false,
        length: false,
        everything: false,
    };

    /// Every lock.
    pub const ALL: Lock = Lock {
        position: false,
        length: false,
        everything: true,
    };

    /// Whether its position is held.
    pub fn holds_position(&self) -> bool {
        self.position || self.everything
    }

    /// Whether its length is held.
    pub fn holds_length(&self) -> bool {
        self.length || self.everything
    }

    /// Whether anything is held.
    pub fn holds_any(&self) -> bool {
        self.position || self.length || self.everything
    }

    fn is_open(&self) -> bool {
        crate::value::omits() && !self.holds_any()
    }
}

/// **What a track's curves do while the transport rolls**, as the field
/// names the modes: whether they are heard, and whether a hand on a control
/// they move writes into them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationMode {
    /// The curves are ignored: the strip plays its own values.
    Off,
    /// The curves drive what they target; a hand writes nothing.
    Read,
    /// A hand on a control writes while it holds it, and the curve takes
    /// the control back when it lets go.
    Touch,
    /// A hand writes from its first touch until the transport stops,
    /// holding the last value after it lets go.
    Latch,
    /// Every control that is held writes from play to stop.
    Write,
    /// A hand writes a relative offset into the trim curve of what it
    /// holds, the curve kept.
    Trim,
}

impl AutomationMode {
    /// Whether a hand on a control writes into a curve in this mode.
    pub fn writes(self) -> bool {
        matches!(self, Self::Touch | Self::Latch | Self::Write | Self::Trim)
    }
}

/// **Which axis a region is fixed on** when the tempo map changes, as the
/// field has it: on the timeline's seconds, which no tempo moves, or on its
/// beats, the region moving with them, and stretched with them where it
/// says so ([`beats::retempo`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Timebase {
    /// Fixed in time: a tempo change moves nothing.
    Time,
    /// Its position is fixed on a beat: a tempo change moves it, and its
    /// length in seconds stays.
    Beats,
    /// Its position and its length are fixed on beats: a tempo change moves
    /// it and stretches it, its playrate following so it still reads the
    /// same span of its source.
    BeatsStretched,
}

/// **How a source's channels become a region's**: a gain for each channel of
/// the source in each channel of the region, a matrix of the core's
/// ([`ChannelMatrix`]).
///
/// Written in the core's **routing** form where it is one (each channel of
/// the region reads one channel of the source at unity, `-1` none), so the
/// picture can still be made of the source's peaks a channel at a time;
/// otherwise as its rows, one per channel of the region, a gain per channel
/// of the source. The field's channel modes are matrices of it
/// ([`Matrix::mode`]), and a polarity inverted is a row times -1
/// ([`Matrix::inverted`]): neither is a property of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Matrix {
    /// Channel `c` of the region reads channel `map[c]` of the source.
    Routing(Vec<i32>),
    /// Channel `c` of the region is the sum of the source's channels each
    /// times `rows[c][i]`.
    Gains(Vec<Vec<f64>>),
}

impl Matrix {
    /// **The matrix the core applies**, from a source `inputs` channels
    /// wide; the region is as wide as the matrix has rows.
    pub fn core(&self, inputs: usize) -> ChannelMatrix {
        match self {
            Matrix::Routing(map) => ChannelMatrix::routing(map, inputs, map.len()),
            Matrix::Gains(rows) => {
                let mut m = ChannelMatrix::silent(inputs, rows.len());
                for (output, row) in rows.iter().enumerate() {
                    for (input, gain) in row.iter().enumerate().take(inputs) {
                        m.set(output, input, *gain as f32);
                    }
                }
                m
            }
        }
    }

    /// **Its routing form**: region channel -> source channel, `-1` for
    /// silence, or `None` when a channel is a mix (more than one source
    /// channel, or one at a gain other than unity -- a polarity turned).
    pub fn routing(&self) -> Option<Vec<i32>> {
        match self {
            Matrix::Routing(map) => Some(map.clone()),
            Matrix::Gains(rows) => self
                .core(rows.iter().map(Vec::len).max().unwrap_or(0))
                .as_routing(),
        }
    }

    /// **A core matrix written as a region writes it**: its routing form
    /// where it is one, its rows otherwise.
    pub fn of(m: &ChannelMatrix) -> Matrix {
        match m.as_routing() {
            Some(map) => Matrix::Routing(map),
            None => Matrix::Gains(
                (0..m.outputs())
                    .map(|o| (0..m.inputs()).map(|i| f64::from(m.gain(o, i))).collect())
                    .collect(),
            ),
        }
    }

    /// How many channels the region it is stated on has.
    pub fn outputs(&self) -> usize {
        match self {
            Matrix::Routing(map) => map.len(),
            Matrix::Gains(rows) => rows.len(),
        }
    }

    /// **One of the field's channel modes** over a source `channels` wide,
    /// the region as wide as its source: `"normal"` (no matrix), `"swap"`
    /// (the channels in the other order), `"mono"` (every channel the
    /// average of all), `"left"` and `"right"` (the first or the second
    /// channel on every one). `None` for `"normal"`, and `Err` for a mode it
    /// does not know or one the source is too narrow for.
    pub fn mode(name: &str, channels: usize) -> Result<Option<Matrix>, String> {
        let n = channels.max(1);
        let m = match name {
            "normal" => return Ok(None),
            "swap" if n >= 2 => {
                let map: Vec<i32> = (0..n).rev().map(|c| c as i32).collect();
                ChannelMatrix::routing(&map, n, n)
            }
            "mono" => ChannelMatrix::mix(n, n),
            "left" => ChannelMatrix::routing(&vec![0; n], n, n),
            "right" if n >= 2 => ChannelMatrix::routing(&vec![1; n], n, n),
            "swap" | "right" => return Err(format!("a source of one channel has no {name}")),
            other => return Err(format!("no channel mode is called {other:?}")),
        };
        Ok(Some(Matrix::of(&m)))
    }

    /// **The same matrix with the polarity of channel `channel` of the
    /// region inverted** (every channel, for `None`): its row times -1.
    pub fn inverted(matrix: Option<&Matrix>, channels: usize, channel: Option<usize>) -> Matrix {
        let mut m = match matrix {
            Some(matrix) => matrix.core(channels.max(1)),
            None => ChannelMatrix::implicit(channels.max(1), channels.max(1)),
        };
        for output in 0..m.outputs() {
            if channel.is_some_and(|c| c != output) {
                continue;
            }
            for input in 0..m.inputs() {
                m.set(output, input, -m.gain(output, input));
            }
        }
        Matrix::of(&m)
    }
}

impl Region {
    /// Whether an edge of the region is a crossfade's.
    pub(crate) fn crossfades(&self) -> bool {
        let sides = [&self.fade_in, &self.fade_out];
        sides.into_iter().flatten().any(|fade| fade.crossfade)
    }

    /// Whether an edge of the region is there for what is beside it: a
    /// crossfade's, or a cut's.
    pub(crate) fn follows(&self) -> bool {
        let sides = [&self.fade_in, &self.fade_out];
        let mut stated = sides.into_iter().flatten();
        stated.any(|fade| fade.crossfade || fade.cut)
    }

    /// Whether `other` begins where this one ends and reads on from there.
    fn runs_into(&self, other: &Region) -> bool {
        (self.end().0 - other.position.0).abs() < 1e-9
            && self.length.0 > 0.0
            && other.length.0 > 0.0
            && self.reverse == other.reverse
            && self.reads_with(other)
    }

    /// **The edges this region sounds and is drawn with**, `(in, out)`: its
    /// own fade where it states one, the multitrack's default where it does
    /// not, and a butt edge where neither has one. Two that would overlap
    /// inside a short region are cut in proportion so they meet and do not
    /// cross: the trapezoid becomes a triangle, never a dip.
    ///
    /// The one reading of the rule, so a player, a picture and a join cannot
    /// disagree about what an edge sounds like.
    pub fn edges(&self, defaults: &Defaults) -> (Edge, Edge) {
        let edge = |own: &Option<Fade>| {
            let fade = own.as_ref().or(defaults.fade.as_ref());
            fade.map_or(
                Edge {
                    length: 0.0,
                    shape: equal_power(),
                    curve: 0.0,
                },
                |f| Edge {
                    length: f.length.get().max(0.0),
                    shape: f.shape,
                    curve: f.curve,
                },
            )
        };
        let (mut fade_in, mut fade_out) = (edge(&self.fade_in), edge(&self.fade_out));
        let length = self.length.get().max(0.0);
        let both = fade_in.length + fade_out.length;
        if both > length && both > 0.0 {
            let k = length / both;
            fade_in.length *= k;
            fade_out.length *= k;
        }
        (fade_in, fade_out)
    }

    /// The lengths of [`Self::edges`], in seconds.
    pub fn fades(&self, defaults: &Defaults) -> (f64, f64) {
        let (fade_in, fade_out) = self.edges(defaults);
        (fade_in.length, fade_out.length)
    }

    /// A region placed at `position`, `length` long, filled with `content`.
    pub fn new(id: NodeId, position: Second, length: Second, content: Content) -> Self {
        Self {
            id,
            name: None,
            position,
            length,
            layer: 0,
            fade_in: None,
            fade_out: None,
            muted: false,
            level: 1.0,
            pan: 0.0,
            color: None,
            snap: Second::ZERO,
            lock: Lock::default(),
            timebase: None,
            reverse: false,
            keep_pitch: false,
            pitch: 0.0,
            formants: false,
            matrix: None,
            group: None,
            link: None,
            automation: Vec::new(),
            effects: Vec::new(),
            processed: None,
            midi_output: None,
            content,
            extra: Extra::new(),
        }
    }

    /// **How fast the region reads its source, signed**: its playrate, and
    /// negative when it reads backwards. One box second is this many source
    /// seconds, so the window's start a trim or a split slides is
    /// `start + by * rate`, forwards or backwards alike. `1.0` for a fill
    /// that is not a window.
    pub fn rate(&self) -> f64 {
        let playrate = match &self.content {
            Content::Window { playrate, .. } => *playrate,
            Content::Unknown(_) => 1.0,
        };
        if self.reverse { -playrate } else { playrate }
    }

    /// **How high its content sounds, against its source**: the speed a
    /// tape would read it at to sound so, its transposition times its
    /// playrate unless it is kept at its pitch. Equal to the playrate's
    /// magnitude for a region read as a tape.
    pub fn heard(&self) -> f64 {
        let speed = if self.keep_pitch {
            1.0
        } else {
            self.rate().abs()
        };
        speed * 2f64.powf(self.pitch / 12.0)
    }

    /// **Whether it is read as a tape**: its pitch is its speed, neither
    /// kept nor transposed.
    pub fn as_tape(&self) -> bool {
        (self.heard() - self.rate().abs()).abs() <= 1e-12
    }

    /// Names it. A label, never an identity.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Where it ends: its position plus its length, on the same axis.
    pub fn end(&self) -> Second {
        self.position + self.length
    }

    /// **Whether `other` reads the source as this one would where it is**: the
    /// same content at the same rate, at the same place of it. The two halves
    /// of a cut do, and so does each and the region they were.
    pub(crate) fn reads_with(&self, other: &Region) -> bool {
        let (Content::Window { window: a, .. }, Content::Window { window: b, .. }) =
            (&self.content, &other.content)
        else {
            return false;
        };
        let by = (other.position - self.position).0;
        a.source.source == b.source.source
            && (self.rate() - other.rate()).abs() < 1e-9
            && (a.start + by * self.rate() - b.start).abs() < 1e-6
    }

    /// Whether the two occupy any of the same time. Half-open, so a region
    /// ending exactly where the next begins does not overlap it -- which is what
    /// makes a cut into two regions not a crossfade.
    pub fn overlaps(&self, other: &Region) -> bool {
        self.position < other.end() && other.position < self.end()
    }
}

/// One of a track's several contents: an ordered list of regions.
///
/// The field's structure under a name of its own: *playlist*, the other word
/// for it, means something else in most programs. A track holds several
/// and plays one, which is what comping is: record six passes into six take lanes,
/// then take from each.
///
/// The regions are kept in **position order**, so a written multitrack is stable
/// under re-saving and a diff of two saves is the edits rather than the
/// iteration order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeLane {
    /// Its identity.
    pub id: NodeId,
    /// A label -- "take 3", "comp", "verse".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The regions on it, in position order.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub regions: Vec<Region>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

/// How far a neighbour reaches into a region's side, in seconds, and whether
/// that overlap counts ([`TakeLane::reaches`]).
type Reach = (f64, bool);

impl TakeLane {
    /// **The edges `region` sounds and is drawn with on this lane**: its own
    /// fades as they are ([`Region::edges`]). A crossfade is not worked out
    /// here: the edit that made the overlap wrote it into the two regions'
    /// fades ([`TakeLane::crossfaded`]), so what an overlap sounds like is
    /// whatever its fades say, whether the switch is on or off now.
    ///
    /// **But a crossfade needs both of its regions heard.** Where every
    /// neighbour on that side is silent, the edge is the default one: there is
    /// nobody to fade into, and the crossfade written stays for when the
    /// neighbour sounds again. A silent region's own edges are as they are.
    pub fn edges(&self, region: &Region, defaults: &Defaults) -> (Edge, Edge) {
        let muted = |r: &Region| read::silenced(r);
        if !region.crossfades() || muted(region) || !self.regions.iter().any(muted) {
            return region.edges(defaults);
        }
        let (reach_in, reach_out) = self.reaches(region, &muted, &|_| true);
        let mut heard = region.clone();
        for (fade, reach) in [
            (&mut heard.fade_in, reach_in),
            (&mut heard.fade_out, reach_out),
        ] {
            if reach.is_none() && fade.as_ref().is_some_and(|fade| fade.crossfade) {
                *fade = None;
            }
        }
        heard.edges(defaults)
    }

    /// **How far a neighbour reaches into each side of `region`**, `(in, out)`
    /// in seconds, by the rule of [`crossfaded`](Self::crossfaded), and
    /// whether an overlap there is one that `counts`. The neighbours `apart`
    /// says are left out.
    fn reaches(
        &self,
        region: &Region,
        apart: &dyn Fn(&Region) -> bool,
        counts: &dyn Fn(NodeId) -> bool,
    ) -> (Option<Reach>, Option<Reach>) {
        let (start, end) = (region.position.get(), region.end().get());
        let mut reach_in: Option<Reach> = None;
        let mut reach_out: Option<Reach> = None;
        let longest = |reach: &mut Option<Reach>, overlap: f64, counted: bool| {
            let (was, any) = reach.unwrap_or((0.0, false));
            *reach = Some((was.max(overlap), any || counted));
        };
        for other in &self.regions {
            if other.id == region.id || apart(other) || !region.overlaps(other) {
                continue;
            }
            let counted = counts(region.id) || counts(other.id);
            let (o_start, o_end) = self.run_of(other, &|r| r.id == region.id || apart(r));
            if o_start < start && o_end > start && o_end < end {
                longest(&mut reach_in, o_end - start, counted);
            }
            if o_start > start && o_start < end && o_end > end {
                longest(&mut reach_out, end - o_start, counted);
            }
        }
        (reach_in, reach_out)
    }

    /// **The fades the automatic crossfade gives `region`** on this lane,
    /// `(in, out)` -- what an edit that leaves the lane like this writes into
    /// the region while [`Defaults::crossfade`] is on.
    ///
    /// Where it overlaps a neighbour, the earlier one's fade out and the later
    /// one's fade in each cover the overlap, so the longer two regions overlap
    /// the longer they crossfade, and two equal-power fades (the default
    /// shape) cross at constant power. A neighbour that starts before `region`
    /// and ends inside it sets its fade in; one that starts inside it and ends
    /// after it sets its fade out; the fade is never shorter than the default
    /// one, and several neighbours give each edge the longest overlap that
    /// reaches it. A neighbour cut in pieces is still one neighbour. A region
    /// **inside** another, or two that start or end on the
    /// same instant, cross nowhere -- there is no side for one to fade out on
    /// while the other fades in. **A mute changes none of it**: whether a
    /// region is heard is no fact of where it is, so a crossfade is made and
    /// kept over a muted one, and is heard once it sounds
    /// ([`edges`](Self::edges)).
    ///
    /// **Only an edge that is the default's or the crossfade's own is
    /// written**: an edge the region states -- a hand drew it, a script set it
    /// -- is the region's word on that edge and is kept, so a crossfade dragged
    /// shorter stays short. An edge the crossfade wrote follows the overlap,
    /// and where the overlap is gone it is taken away and the region has its
    /// own edge back; one a cut wrote is taken away once the other half of the
    /// cut no longer reads on beside it ([`Fade::cut`]). `counts` says which neighbours an overlap is asked of:
    /// the edit's own regions, so an overlap nobody touched -- made while the
    /// switch was off -- is left as it is, unless `region` is one of them.
    pub fn crossfaded(
        &self,
        region: &Region,
        defaults: &Defaults,
        counts: &dyn Fn(NodeId) -> bool,
    ) -> (Option<Fade>, Option<Fade>) {
        let base = defaults
            .fade
            .clone()
            .unwrap_or_else(|| Fade::of(Second(0.0)));
        let (reach_in, reach_out) = self.reaches(region, &|_| false, counts);
        let side = |own: &Option<Fade>, held: bool, reach: Option<(f64, bool)>| -> Option<Fade> {
            let own = &own.clone().filter(|fade| held || !fade.cut);
            let auto = own.as_ref().is_some_and(|f| f.crossfade);
            if own.is_some() && !auto {
                return own.clone();
            }
            match reach {
                // A crossfade already there follows whichever overlap holds
                // it; a new one is only made by an overlap the edit made.
                // Its length is the overlap's and its shape is its own, so a
                // shape chosen on it stays as the overlap moves.
                Some((overlap, counted)) if auto || counted => Some(Fade {
                    length: Second(base.length.get().max(overlap)),
                    crossfade: true,
                    ..own.clone().unwrap_or_else(|| base.clone())
                }),
                Some(_) => own.clone(),
                None => None,
            }
        };
        (
            side(
                &region.fade_in,
                self.regions.iter().any(|r| r.runs_into(region)),
                reach_in,
            ),
            side(
                &region.fade_out,
                self.regions.iter().any(|r| region.runs_into(r)),
                reach_out,
            ),
        )
    }

    /// **Every crossfade of the lane made as long as its overlap**, and taken
    /// away where there is none ([`crossfaded`](Self::crossfaded)), with the
    /// butt edges of a cut whose halves are no longer together. It makes no crossfade and writes no fade a region states.
    pub(crate) fn follow_overlaps(&mut self, defaults: &Defaults) {
        let followed: Vec<_> = self
            .regions
            .iter()
            .enumerate()
            .filter(|(_, region)| region.follows())
            .map(|(i, region)| (i, self.crossfaded(region, defaults, &|_| false)))
            .collect();
        for (i, (fade_in, fade_out)) in followed {
            self.regions[i].fade_in = fade_in;
            self.regions[i].fade_out = fade_out;
        }
    }

    /// Where `region` starts and ends **with the pieces it was cut from still
    /// beside it**, reading on from each other: the span of all of them.
    /// What `apart` says is no part of it.
    fn run_of(&self, region: &Region, apart: &dyn Fn(&Region) -> bool) -> (f64, f64) {
        let (mut first, mut last) = (region, region);
        let pieces = || self.regions.iter().filter(|r| !apart(r));
        while let Some(before) = pieces().find(|r| r.runs_into(first)) {
            first = before;
        }
        while let Some(after) = pieces().find(|r| last.runs_into(r)) {
            last = after;
        }
        (first.position.get(), last.end().get())
    }

    /// **The regions back to front**: by their layer, and on one layer by where
    /// they start.
    pub fn stacked(&self) -> Vec<&Region> {
        let mut out: Vec<&Region> = self.regions.iter().collect();
        out.sort_by_key(|region| region.layer);
        out
    }

    /// **The regions that are pieces of one `was` holds**, each with the one it
    /// was cut from: new, over time that one covered and reading what it read
    /// there. What is left of that one under its own id is not said.
    pub fn pieces_of(&self, was: &TakeLane) -> Vec<(NodeId, NodeId)> {
        let new = self.regions.iter().filter(|r| was.region(r.id).is_none());
        new.filter_map(|piece| {
            let of = was.regions.iter().find(|r| {
                r.position.0 <= piece.position.0 + 1e-9
                    && piece.end().0 <= r.end().0 + 1e-9
                    && r.reads_with(piece)
            });
            of.map(|of| (piece.id, of.id))
        })
        .collect()
    }

    /// **A cut changes nobody's place in the stack**: a piece starts later than
    /// the region it was cut from, so one that was over that region would come
    /// under it. The layers of those are raised as far as it takes. `pieces`
    /// says each with the region of `was` it was cut from.
    pub(crate) fn keep_stack(&mut self, was: &TakeLane, pieces: &[(NodeId, NodeId)]) {
        if pieces.is_empty() {
            return;
        }
        let pieces: BTreeMap<NodeId, NodeId> = pieces.iter().copied().collect();
        let before: BTreeMap<NodeId, usize> = (was.stacked().iter().enumerate())
            .map(|(rank, region)| (region.id, rank))
            .collect();
        let rank = |region: &Region| before.get(pieces.get(&region.id).unwrap_or(&region.id));
        let mut order: Vec<(usize, usize)> = (self.regions.iter().enumerate())
            .filter_map(|(i, region)| Some((*rank(region)?, i)))
            .collect();
        order.sort_unstable();
        for (at, &(over, i)) in order.iter().enumerate() {
            for &(under, j) in &order[..at] {
                let (above, below) = (&self.regions[i], &self.regions[j]);
                if under == over || !above.overlaps(below) {
                    continue;
                }
                let needs = below.layer + u32::from(i < j);
                self.regions[i].layer = above.layer.max(needs);
            }
        }
        area::ordered(&mut self.regions);
    }

    /// An empty take lane.
    pub fn new(id: NodeId) -> Self {
        Self {
            id,
            name: None,
            regions: Vec::new(),
            extra: Extra::new(),
        }
    }

    /// Names it.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Places a region and keeps the list in position order.
    pub fn place(&mut self, region: Region) {
        let at = self
            .regions
            .partition_point(|r| (r.position, r.layer) <= (region.position, region.layer));
        self.regions.insert(at, region);
    }

    /// The region with this id, if it is here.
    pub fn region(&self, id: NodeId) -> Option<&Region> {
        self.regions.iter().find(|r| r.id == id)
    }

    /// Where the last region ends, or the origin when there are none.
    pub fn end(&self) -> Second {
        self.regions
            .iter()
            .map(Region::end)
            .fold(Second::ZERO, Second::max)
    }
}

/// A curve over one parameter, in the time of whatever holds it.
///
/// The points are [`crate::Point`]s and this crate reads nothing about their
/// shape, for the reason that module states. What is *here* rather than there
/// is the placement: which parameter, and whether the curve is showing --
/// because a curve with nothing around it has no parameter to be about.
///
/// **One type, four holders, and the holder says what a point's `at` is.** A
/// [`Track`]'s curve is in seconds from the multitrack's start and a
/// [`Region`]'s in seconds from the region's; an
/// [`EventSequence`](crate::events::EventSequence)'s is in beats from the
/// sequence's start and an event's in beats from the note's -- running past
/// its end into the release. The target's vocabulary is the holder's too:
/// `{"port": ...}` on a track, `{"control" | "bend" | "pressure" | "timbre" |
/// "cc": ...}` with a `channel` in a sequence. What is the same in all four --
/// the points, their editing, their drawing, their tabulation -- is why it is
/// one type.
///
/// **The axis is the type's parameter** ([`Axis`]): a track's and a region's
/// curves are `Automation<Second>`, a sequence's and an event's
/// `Automation<Beat>`, and a curve nothing places is `Automation<f64>`, the
/// default. The wire is the same number on all of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound = "T: Axis")]
pub struct Automation<T = f64> {
    /// Its identity.
    pub id: NodeId,
    /// A label, when the target's own name is not what the user calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// **What this automates**, in the client's terms and never read here: a
    /// control name, a bus, a plugin's parameter index. The same door a leaf's
    /// configuration is, and for the same reason -- the parameters of a def
    /// belong to whoever wrote the def.
    #[serde(default, skip_serializing_if = "Opaque::is_empty")]
    pub target: Opaque,
    /// The curve, `at` in the unit and from the origin of whatever holds it
    /// (see the type).
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub points: Vec<crate::Point<T>>,
    /// Whether the curve is shown. **The view's**, and here rather than in the
    /// host because which curves a person had open is part of reopening the
    /// multitrack as they left it.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub visible: bool,
    /// Whether the curve is being applied. A curve can be kept and switched off
    /// without being deleted, which is what an arm/bypass is.
    #[serde(default = "yes", skip_serializing_if = "crate::value::omit_true")]
    pub enabled: bool,
    /// **A trim curve**: its values are added to the curve of the same
    /// target, in decibels over a gain ([`trims`]), so a level is adjusted
    /// over existing automation without rewriting it. A trim with no curve
    /// beside it adds to the strip's own value.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub trim: bool,
    /// **Its curve regions**: spans of it that are objects, copied, moved
    /// and linked as a region is ([`curve_regions`]). The points are the
    /// curve's; a region names the span they are in.
    #[serde(default = "Vec::new", skip_serializing_if = "crate::value::omit_empty")]
    pub regions: Vec<curve_regions::CurveRegion<T>>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

fn yes() -> bool {
    true
}

impl<T: Axis> Automation<T> {
    /// A curve over `target`, with no points yet.
    pub fn new(id: NodeId, target: Opaque) -> Self {
        Self {
            id,
            name: None,
            target,
            points: Vec::new(),
            visible: false,
            enabled: true,
            trim: false,
            regions: Vec::new(),
            extra: Extra::new(),
        }
    }
}

/// A row of the multitrack: several take lanes, one of them playing, plus the
/// curves over it and whatever the client says it is.
///
/// **What a track *is* -- an instrument, a bus, a folder -- is not here.** That
/// is `config`, carried and never interpreted, for the reason a leaf is opaque:
/// a def is code in the language of whoever wrote it. What the document owns is
/// the structure: which take lanes, which one plays, what is placed on them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Its identity.
    pub id: NodeId,
    /// What it is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// **What is written about it**: free text, of as many lines as it takes,
    /// kept with the multitrack and read by nothing that sounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Its contents. A track always has at least one take lane; the several are what
    /// comping is made of.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub take_lanes: Vec<TakeLane>,
    /// Which lane plays, as an index into [`Track::take_lanes`].
    ///
    /// An index and not an id because it is a *choice among these*, and a
    /// choice that names something absent is a state the format should not be
    /// able to express. [`Track::active_take_lane`] answers `None` when it does
    /// anyway, rather than panicking on a file somebody hand-edited.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub active: usize,
    /// The curves over it.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub automation: Vec<Automation<Second>>,
    /// **The track's effects**, in the order they process it: inserts on its
    /// mix, before its fader ([`effects`]).
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub effects: Vec<Effect>,
    /// Silenced.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub muted: bool,
    /// Soloed. Whether a solo anywhere silences everything else is the mixer's
    /// rule and not the document's; what the document holds is that this one
    /// was marked.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub soloed: bool,
    /// **Where this track's fader is**, as a linear gain. Unity by default,
    /// which is where a track that never said otherwise sits.
    ///
    /// A field of its own for the reason [`Track::channels`] is one: it decides
    /// what the multitrack sounds like, so reopening has to give back the mix it was
    /// left with, and a key in [`Track::config`] is a thing one client
    /// interprets and another carries. The mixer's rules on top of it -- what a
    /// mute does, what somebody else's solo does -- are still nobody's business
    /// here; what is here is the number.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub level: f64,
    /// **Where this track's image sits**, `-1` (left) to `1` (right): a pan
    /// law over a mono track and a balance over a stereo one, as every
    /// strip's `pan` is (`clausters_core::graphs::mixer::PAN`). Centred by
    /// default and written only when it is not.
    #[serde(default, skip_serializing_if = "crate::value::omit_zero")]
    pub pan: f64,
    /// **How wide its stereo image is**: `1` as recorded, `0` mono, `2` as
    /// wide as the strip makes it (`clausters_core::graphs::mixer::WIDTH`).
    /// As recorded by default and written only when it is not.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub width: f64,
    /// The color it is drawn in, as a CSS color string: its header, and the
    /// boxes on it that state none of their own. `None` is the theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// **How wide this track is**, in channels.
    ///
    /// A field of its own rather than a line in [`Track::config`], because the
    /// two clients have to write it the same way: it decides the mix, so
    /// reopening a multitrack has to give back the mix it was left with, and an
    /// opaque one client interprets and the other does not would not. Two by
    /// default, which is what a track is unless it says otherwise.
    #[serde(default = "stereo", skip_serializing_if = "is_stereo")]
    pub channels: usize,
    /// What this track is, in the client's terms: its instrument, its routing,
    /// its plugins. Carried, never interpreted.
    #[serde(default, skip_serializing_if = "Opaque::is_empty")]
    pub config: Opaque,
    /// **What it plays** ([`routing::Feed`]): its regions, or a bus other
    /// tracks write -- a bus track, a return.
    #[serde(default, skip_serializing_if = "Feed::is_regions")]
    pub feed: Feed,
    /// **Where its output goes** ([`routing::Output`]): its parent (the
    /// group that sums it, or the master), the master, a bus, or nowhere.
    #[serde(default, skip_serializing_if = "routing::Output::is_default")]
    pub output: routing::Output,
    /// **Its sends**, each its signal at one of three taps carried to a bus.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub sends: Vec<Send>,
    /// **The tracks it contains**, by id: for display, selection and edits.
    /// Containment carries no signal.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub children: Vec<NodeId>,
    /// **A folder**, whether it holds tracks yet or not: what keeps a folder
    /// made empty, or emptied, one ([`Track::is_folder`]).
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub folder: bool,
    /// **Whether its children's outputs go to the bus it is fed by**, those
    /// of them that name none: a folder that sums them.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub route_children: bool,
    /// **Never silenced by a solo** elsewhere.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub solo_safe: bool,
    /// **Out of sight**: it takes no row and has no strip in a mixer, and
    /// neither does what it holds ([`routing::out_of_sight`]). It sounds as
    /// it did. Kept with the multitrack, as which of its curves are shown is.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub hidden: bool,
    /// **Where its meter reads it**: after its fader, the default, before
    /// it, or before its effects -- the taps a send reads at. What it
    /// sounds like is not changed.
    #[serde(default, skip_serializing_if = "routing::Tap::is_default")]
    pub meter_tap: routing::Tap,
    /// **Its instrument**: what plays its notes, those that name none of
    /// their own ([`effects::INSTRUMENT`]). The def of a synth, made for each
    /// note with its values as the controls the note does not say; or a
    /// hosted plugin (one with an [`Effect::plugin`]), which the track holds
    /// one node of and gives every note. Written as the def's name when it is
    /// nothing more.
    #[serde(
        default,
        with = "effects::instrument",
        skip_serializing_if = "Option::is_none"
    )]
    pub instrument: Option<Effect>,
    /// **Frozen**: what it plays, after its effects and before its fader,
    /// rendered ([`render::Frozen`]); its regions and its effects are kept
    /// to unfreeze to. `None` for a track that plays itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<render::Frozen>,
    /// **Which axis its regions are fixed on** when the tempo map changes,
    /// each that states none of its own ([`Timebase`],
    /// [`beats::timebase_of`]); `None` is time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timebase: Option<Timebase>,
    /// **The device's input channels it records**, in order, counted from
    /// zero: as many as what it records is wide. Empty is the device's first
    /// ones, as many as the track plays ([`recording::inputs_of`]).
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub record_inputs: Vec<usize>,
    /// **The MIDI input it hears and records**, by the name its device goes
    /// by, whether it is connected or not. `None` is every one there is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_input: Option<String>,
    /// **The MIDI output its notes go out of**, by its port's name, whether
    /// it is open or not. `None` is no output: its instrument plays them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_output: Option<String>,
    /// **Never recorded onto**: an arm of it is refused until this is off.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub record_safe: bool,
    /// **Whether its input is heard through it** ([`recording::Monitor`]).
    #[serde(default, skip_serializing_if = "recording::Monitor::is_off")]
    pub monitor: recording::Monitor,
    /// **What its curves do while the transport rolls** ([`AutomationMode`]):
    /// `None` is read, the curves driving what they target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_mode: Option<AutomationMode>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

fn is_zero_usize(n: &usize) -> bool {
    crate::value::omits() && *n == 0
}

impl Track {
    /// A track with one empty take lane, which is the smallest one that means
    /// anything.
    pub fn new(id: NodeId, lane: NodeId) -> Self {
        Self {
            id,
            name: None,
            comment: None,
            take_lanes: vec![TakeLane::new(lane)],
            active: 0,
            automation: Vec::new(),
            effects: Vec::new(),
            muted: false,
            soloed: false,
            level: one(),
            pan: 0.0,
            width: one(),
            color: None,
            channels: stereo(),
            config: Opaque::none(),
            feed: Feed::Regions,
            output: routing::Output::Parent,
            sends: Vec::new(),
            children: Vec::new(),
            folder: false,
            route_children: false,
            solo_safe: false,
            hidden: false,
            meter_tap: routing::Tap::PostFader,
            instrument: None,
            frozen: None,
            timebase: None,
            record_inputs: Vec::new(),
            midi_input: None,
            midi_output: None,
            record_safe: false,
            monitor: recording::Monitor::Off,
            automation_mode: None,
            extra: Extra::new(),
        }
    }

    /// Names it.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// **Whether it is a folder**: one made as a folder, or one that holds
    /// tracks.
    pub fn is_folder(&self) -> bool {
        self.folder || !self.children.is_empty()
    }

    /// **Whether it is a folder that sums its children**, through the bus it
    /// is fed by ([`Track::route_children`]).
    pub fn sums(&self) -> bool {
        self.is_folder() && self.route_children && self.feed.bus().is_some()
    }

    /// **Whether it has a strip**: every track but a folder that does not sum,
    /// which only holds tracks, with no node, no fader and no meter.
    pub fn has_strip(&self) -> bool {
        !self.is_folder() || self.sums()
    }

    /// The take lane that plays, or `None` when [`Track::active`] names one that is
    /// not there.
    pub fn active_take_lane(&self) -> Option<&TakeLane> {
        self.take_lanes.get(self.active)
    }

    /// **The MIDI output the notes of `region`, one of its own that play, go
    /// out of**: the region's, or the track's where it names none.
    #[must_use]
    pub fn output_for(&self, region: NodeId) -> Option<&str> {
        let mut regions = self.active_take_lane()?.regions.iter();
        let held = regions.find(|r| r.id == region)?;
        held.midi_output
            .as_ref()
            .or(self.midi_output.as_ref())
            .map(String::as_str)
    }

    /// The take lane that plays, to be edited.
    pub fn active_take_lane_mut(&mut self) -> Option<&mut TakeLane> {
        self.take_lanes.get_mut(self.active)
    }

    /// Where the track's last region ends, across **every** take lane -- what it
    /// spans, not what it plays, since an alternate take is still part of the
    /// multitrack.
    pub fn end(&self) -> Second {
        self.take_lanes
            .iter()
            .map(TakeLane::end)
            .fold(Second::ZERO, Second::max)
    }
}

// ---- the timeline the tracks are placed on ----

/// One entry of the tempo map: from here on, this tempo.
///
/// **The map is a musical structure the document holds**, not the axis it
/// places things on. Regions, fades, curves and markers are in seconds, and an
/// edit of the tempo moves none of them; what reads the map is a ruler drawing
/// beats and bars over that time, and a snap to them. So an entry is stated
/// where a map states it -- at a beat -- and in the unit every tempo in this
/// project is in: beats per **second**.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tempo {
    /// Where the change happens.
    pub at: Beat,
    /// Beats per second from here on. Beats per minute is presentation -- a
    /// ruler's label, a text field -- and never what is stored.
    pub tempo: f64,
    /// Whether the tempo **ramps** from here to the next entry rather than
    /// stepping. A ritardando is a ramp; a section change is a step.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub ramp: bool,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

impl Tempo {
    /// A step to `tempo` beats a second at `at`.
    pub fn at(at: Beat, tempo: f64) -> Self {
        Self {
            at,
            tempo,
            ramp: false,
            extra: Extra::new(),
        }
    }

    /// The same, ramping to whatever comes next.
    pub fn ramping(mut self) -> Self {
        self.ramp = true;
        self
    }
}

/// One entry of the meter map: from here on, this time signature.
///
/// It says how beats make **bars**, which is what a ruler draws and what a
/// snap-to-bar means. It never moves a beat: a meter change does not shift what
/// is placed, it re-bars it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    /// Where the change happens.
    pub at: Beat,
    /// Beats per bar.
    pub beats: u32,
    /// Which note value gets the beat -- 4 for a quarter, 8 for an eighth.
    pub unit: u32,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

impl Meter {
    /// `beats`/`unit` from `at` on.
    pub fn at(at: Beat, beats: u32, unit: u32) -> Self {
        Self {
            at,
            beats,
            unit,
            extra: Extra::new(),
        }
    }
}

/// A span of the timeline: the loop, the punch, a named region of the multitrack.
///
/// Half-open, like [`crate::Range`] and for the same reason: two ranges that
/// meet do not overlap, so a multitrack cut into sections has no ambiguous frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Span {
    /// Where it starts, in seconds.
    pub start: Second,
    /// Where it ends, exclusive.
    pub end: Second,
}

impl Span {
    /// The span from `start` to `end`.
    pub fn new(start: Second, end: Second) -> Self {
        Self { start, end }
    }

    /// How long it is.
    pub fn length(&self) -> Second {
        (self.end - self.start).clamp_positive()
    }

    /// Whether it covers nothing.
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// The multitrack: the tracks, and the timeline they are placed on.
///
/// What is here rather than on a track is what the **multitrack** has one of: the
/// tempo map, the meter map, the markers, the loop. A track has none of them
/// and never disagrees with another track about them, which is the whole
/// argument for where they live.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "WrittenMultitrack")]
pub struct Multitrack {
    /// What this multitrack is *at*, and the whole of what a stale edit is stale
    /// against.
    ///
    /// The twin of [`crate::Document::version`] and deliberately a second
    /// counter rather than a shared one: the tree and the multitrack are two
    /// descriptions today, and an editor of one is not editing the other, so
    /// one number would make every edit to either look like a change to both.
    /// When the tree comes off, this is the counter that stays.
    ///
    /// It stays out of the file while it is the first version, so an unedited
    /// multitrack still writes an empty object -- the counter defaults back to the
    /// same number on the way in, so nothing is lost by leaving it out.
    #[serde(default = "first_version", skip_serializing_if = "is_first_version")]
    pub version: u64,
    /// The tracks, in the order they are shown.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub tracks: Vec<Track>,
    /// **How wide the multitrack is**, in channels -- the master's own width, and
    /// what a track's output is mixed into. Here for the reason
    /// [`Track::channels`] is: it decides the mix, so it has to survive a save
    /// and it has to mean the same thing to both clients.
    #[serde(default = "stereo", skip_serializing_if = "is_stereo")]
    pub channels: usize,
    /// The tempo map, in position order. Empty means the reader's own default,
    /// which the document does not name: a multitrack that never said a tempo did
    /// not say one, and inventing 120 here would be this crate deciding a
    /// musical question.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub tempo: Vec<Tempo>,
    /// The meter map, in position order.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub meter: Vec<Meter>,
    /// The named points, in position order.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub markers: Vec<Marker>,
    /// The loop span, when one is set. Whether looping is *on* is the
    /// transport's, not the document's; what the multitrack holds is where.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_span: Option<Span>,
    /// The punch span, when one is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub punch: Option<Span>,
    /// **What a property of a region is when the region does not say.**
    #[serde(default, skip_serializing_if = "Defaults::is_default")]
    pub defaults: Defaults,
    /// **The session's buses** ([`routing::Bus`]): what outputs and sends
    /// write and a bus track reads.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub buses: Vec<Bus>,
    /// **The link sets** ([`links::LinkSet`]): edit links, mix links and
    /// VCAs, tracks sharing attributes.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub links: Vec<LinkSet>,
    /// **The master**: the strip every track's output reaches last.
    #[serde(default, skip_serializing_if = "Master::is_default")]
    pub master: Master,
    /// **The sections** ([`sections::Section`]): named spans of the
    /// timeline, in position order.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub sections: Vec<sections::Section>,
    /// **The chain**: sections by id, in the order they play
    /// ([`sections::flatten`]).
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub chain: Vec<NodeId>,
    /// **The mix snapshots** ([`snapshots::Snapshot`]).
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub snapshots: Vec<snapshots::Snapshot>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

/// **The master**: the last strip, where every track's output is summed and
/// the multitrack leaves for the hardware.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Master {
    /// **Its effects**, in the order they process the mix, before its fader.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub effects: Vec<Effect>,
    /// **Its fader**, as a linear gain.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub level: f64,
    /// Its balance, `-1` to `1`, over a stereo master.
    #[serde(default, skip_serializing_if = "crate::value::omit_zero")]
    pub pan: f64,
    /// **The curves over its ports**: its level, its pan, its effects'
    /// controls (`fx/<id>`).
    #[serde(default, skip_serializing_if = "crate::value::omit_empty")]
    pub automation: Vec<Automation<Second>>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

impl Default for Master {
    fn default() -> Self {
        Self {
            effects: Vec::new(),
            level: one(),
            pan: 0.0,
            automation: Vec::new(),
            extra: Extra::new(),
        }
    }
}

impl Master {
    fn is_default(&self) -> bool {
        crate::value::omits() && *self == Self::default()
    }
}

/// **What a multitrack is read from**: its fields as they are written, before
/// the ids are taken in. Every reading of a multitrack (a document file, a
/// client's JSON, a state a history restores) goes through
/// [`ids::repair`], so a file that names one id twice opens with each thing
/// under an id of its own rather than as two things edited into each other.
#[derive(Deserialize)]
struct WrittenMultitrack {
    #[serde(default = "first_version")]
    version: u64,
    #[serde(default)]
    tracks: Vec<Track>,
    #[serde(default = "stereo")]
    channels: usize,
    #[serde(default)]
    tempo: Vec<Tempo>,
    #[serde(default)]
    meter: Vec<Meter>,
    #[serde(default)]
    markers: Vec<Marker>,
    #[serde(default)]
    loop_span: Option<Span>,
    #[serde(default)]
    punch: Option<Span>,
    #[serde(default)]
    defaults: Defaults,
    #[serde(default)]
    buses: Vec<Bus>,
    #[serde(default)]
    links: Vec<LinkSet>,
    #[serde(default)]
    master: Master,
    #[serde(default)]
    sections: Vec<sections::Section>,
    #[serde(default)]
    chain: Vec<NodeId>,
    #[serde(default)]
    snapshots: Vec<snapshots::Snapshot>,
    #[serde(flatten, default)]
    extra: Extra,
}

impl From<WrittenMultitrack> for Multitrack {
    fn from(written: WrittenMultitrack) -> Self {
        let mut multitrack = Self {
            version: written.version,
            tracks: written.tracks,
            channels: written.channels,
            tempo: written.tempo,
            meter: written.meter,
            markers: written.markers,
            loop_span: written.loop_span,
            punch: written.punch,
            defaults: written.defaults,
            buses: written.buses,
            links: written.links,
            master: written.master,
            sections: written.sections,
            chain: written.chain,
            snapshots: written.snapshots,
            extra: written.extra,
        };
        ids::repair(&mut multitrack);
        multitrack
    }
}

/// **The multitrack's defaults for the properties of a region**: what one is when
/// it does not say -- written as defaults for a property rather than as a
/// setting of some feature, so the same table can hold another property's
/// default later.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Defaults {
    /// The fade every region's edge has unless the region says otherwise:
    /// [`DEFAULT_FADE`] seconds when a file names none, and `null` for none at
    /// all in this multitrack. An edge never meets the silence beside it as a
    /// step unless somebody asked for one.
    #[serde(default = "default_fade")]
    pub fade: Option<Fade>,
    /// The fade [`fade`](Self::fade) was when the automatic fades were turned
    /// off, kept so that turning them on gives back this multitrack's own
    /// ([`turn_fades`](Self::turn_fades)). It sounds nowhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_kept: Option<Fade>,
    /// **Whether an edit that makes two regions overlap crossfades them**: on,
    /// the edit writes the crossfade into the earlier one's fade out and the
    /// later one's fade in ([`TakeLane::crossfaded`]); off, each keeps the
    /// fades it states and the overlap is two regions summed. A facility of
    /// editing, and one that can be turned off: turning it off or on changes
    /// no region, only the edits that follow. On when a file names nothing.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub crossfade: bool,
    /// **How a region whose pitch is not its speed is read while the
    /// multitrack plays**: by the phase vocoder's real-time variant, unless
    /// this asks for WSOLA, a simpler algorithm at about half the cost and
    /// well below in quality. A render that reads as heard reads with it
    /// too; one read offline reads with the phase vocoder's offline variant
    /// whatever this says. The vocoder when a file names nothing.
    #[serde(default, skip_serializing_if = "is_vocoder")]
    pub real_time_stretch: RealTimeStretch,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

/// The length of a region's edge when nothing says otherwise, in seconds: a
/// few milliseconds, long enough that a step into or out of silence is not a
/// click and short enough that nothing that starts with an attack loses it.
pub const DEFAULT_FADE: f64 = 0.015;

fn default_fade() -> Option<Fade> {
    Some(Fade::default())
}

fn on() -> bool {
    true
}

fn is_on(value: &bool) -> bool {
    crate::value::omits() && *value
}

fn is_vocoder(value: &RealTimeStretch) -> bool {
    crate::value::omits() && *value == RealTimeStretch::Vocoder
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            fade: default_fade(),
            fade_kept: None,
            crossfade: true,
            real_time_stretch: RealTimeStretch::Vocoder,
            extra: Extra::new(),
        }
    }
}

impl Defaults {
    /// **The automatic fades turned off, or on again as they were**; `new` is
    /// the fade of a multitrack that never had one.
    pub fn turn_fades(&mut self, on: bool, new: Option<&Fade>) {
        if on == self.fade.is_some() {
            return;
        }
        if on {
            let kept = self.fade_kept.take().or_else(|| new.cloned());
            self.fade = Some(kept.unwrap_or_default());
        } else {
            self.fade_kept = self.fade.take();
        }
    }

    fn is_default(&self) -> bool {
        crate::value::omits() && *self == Self::default()
    }
}

fn first_version() -> u64 {
    crate::FIRST_VERSION
}

fn is_first_version(version: &u64) -> bool {
    crate::value::omits() && *version == crate::FIRST_VERSION
}

impl Default for Multitrack {
    fn default() -> Self {
        Self {
            version: crate::FIRST_VERSION,
            tracks: Vec::new(),
            channels: stereo(),
            tempo: Vec::new(),
            meter: Vec::new(),
            markers: Vec::new(),
            loop_span: None,
            punch: None,
            defaults: Defaults::default(),
            buses: Vec::new(),
            links: Vec::new(),
            master: Master::default(),
            sections: Vec::new(),
            chain: Vec::new(),
            snapshots: Vec::new(),
            extra: Extra::new(),
        }
    }
}

impl Multitrack {
    /// An empty multitrack: no tracks, and a timeline that says nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// The take lane with this id, wherever it is, and the track that holds it.
    pub fn take_lane(&self, id: NodeId) -> Option<(&Track, &TakeLane)> {
        self.tracks
            .iter()
            .find_map(|t| t.take_lanes.iter().find(|l| l.id == id).map(|l| (t, l)))
    }

    /// The same, to be edited.
    pub fn take_lane_mut(&mut self, id: NodeId) -> Option<&mut TakeLane> {
        self.tracks
            .iter_mut()
            .flat_map(|t| t.take_lanes.iter_mut())
            .find(|l| l.id == id)
    }

    /// The region with this id, and where it sits: which track, which take lane.
    ///
    /// A region names one appearance, so this answers with the address an
    /// intent needs rather than only the object.
    pub fn locate(&self, id: NodeId) -> Option<(&Track, &TakeLane, &Region)> {
        self.tracks.iter().find_map(|t| {
            t.take_lanes
                .iter()
                .find_map(|l| l.region(id).map(|r| (t, l, r)))
        })
    }

    /// The edges region `id` sounds with, crossfades included
    /// ([`TakeLane::edges`]), or `None` for no such region.
    pub fn edges(&self, id: NodeId) -> Option<(Edge, Edge)> {
        let (_, lane, region) = self.locate(id)?;
        Some(lane.edges(region, &self.defaults))
    }

    /// Every automation curve in the multitrack -- a track's, and the ones a region
    /// carries for itself.
    ///
    /// One walk, because a curve is a curve: what tells the two apart is how
    /// long they run and where they are drawn, which is the caller's question
    /// and not the lookup's.
    pub fn automations(&self) -> impl Iterator<Item = &Automation<Second>> {
        self.tracks.iter().flat_map(|t| {
            t.automation.iter().chain(
                t.take_lanes
                    .iter()
                    .flat_map(|l| l.regions.iter().flat_map(|r| r.automation.iter())),
            )
        })
    }

    /// The automation curve with this id, wherever it is.
    pub fn automation(&self, id: NodeId) -> Option<&Automation<Second>> {
        self.automations().find(|a| a.id == id)
    }

    /// The automation curve with this id, wherever it is, to be edited.
    pub fn automation_mut(&mut self, id: NodeId) -> Option<&mut Automation<Second>> {
        self.tracks.iter_mut().find_map(|t| {
            if let Some(found) = t.automation.iter_mut().find(|a| a.id == id) {
                return Some(found);
            }
            t.take_lanes
                .iter_mut()
                .flat_map(|l| l.regions.iter_mut())
                .flat_map(|r| r.automation.iter_mut())
                .find(|a| a.id == id)
        })
    }

    /// The track with this id.
    pub fn track(&self, id: NodeId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    /// The track with this id, to be edited.
    pub fn track_mut(&mut self, id: NodeId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    /// Where the last region ends, across every track and every take lane -- how long
    /// the multitrack is.
    pub fn end(&self) -> Second {
        self.tracks
            .iter()
            .map(Track::end)
            .fold(Second::ZERO, Second::max)
    }

    /// The tempo in force at `at`, or `None` when the map says nothing.
    ///
    /// **The entry, not a converted position.** Turning a beat into seconds
    /// needs the whole map walked and a ramp integrated, which is
    /// [`nodes::tempo_map`]'s, in the shared core's `TempoMap`.
    pub fn tempo_at(&self, at: Beat) -> Option<&Tempo> {
        self.tempo.iter().rev().find(|t| t.at <= at)
    }

    /// The meter in force at `at`, or `None` when the map says nothing.
    pub fn meter_at(&self, at: Beat) -> Option<&Meter> {
        self.meter.iter().rev().find(|m| m.at <= at)
    }

    /// Adds a tempo entry, keeping the map in position order and replacing any
    /// entry already at that beat -- two tempos at one position is a state the
    /// map should not be able to hold.
    pub fn set_tempo(&mut self, tempo: Tempo) {
        self.tempo.retain(|t| t.at != tempo.at);
        let at = self.tempo.partition_point(|t| t.at < tempo.at);
        self.tempo.insert(at, tempo);
    }

    /// Adds a meter entry, on the same rule.
    pub fn set_meter(&mut self, meter: Meter) {
        self.meter.retain(|m| m.at != meter.at);
        let at = self.meter.partition_point(|m| m.at < meter.at);
        self.meter.insert(at, meter);
    }

    /// Every region in the multitrack, in track then take lane then position
    /// order -- **every** take lane, not only the ones that play, because an
    /// alternate take still names the source it plays and a save that forgot
    /// it would reopen missing the take nobody chose yet.
    pub fn regions(&self) -> impl Iterator<Item = &Region> {
        self.tracks
            .iter()
            .flat_map(|t| t.take_lanes.iter())
            .flat_map(|l| l.regions.iter())
    }

    /// Adds a marker, keeping them in position order. Several markers may share
    /// an instant: unlike a tempo, two names for one moment is a thing people do.
    pub fn add_marker(&mut self, marker: Marker) {
        let at = self.markers.partition_point(|m| m.at <= marker.at);
        self.markers.insert(at, marker);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lifetime;

    fn window(source: u64) -> Window {
        Window {
            source: SourceRef {
                source: SourceId(source),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 2.0,
        }
    }

    fn region(id: u64, at: f64, len: f64) -> Region {
        Region::new(
            NodeId(id),
            Second(at),
            Second(len),
            Content::window(window(1)),
        )
    }

    #[test]
    fn a_region_ends_where_its_span_ends_and_not_where_its_content_does() {
        // The window is two seconds of the source; the region shows one second
        // of it. Trimming moves the region and never the source.
        let r = region(1, 4.0, 1.0);
        assert_eq!(r.end(), Second(5.0));
        assert_eq!(r.content.as_window().unwrap().duration, 2.0);
    }

    #[test]
    fn regions_that_touch_do_not_overlap_and_regions_that_share_time_do() {
        assert!(!region(1, 0.0, 4.0).overlaps(&region(2, 4.0, 4.0)));
        assert!(region(1, 0.0, 4.0).overlaps(&region(2, 3.0, 4.0)));
    }

    #[test]
    fn one_source_under_six_regions_is_referenced_and_not_copied() {
        // The oldest open decision, as a test: six placements, six identities,
        // one source.
        let mut lane = TakeLane::new(NodeId(10));
        for i in 0..6 {
            lane.place(region(100 + i, i as f64 * 4.0, 4.0));
        }
        let sources: Vec<_> = lane
            .regions
            .iter()
            .map(|r| r.content.source().unwrap())
            .collect();
        assert!(sources.iter().all(|s| *s == SourceId(1)));
        assert_eq!(lane.regions.len(), 6);
        assert_eq!(lane.region(NodeId(103)).unwrap().position, Second(12.0));
    }

    #[test]
    fn placing_keeps_a_lane_in_position_order() {
        let mut lane = TakeLane::new(NodeId(10));
        lane.place(region(3, 8.0, 2.0));
        lane.place(region(1, 0.0, 2.0));
        lane.place(region(2, 4.0, 2.0));
        let at: Vec<_> = lane.regions.iter().map(|r| r.position).collect();
        assert_eq!(at, vec![Second(0.0), Second(4.0), Second(8.0)]);
        assert_eq!(lane.end(), Second(10.0));
    }

    #[test]
    fn a_track_spans_every_lane_and_plays_one() {
        let mut track = Track::new(NodeId(1), NodeId(10));
        track
            .take_lanes
            .push(TakeLane::new(NodeId(11)).named("take 2"));
        track
            .active_take_lane_mut()
            .unwrap()
            .place(region(100, 0.0, 4.0));
        track.take_lanes[1].place(region(200, 0.0, 16.0));
        assert_eq!(track.active_take_lane().unwrap().id, NodeId(10));
        assert_eq!(track.active_take_lane().unwrap().end(), Second(4.0));
        // An alternate take is still part of the multitrack.
        assert_eq!(track.end(), Second(16.0));
    }

    #[test]
    fn an_active_lane_that_is_not_there_answers_nothing() {
        let mut track = Track::new(NodeId(1), NodeId(10));
        track.active = 7;
        assert!(track.active_take_lane().is_none());
    }

    #[test]
    fn a_region_round_trips_and_writes_only_what_was_said() {
        let r = region(1, 4.0, 2.0).named("verse");
        let json = serde_json::to_string(&r).unwrap();
        // Defaults stay out of the file: no layer, no fades, no mute, no
        // playrate, no args.
        assert!(!json.contains("layer"), "{json}");
        assert!(!json.contains("playrate"), "{json}");
        assert!(!json.contains("muted"), "{json}");
        assert_eq!(serde_json::from_str::<Region>(&json).unwrap(), r);
    }

    /// **What the multitrack once held and does not is a fill it does not
    /// know.** A composite and a window onto a node of the general document
    /// were `clausters.form`'s tree inside this one; a multitrack that wrote
    /// either still reads, the region keeps its place and its length, and it
    /// is written back as it came -- but it is not a window, so nothing draws
    /// samples from it or plays it.
    #[test]
    fn a_composite_and_a_window_onto_a_node_are_fills_it_does_not_know() {
        for content in [
            serde_json::json!({"fill": "composite",
                               "node": {"id": 50, "kind": "aggregate", "grouping": "concrete"}}),
            serde_json::json!({"fill": "window",
                               "window": {"source": {"node": 7}, "start": 0.0, "duration": 2.0}}),
        ] {
            let written = serde_json::json!({
                "id": 1, "position": 0.0, "length": 8.0, "content": content,
            });
            let region: Region = serde_json::from_value(written.clone()).unwrap();
            assert!(
                matches!(region.content, Content::Unknown(_)),
                "not a window: {:?}",
                region.content
            );
            assert_eq!(region.content.source(), None);
            assert_eq!(region.length, Second(8.0));
            assert_eq!(serde_json::to_value(&region).unwrap(), written);
        }
    }

    #[test]
    fn a_field_a_newer_writer_added_survives_a_load_and_a_save() {
        // The acceptance this milestone owes: a multitrack written by a build that
        // knows more than this one must come back out with what it came in
        // with. Serde drops unknown fields by default, which for a format with
        // two writers in two languages is how a multitrack gets lost.
        let json = r#"{"id":1,"position":0.0,"length":4.0,
                       "content":{"fill":"window",
                                  "window":{"source":{"source":7,"lifetime":"session"},
                                            "start":0.0,"duration":2.0}},
                       "warp":{"mode":"beats","markers":[1,2,3]}}"#;
        let region: Region = serde_json::from_str(json).unwrap();
        assert!(region.extra.contains_key("warp"));
        let back = serde_json::to_value(&region).unwrap();
        assert_eq!(back["warp"]["mode"], "beats");
        assert_eq!(back["warp"]["markers"][2], 3);
    }

    #[test]
    fn a_fill_this_build_does_not_know_is_carried_whole() {
        let json = r#"{"fill":"video","clip":"take1.mov","offset":0}"#;
        let content: Content = serde_json::from_str(json).unwrap();
        assert!(matches!(content, Content::Unknown(_)));
        let back = serde_json::to_value(&content).unwrap();
        assert_eq!(back["clip"], "take1.mov");
    }

    // ---- the timeline the tracks are placed on ----

    #[test]
    fn the_map_answers_the_entry_in_force_and_nothing_before_the_first() {
        let mut a = Multitrack::new();
        a.set_tempo(Tempo::at(Beat(8.0), 1.5));
        a.set_tempo(Tempo::at(Beat(0.0), 2.0));
        a.set_tempo(Tempo::at(Beat(16.0), 1.0).ramping());
        let at: Vec<_> = a.tempo.iter().map(|t| t.at).collect();
        assert_eq!(at, vec![Beat(0.0), Beat(8.0), Beat(16.0)]);
        assert_eq!(a.tempo_at(Beat(0.0)).unwrap().tempo, 2.0);
        assert_eq!(a.tempo_at(Beat(7.9)).unwrap().tempo, 2.0);
        assert_eq!(a.tempo_at(Beat(8.0)).unwrap().tempo, 1.5);
        assert!(a.tempo_at(Beat(20.0)).unwrap().ramp);
    }

    #[test]
    fn a_multitrack_that_never_said_a_tempo_says_nothing() {
        // No 120 invented here: naming a default would be this crate deciding
        // a musical question it has no business in.
        assert!(Multitrack::new().tempo_at(Beat(0.0)).is_none());
        assert!(Multitrack::new().meter_at(Beat(0.0)).is_none());
    }

    #[test]
    fn two_tempos_at_one_beat_is_a_state_the_map_cannot_hold() {
        let mut a = Multitrack::new();
        a.set_tempo(Tempo::at(Beat(4.0), 2.0));
        a.set_tempo(Tempo::at(Beat(4.0), 1.5));
        assert_eq!(a.tempo.len(), 1);
        assert_eq!(a.tempo_at(Beat(4.0)).unwrap().tempo, 1.5);
    }

    #[test]
    fn a_meter_re_bars_and_a_marker_may_share_an_instant_with_another() {
        let mut a = Multitrack::new();
        a.set_meter(Meter::at(Beat(0.0), 4, 4));
        a.set_meter(Meter::at(Beat(16.0), 7, 8));
        assert_eq!(a.meter_at(Beat(20.0)).unwrap().beats, 7);
        a.add_marker(Marker::new(NodeId(1), Second(16.0)).named("B"));
        a.add_marker(Marker::new(NodeId(2), Second(16.0)).named("chorus"));
        a.add_marker(Marker::new(NodeId(3), Second(0.0)).named("A"));
        let names: Vec<_> = a.markers.iter().map(|m| m.name.clone().unwrap()).collect();
        assert_eq!(names, vec!["A", "B", "chorus"]);
    }

    #[test]
    fn a_span_that_meets_the_next_one_covers_no_frame_twice() {
        let first = Span::new(Second(0.0), Second(8.0));
        let then = Span::new(Second(8.0), Second(16.0));
        assert_eq!(first.length(), Second(8.0));
        assert_eq!(first.end, then.start);
        assert!(Span::new(Second(4.0), Second(4.0)).is_empty());
    }

    #[test]
    fn an_arrangement_round_trips_and_spans_every_track() {
        let mut a = Multitrack::new();
        a.set_tempo(Tempo::at(Beat(0.0), 1.6));
        a.set_meter(Meter::at(Beat(0.0), 3, 4));
        a.loop_span = Some(Span::new(Second(0.0), Second(12.0)));
        let mut one = Track::new(NodeId(1), NodeId(10)).named("drums");
        one.active_take_lane_mut()
            .unwrap()
            .place(region(100, 0.0, 4.0));
        let mut two = Track::new(NodeId(2), NodeId(20)).named("bass");
        two.active_take_lane_mut()
            .unwrap()
            .place(region(200, 8.0, 24.0));
        a.tracks.push(one);
        a.tracks.push(two);
        assert_eq!(a.end(), Second(32.0));
        assert_eq!(a.track(NodeId(2)).unwrap().name.as_deref(), Some("bass"));
        let json = serde_json::to_string(&a).unwrap();
        assert!(!json.contains("punch"), "an unset span stays out: {json}");
        assert_eq!(serde_json::from_str::<Multitrack>(&json).unwrap(), a);
    }

    #[test]
    fn an_empty_arrangement_writes_an_empty_object() {
        // Nothing derived, nothing defaulted, nothing invented: a multitrack with
        // nothing in it says nothing rather than saying zero of everything.
        assert_eq!(serde_json::to_string(&Multitrack::new()).unwrap(), "{}");
    }

    #[test]
    fn a_timeline_field_a_newer_writer_added_survives() {
        let json = r#"{"tempo":[{"at":0.0,"tempo":2.0,"swing":0.62}],
                       "groove":{"name":"mpc60"}}"#;
        let a: Multitrack = serde_json::from_str(json).unwrap();
        assert!(a.extra.contains_key("groove"));
        assert!(a.tempo[0].extra.contains_key("swing"));
        let back = serde_json::to_value(&a).unwrap();
        assert_eq!(back["groove"]["name"], "mpc60");
        assert_eq!(back["tempo"][0]["swing"], 0.62);
    }

    /// **A region's edge is the multitrack's default unless it says
    /// otherwise**: a region that states nothing fades in and out over the
    /// default, one that states 0 has a butt edge, one that states a length
    /// has it, and no fade is longer than its region.
    #[test]
    fn a_regions_fades_are_its_own_or_the_default() {
        let defaults = Defaults::default();
        let mut r = region(1, 0.0, 1.0);
        assert_eq!(r.fades(&defaults), (DEFAULT_FADE, DEFAULT_FADE));
        r.fade_in = Some(Fade::of(Second(0.0)));
        r.fade_out = Some(Fade::of(Second(0.25)));
        assert_eq!(r.fades(&defaults), (0.0, 0.25));
        r.fade_out = Some(Fade::of(Second(3.0)));
        assert_eq!(r.fades(&defaults).1, 1.0, "at most the region");

        // A multitrack with no default: the regions that state nothing meet the
        // silence beside them as a step, which is now what was asked for.
        let none = Defaults {
            fade: None,
            ..Defaults::default()
        };
        assert_eq!(region(2, 0.0, 1.0).fades(&none), (0.0, 0.0));
    }

    /// The default is not written while it is the default, and a multitrack that
    /// turned it off writes `null` and reads it back off -- not as the
    /// default it would get from a file that names nothing.
    #[test]
    fn the_defaults_round_trip_and_stay_out_of_a_file_that_keeps_them() {
        let plain = Multitrack::default();
        let written = serde_json::to_value(&plain).unwrap();
        assert!(written.get("defaults").is_none(), "{written}");
        let read: Multitrack = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(read.defaults, Defaults::default());

        let mut off = Multitrack::default();
        off.defaults.fade = None;
        let written = serde_json::to_value(&off).unwrap();
        assert_eq!(written["defaults"]["fade"], serde_json::Value::Null);
        let back: Multitrack = serde_json::from_value(written).unwrap();
        assert_eq!(back.defaults.fade, None);
    }

    /// **The real-time stretch is the vocoder unless a file says grains**,
    /// and a file that keeps the vocoder does not write it.
    #[test]
    fn the_real_time_stretch_is_written_only_when_it_is_the_grains() {
        let plain = Multitrack::default();
        assert_eq!(plain.defaults.real_time_stretch, RealTimeStretch::Vocoder);
        let mut grains = Multitrack::default();
        grains.defaults.real_time_stretch = RealTimeStretch::Wsola;
        let written = serde_json::to_value(&grains).unwrap();
        assert_eq!(written["defaults"]["real_time_stretch"], "wsola");
        let back: Multitrack = serde_json::from_value(written).unwrap();
        assert_eq!(back.defaults.real_time_stretch, RealTimeStretch::Wsola);
    }

    /// Every neighbour counts: what an edit that touched them all asks.
    fn all(_: NodeId) -> bool {
        true
    }

    /// The fades [`TakeLane::crossfaded`] gives the region at `i`, with
    /// the lane left as it is.
    fn crossed(lane: &TakeLane, i: usize, defaults: &Defaults) -> (Option<Fade>, Option<Fade>) {
        lane.crossfaded(&lane.regions[i], defaults, &all)
    }

    fn length(fade: &Option<Fade>) -> Option<f64> {
        fade.as_ref().map(|f| f.length.get())
    }

    /// **Two regions that overlap crossfade over the overlap**: the earlier
    /// one's fade out and the later one's fade in both cover it, written as
    /// the crossfade's own, and the longer the overlap the longer the
    /// crossfade.
    #[test]
    fn an_overlap_is_a_crossfade_as_long_as_the_overlap() {
        let defaults = Defaults::default();
        let mut lane = TakeLane::new(NodeId(9));
        lane.regions = vec![region(1, 0.0, 4.0), region(2, 3.0, 4.0)];
        let (a_in, a_out) = crossed(&lane, 0, &defaults);
        let (b_in, _) = crossed(&lane, 1, &defaults);
        assert_eq!(length(&a_out), Some(1.0), "a fades out over the overlap");
        assert_eq!(length(&b_in), Some(1.0), "b fades in over it");
        assert_eq!(a_in, None, "a's start is its own");
        let b_in = b_in.unwrap();
        assert!(b_in.crossfade, "written as the crossfade's");
        assert_eq!(
            b_in.shape,
            clausters_core::math::envshape::SHAPE_WELCH,
            "equal power, so the two cross at constant power"
        );

        // Overlap more, and the crossfade is longer.
        lane.regions[1].position = Second(2.0);
        assert_eq!(length(&crossed(&lane, 0, &defaults).1), Some(2.0));
        assert_eq!(length(&crossed(&lane, 1, &defaults).0), Some(2.0));
    }

    /// **What the crossfade wrote follows the overlap, and goes with it**: a
    /// region whose fade the crossfade wrote gets a longer or a shorter one as
    /// the overlap changes, and its own edge back once nothing overlaps it.
    #[test]
    fn a_crossfade_follows_its_overlap_and_goes_with_it() {
        let defaults = Defaults::default();
        let mut lane = TakeLane::new(NodeId(9));
        lane.regions = vec![region(1, 0.0, 4.0), region(2, 3.0, 4.0)];
        let (_, out) = crossed(&lane, 0, &defaults);
        lane.regions[0].fade_out = out;
        lane.regions[1].position = Second(3.5);
        assert_eq!(
            length(&crossed(&lane, 0, &defaults).1),
            Some(0.5),
            "shorter"
        );
        lane.regions[1].position = Second(6.0);
        assert_eq!(crossed(&lane, 0, &defaults).1, None, "its own edge back");
    }

    /// **The edge cases**: a region inside another crosses nowhere and nor
    /// does the one around it; a mute is no part of where a region is; a fade a
    /// region states is kept, longer or shorter; an overlap nobody touched is
    /// left alone; and the fades as they are is what a lane sounds.
    #[test]
    fn the_edge_cases_of_an_overlap() {
        let defaults = Defaults::default();
        let mut lane = TakeLane::new(NodeId(9));
        lane.regions = vec![region(1, 0.0, 10.0), region(2, 2.0, 3.0)];
        assert_eq!(crossed(&lane, 0, &defaults), (None, None), "around");
        assert_eq!(crossed(&lane, 1, &defaults), (None, None), "inside");

        let mut lane = TakeLane::new(NodeId(9));
        lane.regions = vec![region(1, 0.0, 4.0), region(2, 3.0, 4.0)];
        lane.regions[1].muted = true;
        assert_eq!(length(&crossed(&lane, 0, &defaults).1), Some(1.0), "muted");

        lane.regions[1].muted = false;
        assert_eq!(
            lane.crossfaded(&lane.regions[0], &defaults, &|_| false).1,
            None,
            "an overlap no edit touched: left as it is"
        );
        for stated in [1.5, 0.25] {
            lane.regions[0].fade_out = Some(Fade::of(Second(stated)));
            assert_eq!(
                length(&crossed(&lane, 0, &defaults).1),
                Some(stated),
                "a fade a hand left: kept"
            );
        }
        assert_eq!(
            length(&crossed(&lane, 1, &defaults).0),
            Some(1.0),
            "while the other side, on the default, still covers the overlap"
        );
        assert_eq!(
            lane.edges(&lane.regions[1], &defaults),
            lane.regions[1].edges(&defaults),
            "what sounds is the fades as they are"
        );
    }

    /// **A crossfade needs both of its regions heard**: beside a muted one the
    /// other has the default edge, with the crossfade kept for when it sounds
    /// again, and a mute curve that says when it sounds is not a mute.
    #[test]
    fn a_crossfade_with_a_muted_region_is_not_heard() {
        let defaults = Defaults::default();
        let mut lane = TakeLane::new(NodeId(9));
        lane.regions = vec![region(1, 0.0, 4.0), region(2, 3.0, 4.0)];
        for i in 0..2 {
            let (fade_in, fade_out) = crossed(&lane, i, &defaults);
            lane.regions[i].fade_in = fade_in;
            lane.regions[i].fade_out = fade_out;
        }
        let edges = |lane: &TakeLane, i: usize| {
            let (a, b) = lane.edges(&lane.regions[i], &defaults);
            (a.length, b.length)
        };
        let (heard, written) = (edges(&lane, 0), lane.regions.clone());
        assert_eq!(heard.1, 1.0);
        lane.regions[1].muted = true;
        assert_eq!(edges(&lane, 0).1, DEFAULT_FADE, "nobody to fade into");
        assert_eq!(edges(&lane, 1).0, 1.0, "the muted one as it is");
        // an edit of the track meanwhile leaves the crossfade written
        lane.follow_overlaps(&defaults);
        lane.regions[1].muted = false;
        assert_eq!(lane.regions, written);
        assert_eq!(edges(&lane, 0), heard);
    }

    /// **The automatic crossfade can be turned off**, and the file says so --
    /// while on, the default, it writes nothing.
    #[test]
    fn the_automatic_crossfade_can_be_turned_off() {
        let mut multitrack = Multitrack::default();
        multitrack.defaults.crossfade = false;
        let written = serde_json::to_value(&multitrack).unwrap();
        assert_eq!(written["defaults"]["crossfade"], false);
        let back: Multitrack = serde_json::from_value(written).unwrap();
        assert!(!back.defaults.crossfade);
        let plain = serde_json::to_value(Multitrack::default()).unwrap();
        assert!(plain.get("defaults").is_none(), "on writes nothing");
    }
}
