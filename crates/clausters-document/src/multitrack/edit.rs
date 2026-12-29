//! What a multitrack editor **does**, written down -- and the one place that
//! does it.
//!
//! [`crate::intent`] is the same discipline over the general tree, and this is
//! that discipline over [`Multitrack`]: an edit states the value it results
//! in, nothing else applies one, and what comes back is the **effective** edit
//! rather than a bare success. The rules are unchanged; only the vocabulary is
//! wider, because a DAW's gestures are wider than *place a node in an
//! aggregate*.
//!
//! # Absolute, here, means the address as well as the value
//!
//! A region belongs to a take lane and a take lane to a track, so *where a region is* is
//! three coordinates and not one. [`MultitrackIntent::PlaceRegion`] states all
//! of them together, which is why **moving a region to another track is one
//! edit and not a remove plus an add** -- one intent, one entry in a log, one
//! undo. A vocabulary that spelled it as two would have a state between them
//! where the region is nowhere, and every reader that redrew in between would
//! see it.
//!
//! # Two verbs the crate cannot compute, and what it asks for instead
//!
//! Splitting and joining a region are the only edits here that change *how many
//! regions there are*, and they are also the only two this crate cannot work
//! out on its own. The split point is on the multitrack's axis and a window
//! into a source is on the content's -- a recording's seconds read at a
//! playrate, a node's own beats -- and [`crate::timebase`] converts between the
//! two **never**: that is its whole premise, and it is not suspended because it
//! would be convenient here. So the caller, who knows how its content is read,
//! states the halves' content and the crate does the rest.
//!
//! Both also invert as [`MultitrackIntent::SetTakeLane`] -- the take lane's previous
//! contents, whole. Nothing smaller describes putting back a region that was
//! made out of two, and computing it back would be the same conversion refused
//! one paragraph ago.
//!
//! # What is *not* here
//!
//! No transport, no playback, no selection: what the multitrack holds is where the
//! loop is, never whether looping is on. And no verb reads a fade's shape, a
//! curve's interpolation or an automation's target -- those travel opaquely for
//! the reason [`crate::points`] states, and an undo that straightened a curve
//! would be losing the client's data rather than declining to read it.

use serde::{Deserialize, Serialize};

use super::{Content, Defaults, Fade, Marker, Meter, Multitrack, Region, Span, Tempo, Track};
use crate::file::Source;
use crate::history::{Applied, Editable};
use crate::intent::{Against, Outcome, Rules};
use crate::timebase::Second;
use crate::{NodeId, Opaque, Point, SourceId};

/// The domain name the multitrack's structure is registered under. See
/// [`crate::domain`].
pub const MULTITRACK: &str = "multitrack";

/// Which of the multitrack's two spans an edit names. See
/// [`MultitrackIntent::SetRange`].
///
/// Not `Range`, which this crate already spends on a span of frames
/// ([`crate::Range`]), and not `Span`, which is the timeline's own
/// ([`Span`]): what this names is *which* of the two the multitrack holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpanKind {
    /// Where the loop is.
    Loop,
    /// Where recording punches in and out.
    Punch,
}

/// **A source an edit makes**, and everything a client needs to have it: the
/// id the document will name it by, and the entry a multitrack's source table
/// would hold for it.
///
/// One shape for the two arrivals. A join minting a source has to tell a
/// client that is **already open** -- the source table is the multitrack's, not
/// the multitrack's, so nothing about it is in the document the edit writes -- and it
/// has to say the same thing to a client that opens the saved file later. So
/// the statement is the format's own [`Source`], carried on the intent, rather
/// than a second vocabulary for the same fact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MintedSource {
    /// What the document calls it.
    pub id: SourceId,
    /// What it is, in the terms a multitrack table holds.
    #[serde(flatten)]
    pub source: Source,
}

/// An edit to the multitrack, in the owner's terms and stating the value it results
/// in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "lowercase")]
pub enum MultitrackIntent {
    /// What the multitrack's tracks are now, whole.
    ///
    /// Adding a track, removing one and reordering them are one verb, because
    /// all three state the same thing: *the tracks are now these, in this
    /// order*. Whole rather than three verbs for the reason
    /// [`crate::Intent::SetMembers`] is whole -- a patch is a delta by another
    /// name -- and it costs what that one costs: the inverse a log holds is a
    /// copy of the tracks.
    SetTracks {
        /// The tracks, in the order they are shown.
        tracks: Vec<Track>,
    },
    /// Which of a track's take lanes plays.
    ///
    /// Comping's one verb. It names the take lane rather than its index, so a
    /// choice survives the take lanes being reordered underneath it.
    SetActiveTakeLane {
        /// The track.
        track: NodeId,
        /// The take lane that now plays.
        take_lane: NodeId,
    },
    /// What a take lane holds now, whole.
    ///
    /// The take lane's [`SetMembers`](crate::Intent::SetMembers): where a region is
    /// added, removed or pasted, and where a split and a join invert to. The
    /// regions keep their ids, so what survived an edit is still the same
    /// region to a log and to a view, and they are kept in position order
    /// whatever order they arrive in.
    SetTakeLane {
        /// The take lane being rewritten.
        take_lane: NodeId,
        /// Its regions.
        regions: Vec<Region>,
    },
    /// Where a region now sits: which track, which take lane, which instant,
    /// which layer.
    ///
    /// **One edit, whatever moved.** A drag within a take lane, a drag to
    /// another take lane of the same track and a drag to another track are the same verb
    /// with different fields, so all three undo in one step. It never changes
    /// what the region reads -- that is [`MultitrackIntent::TrimRegion`] -- so a
    /// move cannot silently retime the material.
    PlaceRegion {
        /// The region being placed.
        region: NodeId,
        /// The track it now belongs to.
        track: NodeId,
        /// The take lane of that track it now sits on.
        take_lane: NodeId,
        /// Where it now starts.
        position: Second,
        /// Which of the overlapping regions is on top. See
        /// [`Region::layer`].
        #[serde(default)]
        layer: u32,
    },
    /// How much of a region shows, and from where.
    ///
    /// The other half of a region's geometry: a right-hand trim moves the
    /// length, a left-hand one moves the position and the length **and** the
    /// window into the source, which is why the resulting content is a field
    /// here. `None` leaves the content exactly as it is, which is what a
    /// right-hand trim wants, and a region whose fill is not a window.
    TrimRegion {
        /// The region being trimmed.
        region: NodeId,
        /// Where it now starts.
        position: Second,
        /// How long it now is.
        length: Second,
        /// What it now reads, when the trim moved the window.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<Content>,
    },
    /// One region becomes two, at an instant, with the two identities named.
    ///
    /// Naming the resulting ids is what keeps this absolute: applying it twice
    /// leaves the same multitrack, because the second time the halves are already
    /// there. The two contents are the caller's to state -- see the module
    /// docs -- and `None` leaves a half reading exactly what the region read.
    SplitRegion {
        /// The region being split. Gone when this applies.
        region: NodeId,
        /// Where it is cut, on the timeline.
        at: Second,
        /// The identity of the half before the cut.
        left: NodeId,
        /// The identity of the half after it.
        right: NodeId,
        /// What the left half reads, when the caller knows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left_content: Option<Content>,
        /// What the right half reads, when the caller knows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        right_content: Option<Content>,
    },
    /// Several regions of one take lane become one, with the identity named.
    ///
    /// The join spans from the first region's position to the last one's end,
    /// keeps the first's fade in and the last's fade out, and reads what
    /// `content` says, forwards, or else what the first one read, as it read
    /// it. Each region's curves
    /// go on in it, the one before's last value held until the next's first
    /// point (`nodes::join_points`).
    JoinRegions {
        /// The regions being joined, all on one take lane. Gone when this applies.
        regions: Vec<NodeId>,
        /// The identity of the one that replaces them.
        into: NodeId,
        /// What it reads, when the caller knows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<Content>,
        /// **The source this join makes**, when the fragments do not read on
        /// from each other and so cannot be one window onto anything that
        /// already exists.
        ///
        /// A region is a window onto one source, so fragments in an order
        /// their source does not have have no region that describes them --
        /// what is missing is the source, and this is it: spans of whatever
        /// the fragments read, in the order they are shown
        /// ([`crate::file::Location::Segments`]).
        ///
        /// It rides on the intent because a source table is the **multitrack's**
        /// and a multitrack is not: the edit happens while the thing is open, so
        /// the sentence has to reach a client the same way a split's minted
        /// name does -- by being told, not by being derived. A client applying
        /// this learns *there is a source N made of these spans*, builds it,
        /// and writes it into its table; a client that opens the saved multitrack
        /// reads the same statement out of the file.
        ///
        /// An undo leaves it unreferenced rather than dropping it, because a
        /// **redo replays this same intent** and names the same id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<MintedSource>,
    },
    /// A region's fades, both stated.
    ///
    /// A **crossfade** is this on two overlapping regions, in one transaction:
    /// the model has no third object for it, because a crossfade is what two
    /// fades over an overlap already are, and an object for it would be a
    /// second place for the same two numbers to live.
    FadeRegion {
        /// The region.
        region: NodeId,
        /// Its fade in, or `None` for none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_in: Option<Fade>,
        /// Its fade out, or `None` for none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_out: Option<Fade>,
    },
    /// **Parameters, each set to a value**: a fader, a send's level, a
    /// region's pan, a control of an effect, by name ([`super::parameters`]).
    ///
    /// Several at once because what a hand moves may be several: a member of
    /// a mix link moved moves the others in the same edit, and what is
    /// recorded names them all, so one undo puts each back where it was.
    SetParameters {
        /// Each parameter's value; `None` for an effect's control at its
        /// def's default.
        values: super::parameters::Values,
    },
    /// What an automation curve holds now, whole.
    ///
    /// [`PointsIntent::SetPoints`](crate::PointsIntent::SetPoints) addressed to
    /// a curve that lives in the multitrack. The same verb rather than a second
    /// spelling of it: a curve edited in a window and a curve edited in a row
    /// are the same edit, and the only thing this adds is which curve.
    SetAutomation {
        /// The curve.
        automation: NodeId,
        /// Its points, in order.
        points: Vec<Point<Second>>,
    },
    /// Whether an automation curve is shown -- a track's row or a region's
    /// layer, one curve at a time.
    ///
    /// **The view's, and recorded**, as the curve's `visible` is: which curves
    /// a person had open is part of reopening the multitrack as they left it,
    /// so showing one is an edit that an undo puts back. A track's own toggle
    /// shows or hides every curve of the track at once and rides
    /// [`Self::SetTracks`]; this is the one curve a menu names.
    ShowAutomation {
        /// The curve.
        automation: NodeId,
        /// Whether it is shown.
        visible: bool,
    },
    /// What is written about a track is this text, or nothing.
    ///
    /// A verb of its own and not [`Self::SetTracks`], which reaches all that
    /// sounds: it is typed, a character at a time, while the multitrack plays.
    SetComment {
        /// The track.
        track: NodeId,
        /// The text; `None`, or an empty one, for none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        comment: Option<String>,
    },
    /// A marker is at this instant with this name and this colour: placed
    /// if it was not there, moved, renamed or recoloured if it was.
    SetMarker {
        /// Its identity.
        marker: NodeId,
        /// Where it now is.
        at: Second,
        /// What it is now called.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The colour it is now drawn in, as `#rrggbb`; none for the one its
        /// place gives it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    /// A marker is gone.
    ///
    /// The one verb here that states an absence, because a marker is the one
    /// thing in the multitrack with no list to be stated whole against: the markers
    /// are the multitrack's and a `SetMarkers` would make every rename carry all of
    /// them.
    RemoveMarker {
        /// Its identity.
        marker: NodeId,
    },
    /// Where the loop or the punch span now is, or `None` for unset.
    SetRange {
        /// Which span.
        range: SpanKind,
        /// Where it now is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<Span>,
    },
    /// What the tempo map is now, whole.
    ///
    /// The map is the multitrack's, so an edit to it is the multitrack's, and stating it
    /// whole is what makes adding, moving and removing an entry one verb. It is
    /// small -- a map has tempo changes, not a tempo per beat -- which is why
    /// this one is whole where a take lane's regions get a verb of their own.
    SetTempoMap {
        /// The entries; kept in position order.
        tempo: Vec<Tempo>,
    },
    /// What the meter map is now, whole. See
    /// [`MultitrackIntent::SetTempoMap`].
    SetMeterMap {
        /// The entries; kept in position order.
        meter: Vec<Meter>,
    },
    /// What the multitrack's defaults are now, whole -- the fade a region
    /// that states none takes, and whether overlaps crossfade by themselves.
    /// Small, and stated whole for the reason the tempo map is.
    SetDefaults {
        /// The defaults.
        defaults: Defaults,
    },
    /// **What a chain of effects holds now, whole**: a track's, a region's
    /// or the master's, in the order they process it.
    ///
    /// Inserting, removing, moving, bypassing and setting a control are this
    /// one verb, as a take lane's regions are [`Self::SetTakeLane`]: each
    /// states the chain it leaves, so its inverse is the chain it found. A
    /// copy to another holder is this on the holder copied to.
    SetEffects {
        /// The track, the region or the master.
        owner: super::ChainOwner,
        /// Its effects, in order.
        effects: Vec<super::Effect>,
    },
    /// **The session's buses, whole** ([`super::routing::Bus`]): adding,
    /// naming, widening and removing one are this verb. A bus a track still
    /// names when it goes is its parent to that track's output and no
    /// destination to its sends, until an undo brings it back.
    SetBuses {
        /// Every bus, in order.
        buses: Vec<super::Bus>,
    },
    /// **How wide the master is**, in channels ([`super::Multitrack::channels`]):
    /// what every track's output is mixed into, and what a render of the
    /// multitrack writes. One to `clausters_core::graphs::mixer::MAX_TRACK_CHANNELS`.
    SetChannels {
        /// The width.
        channels: usize,
    },
    /// **The master, whole**: its fader, its balance, its curves and its
    /// effects.
    SetMaster {
        /// The master.
        master: super::Master,
    },
    /// **The link sets, whole** ([`super::links::LinkSet`]): making a link,
    /// a VCA or a quick link stored, changing what it shares and removing
    /// it are this verb.
    SetLinks {
        /// Every link set, in order.
        links: Vec<super::LinkSet>,
    },
    /// **The sections and the chain, whole** ([`super::sections`]): a
    /// section added, renamed, moved or removed, and the chain reordered,
    /// are this verb.
    SetSections {
        /// Every section, in position order.
        sections: Vec<super::sections::Section>,
        /// The chain: sections by id, in the order they play.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chain: Vec<NodeId>,
    },
    /// **The mix snapshots, whole** ([`super::snapshots`]): taking one,
    /// renaming one and removing one are this verb. Recalling one is the
    /// tracks and the master stated.
    SetSnapshots {
        /// Every snapshot, in order.
        snapshots: Vec<super::snapshots::Snapshot>,
    },
}

impl MultitrackIntent {
    /// The kind of edit this is, as the coalesce key spells it.
    fn kind(&self) -> &'static str {
        match self {
            Self::SetTracks { .. } => "settracks",
            Self::SetActiveTakeLane { .. } => "setactivetakelane",
            Self::SetTakeLane { .. } => "settakelane",
            Self::PlaceRegion { .. } => "placeregion",
            Self::TrimRegion { .. } => "trimregion",
            Self::SplitRegion { .. } => "splitregion",
            Self::JoinRegions { .. } => "joinregions",
            Self::FadeRegion { .. } => "faderegion",
            Self::SetParameters { .. } => "setparameters",
            Self::SetAutomation { .. } => "setautomation",
            Self::ShowAutomation { .. } => "showautomation",
            Self::SetComment { .. } => "setcomment",
            Self::SetMarker { .. } => "setmarker",
            Self::RemoveMarker { .. } => "removemarker",
            Self::SetRange { .. } => "setrange",
            Self::SetTempoMap { .. } => "settempomap",
            Self::SetDefaults { .. } => "setdefaults",
            Self::SetMeterMap { .. } => "setmetermap",
            Self::SetEffects { .. } => "seteffects",
            Self::SetBuses { .. } => "setbuses",
            Self::SetLinks { .. } => "setlinks",
            Self::SetSections { .. } => "setsections",
            Self::SetSnapshots { .. } => "setsnapshots",
            Self::SetMaster { .. } => "setmaster",
            Self::SetChannels { .. } => "setchannels",
        }
    }

    /// What this edit addresses, when it addresses one thing by name.
    ///
    /// `None` for the edits that name the multitrack itself -- the tracks, the two
    /// maps, a range -- which is also what keeps them from coalescing with each
    /// other by accident.
    pub fn subject(&self) -> Option<NodeId> {
        match self {
            Self::SetActiveTakeLane { track, .. } | Self::SetComment { track, .. } => Some(*track),
            Self::SetTakeLane {
                take_lane: lane, ..
            } => Some(*lane),
            Self::PlaceRegion { region, .. }
            | Self::TrimRegion { region, .. }
            | Self::SplitRegion { region, .. }
            | Self::FadeRegion { region, .. } => Some(*region),
            Self::JoinRegions { into, .. } => Some(*into),
            Self::SetAutomation { automation, .. } | Self::ShowAutomation { automation, .. } => {
                Some(*automation)
            }
            Self::SetMarker { marker, .. } | Self::RemoveMarker { marker } => Some(*marker),
            Self::SetEffects { owner, .. } => owner.id(),
            Self::SetTracks { .. }
            | Self::SetParameters { .. }
            | Self::SetRange { .. }
            | Self::SetBuses { .. }
            | Self::SetLinks { .. }
            | Self::SetSections { .. }
            | Self::SetSnapshots { .. }
            | Self::SetChannels { .. }
            | Self::SetMaster { .. } => None,
            Self::SetTempoMap { .. } | Self::SetMeterMap { .. } | Self::SetDefaults { .. } => None,
        }
    }

    /// **The sources this edit makes something read**: every source a region
    /// it states windows, every source a content it states windows, and the
    /// one a join mints -- in the order the edit names them, each once.
    ///
    /// What a history entry over this edit holds: a redo or an undo applies
    /// this intent, and whatever it names has to still be there when it does.
    /// An edit that only moves or reshapes a region names nothing, since what
    /// the region reads does not change.
    pub fn sources(&self) -> Vec<SourceId> {
        let mut out: Vec<SourceId> = Vec::new();
        let mut add = |source: Option<SourceId>| {
            if let Some(source) = source
                && !out.contains(&source)
            {
                out.push(source);
            }
        };
        match self {
            Self::SetTracks { tracks } => tracks
                .iter()
                .flat_map(|t| t.take_lanes.iter())
                .flat_map(|l| l.regions.iter())
                .for_each(|r| add(r.content.source())),
            Self::SetTakeLane { regions, .. } => {
                regions.iter().for_each(|r| add(r.content.source()))
            }
            Self::TrimRegion { content, .. } => add(content.as_ref().and_then(Content::source)),
            Self::SplitRegion {
                left_content,
                right_content,
                ..
            } => {
                add(left_content.as_ref().and_then(Content::source));
                add(right_content.as_ref().and_then(Content::source));
            }
            Self::JoinRegions {
                content, source, ..
            } => {
                add(content.as_ref().and_then(Content::source));
                add(source.as_ref().map(|m| m.id));
            }
            Self::SetActiveTakeLane { .. }
            | Self::PlaceRegion { .. }
            | Self::FadeRegion { .. }
            | Self::SetParameters { .. }
            | Self::SetAutomation { .. }
            | Self::ShowAutomation { .. }
            | Self::SetComment { .. }
            | Self::SetMarker { .. }
            | Self::RemoveMarker { .. }
            | Self::SetRange { .. }
            | Self::SetTempoMap { .. }
            | Self::SetMeterMap { .. }
            | Self::SetDefaults { .. }
            | Self::SetEffects { .. }
            | Self::SetBuses { .. }
            | Self::SetLinks { .. }
            | Self::SetSections { .. }
            | Self::SetSnapshots { .. }
            | Self::SetChannels { .. }
            | Self::SetMaster { .. } => {}
        }
        out
    }
}

/// Apply an edit to a multitrack.
///
/// The only door, and the same shape as [`crate::intent::apply`]: the version
/// moves when the multitrack changed and stays where it is when it did not, a
/// refusal hands back what the multitrack says now, and an edit made against a
/// version the multitrack has left behind is refused as stale rather than applied
/// blind.
///
/// The **generation** half of [`Against`] is not read here, and that is not an
/// omission: no edit in this vocabulary writes samples, so a source being
/// rewritten underneath a region does not make a move of that region wrong.
pub fn apply(
    multitrack: &mut Multitrack,
    intent: &MultitrackIntent,
    against: &Against,
    rules: &Rules,
) -> Outcome<MultitrackIntent> {
    // **What an edit takes along is of the edit** ([`restated`])
    let restated = restated(multitrack, intent);
    let intent = restated.as_ref().unwrap_or(intent);
    if against.is_stated() && against.version != multitrack.version {
        let reason = if against.version < multitrack.version {
            "the multitrack changed since this edit was made"
        } else {
            "this edit was made against a different multitrack"
        };
        if let Some(current) = current(multitrack, intent) {
            return Outcome::superseded(current, reason);
        }
    }
    // **The ids an intent brings are checked before it applies** (see
    // `ids`): one that names something else is refused, never renamed.
    if let Err(reason) = super::ids::check(multitrack, intent) {
        return Outcome::refused(intent.clone(), reason);
    }
    // **And the curves it writes against their ports**: a toggle's curve
    // only steps (`target::check`).
    if let Err(reason) = super::target::check(multitrack, intent) {
        return Outcome::refused(intent.clone(), reason);
    }
    // **And against the regions' locks** (`lock`): an edit that would change
    // what a lock holds is refused, naming the region.
    if let Err(reason) = super::lock::check(multitrack, intent) {
        return Outcome::refused(intent.clone(), reason);
    }
    // **And against where a box plays** (`routing::check_boxes`): a track
    // that plays no regions takes none.
    if let Err(reason) = super::routing::check_boxes(multitrack, intent) {
        return Outcome::refused(intent.clone(), reason);
    }
    let before = multitrack.version;
    let outcome = edit(multitrack, intent, rules);
    if outcome.applied && multitrack.version == before {
        multitrack.version += 1;
    }
    outcome
}

/// **`intent` stated with what it takes along**: the curves of an effect
/// that goes ([`super::effects::restated`]) and what a mix link carries
/// ([`super::links::restated`]). `None` for an edit stated as it is.
fn restated(multitrack: &Multitrack, intent: &MultitrackIntent) -> Option<MultitrackIntent> {
    super::effects::restated(multitrack, intent)
        .or_else(|| super::links::restated(multitrack, intent))
}

fn edit(
    multitrack: &mut Multitrack,
    intent: &MultitrackIntent,
    rules: &Rules,
) -> Outcome<MultitrackIntent> {
    match intent {
        MultitrackIntent::SetTracks { tracks } => set_tracks(multitrack, tracks),
        MultitrackIntent::SetActiveTakeLane {
            track,
            take_lane: lane,
        } => set_active_take_lane(multitrack, *track, *lane),
        MultitrackIntent::SetTakeLane {
            take_lane: lane,
            regions,
        } => set_take_lane(multitrack, *lane, regions),
        MultitrackIntent::PlaceRegion {
            region,
            track,
            take_lane: lane,
            position,
            layer,
        } => place_region(multitrack, *region, *track, *lane, *position, *layer, rules),
        MultitrackIntent::TrimRegion {
            region,
            position,
            length,
            content,
        } => trim_region(
            multitrack,
            *region,
            *position,
            *length,
            content.as_ref(),
            rules,
        ),
        MultitrackIntent::SplitRegion {
            region,
            at,
            left,
            right,
            left_content,
            right_content,
        } => split_region(
            multitrack,
            *region,
            *at,
            *left,
            *right,
            left_content.as_ref(),
            right_content.as_ref(),
            rules,
        ),
        MultitrackIntent::JoinRegions {
            regions,
            into,
            content,
            source,
        } => join_regions(
            multitrack,
            regions,
            *into,
            content.as_ref(),
            source.as_ref(),
        ),
        MultitrackIntent::FadeRegion {
            region,
            fade_in,
            fade_out,
        } => fade_region(multitrack, *region, fade_in.as_ref(), fade_out.as_ref()),
        MultitrackIntent::SetParameters { values } => super::parameters::set(multitrack, values),
        MultitrackIntent::SetAutomation { automation, points } => {
            set_automation(multitrack, *automation, points)
        }
        MultitrackIntent::ShowAutomation {
            automation,
            visible,
        } => show_automation(multitrack, *automation, *visible),
        MultitrackIntent::SetComment { track, comment } => {
            set_comment(multitrack, *track, comment.as_deref())
        }
        MultitrackIntent::SetMarker {
            marker,
            at,
            name,
            color,
        } => set_marker(
            multitrack,
            *marker,
            *at,
            name.as_deref(),
            color.as_deref(),
            rules,
        ),
        MultitrackIntent::RemoveMarker { marker } => remove_marker(multitrack, *marker),
        MultitrackIntent::SetRange { range, span } => set_range(multitrack, *range, *span),
        MultitrackIntent::SetTempoMap { tempo } => set_tempo_map(multitrack, tempo),
        MultitrackIntent::SetDefaults { defaults } => set_defaults(multitrack, defaults),
        MultitrackIntent::SetMeterMap { meter } => set_meter_map(multitrack, meter),
        MultitrackIntent::SetEffects { owner, effects } => set_effects(multitrack, *owner, effects),
        MultitrackIntent::SetBuses { buses } => set_buses(multitrack, buses),
        MultitrackIntent::SetLinks { links } => set_links(multitrack, links),
        MultitrackIntent::SetSections { sections, chain } => {
            set_sections(multitrack, sections, chain)
        }
        MultitrackIntent::SetSnapshots { snapshots } => set_snapshots(multitrack, snapshots),
        MultitrackIntent::SetMaster { master } => set_master(multitrack, master),
        MultitrackIntent::SetChannels { channels } => set_channels(multitrack, *channels),
    }
}

/// The edit describing what the multitrack says **now** about what `intent`
/// addresses -- what a refusal of any kind hands back, and what a log records as
/// the inverse.
///
/// `None` when the multitrack cannot describe it: the region is gone, the take lane is
/// not there. Those have their own refusals, with better reasons than
/// staleness.
pub fn current(multitrack: &Multitrack, intent: &MultitrackIntent) -> Option<MultitrackIntent> {
    match intent {
        MultitrackIntent::SetTracks { .. } => Some(MultitrackIntent::SetTracks {
            tracks: multitrack.tracks.clone(),
        }),
        MultitrackIntent::SetActiveTakeLane { track, .. } => {
            let held = multitrack.track(*track)?;
            Some(MultitrackIntent::SetActiveTakeLane {
                track: *track,
                take_lane: held.active_take_lane()?.id,
            })
        }
        MultitrackIntent::SetTakeLane {
            take_lane: lane, ..
        } => Some(take_lane_state(multitrack, *lane)?),
        MultitrackIntent::PlaceRegion { region, .. } => {
            let (track, lane, held) = multitrack.locate(*region)?;
            Some(MultitrackIntent::PlaceRegion {
                region: *region,
                track: track.id,
                take_lane: lane.id,
                position: held.position,
                layer: held.layer,
            })
        }
        MultitrackIntent::TrimRegion { region, .. } => {
            let (_, _, held) = multitrack.locate(*region)?;
            Some(MultitrackIntent::TrimRegion {
                region: *region,
                position: held.position,
                length: held.length,
                content: Some(held.content.clone()),
            })
        }
        // The two that change how many regions there are invert as the take lane's
        // previous contents. See the module docs: nothing smaller describes it,
        // and reconstructing it would need the conversion this crate refuses.
        MultitrackIntent::SplitRegion { region, .. } => {
            let (_, lane, _) = multitrack.locate(*region)?;
            take_lane_state(multitrack, lane.id)
        }
        MultitrackIntent::JoinRegions { regions, .. } => {
            let (_, lane, _) = multitrack.locate(*regions.first()?)?;
            take_lane_state(multitrack, lane.id)
        }
        MultitrackIntent::SetParameters { values } => Some(MultitrackIntent::SetParameters {
            values: super::parameters::held(multitrack, values)?,
        }),
        MultitrackIntent::FadeRegion { region, .. } => {
            let (_, _, held) = multitrack.locate(*region)?;
            Some(MultitrackIntent::FadeRegion {
                region: *region,
                fade_in: held.fade_in.clone(),
                fade_out: held.fade_out.clone(),
            })
        }
        MultitrackIntent::SetAutomation { automation, .. } => {
            let curve = multitrack.automation(*automation)?;
            Some(MultitrackIntent::SetAutomation {
                automation: *automation,
                points: curve.points.clone(),
            })
        }
        MultitrackIntent::ShowAutomation { automation, .. } => {
            let curve = multitrack.automation(*automation)?;
            Some(MultitrackIntent::ShowAutomation {
                automation: *automation,
                visible: curve.visible,
            })
        }
        MultitrackIntent::SetComment { track, .. } => Some(MultitrackIntent::SetComment {
            track: *track,
            comment: multitrack.track(*track)?.comment.clone(),
        }),
        // A marker that is not there is described by its absence, which is a
        // sentence this vocabulary has. Both verbs invert into the other.
        MultitrackIntent::SetMarker { marker, .. } | MultitrackIntent::RemoveMarker { marker } => {
            Some(match multitrack.markers.iter().find(|m| m.id == *marker) {
                Some(held) => MultitrackIntent::SetMarker {
                    marker: *marker,
                    at: held.at,
                    name: held.name.clone(),
                    color: held.color.clone(),
                },
                None => MultitrackIntent::RemoveMarker { marker: *marker },
            })
        }
        MultitrackIntent::SetRange { range, .. } => Some(MultitrackIntent::SetRange {
            range: *range,
            span: match range {
                SpanKind::Loop => multitrack.loop_span,
                SpanKind::Punch => multitrack.punch,
            },
        }),
        MultitrackIntent::SetTempoMap { .. } => Some(MultitrackIntent::SetTempoMap {
            tempo: multitrack.tempo.clone(),
        }),
        MultitrackIntent::SetMeterMap { .. } => Some(MultitrackIntent::SetMeterMap {
            meter: multitrack.meter.clone(),
        }),
        MultitrackIntent::SetDefaults { .. } => Some(MultitrackIntent::SetDefaults {
            defaults: multitrack.defaults.clone(),
        }),
        MultitrackIntent::SetEffects { owner, .. } => Some(MultitrackIntent::SetEffects {
            owner: *owner,
            effects: multitrack.chain(*owner)?.clone(),
        }),
        MultitrackIntent::SetBuses { .. } => Some(MultitrackIntent::SetBuses {
            buses: multitrack.buses.clone(),
        }),
        MultitrackIntent::SetMaster { .. } => Some(MultitrackIntent::SetMaster {
            master: multitrack.master.clone(),
        }),
        MultitrackIntent::SetChannels { .. } => Some(MultitrackIntent::SetChannels {
            channels: multitrack.channels,
        }),
        MultitrackIntent::SetLinks { .. } => Some(MultitrackIntent::SetLinks {
            links: multitrack.links.clone(),
        }),
        MultitrackIntent::SetSections { .. } => Some(MultitrackIntent::SetSections {
            sections: multitrack.sections.clone(),
            chain: multitrack.chain.clone(),
        }),
        MultitrackIntent::SetSnapshots { .. } => Some(MultitrackIntent::SetSnapshots {
            snapshots: multitrack.snapshots.clone(),
        }),
    }
}

fn take_lane_state(multitrack: &Multitrack, lane: NodeId) -> Option<MultitrackIntent> {
    let (_, held) = multitrack.take_lane(lane)?;
    Some(MultitrackIntent::SetTakeLane {
        take_lane: lane,
        regions: held.regions.clone(),
    })
}

// ---- the verbs ----

/// **The tracks, whole**, with each mix link carried
/// ([`super::links::propagate`]): a member of a mix link moved moves the
/// others in the same edit, and what is recorded is the tracks as they land,
/// without the curves of an effect that went.
fn set_tracks(multitrack: &mut Multitrack, tracks: &[Track]) -> Outcome<MultitrackIntent> {
    let mut tracks = super::links::propagate(multitrack, tracks.to_vec());
    super::effects::drop_tracks_curves_left(multitrack, &mut tracks);
    let tracks = tracks.as_slice();
    let stated = MultitrackIntent::SetTracks {
        tracks: tracks.to_vec(),
    };
    if multitrack.tracks == tracks {
        return Outcome::unchanged(stated);
    }
    multitrack.tracks = tracks.to_vec();
    Outcome::changed(stated)
}

fn set_active_take_lane(
    multitrack: &mut Multitrack,
    track: NodeId,
    lane: NodeId,
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetActiveTakeLane {
        track,
        take_lane: lane,
    };
    let Some(held) = multitrack.track_mut(track) else {
        return Outcome::refused(stated, "no such track");
    };
    let Some(index) = held.take_lanes.iter().position(|l| l.id == lane) else {
        return Outcome::refused(stated, "that take lane is not on that track");
    };
    if held.active == index {
        return Outcome::unchanged(stated);
    }
    held.active = index;
    Outcome::changed(stated)
}

fn set_take_lane(
    multitrack: &mut Multitrack,
    lane: NodeId,
    regions: &[Region],
) -> Outcome<MultitrackIntent> {
    let mut ordered = regions.to_vec();
    ordered.sort_by(|a, b| {
        order(a)
            .partial_cmp(&order(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let stated = MultitrackIntent::SetTakeLane {
        take_lane: lane,
        regions: ordered.clone(),
    };
    let Some(held) = multitrack.take_lane_mut(lane) else {
        return Outcome::refused(
            MultitrackIntent::SetTakeLane {
                take_lane: lane,
                regions: Vec::new(),
            },
            "no such take lane",
        );
    };
    if held.regions == ordered {
        return Outcome::unchanged(stated);
    }
    held.regions = ordered;
    if regions.windows(2).any(|w| order(&w[0]) > order(&w[1])) {
        return Outcome::transformed(stated, "put in position order");
    }
    Outcome::changed(stated)
}

fn order(region: &Region) -> (f64, u32) {
    (region.position.get(), region.layer)
}

#[allow(clippy::too_many_arguments)]
fn place_region(
    multitrack: &mut Multitrack,
    region: NodeId,
    track: NodeId,
    lane: NodeId,
    position: Second,
    layer: u32,
    rules: &Rules,
) -> Outcome<MultitrackIntent> {
    let position = snap(rules, position);
    let stated = MultitrackIntent::PlaceRegion {
        region,
        track,
        take_lane: lane,
        position,
        layer,
    };
    let Some((held_track, held_lane, held)) = multitrack.locate(region) else {
        return Outcome::refused(stated, "no such region");
    };
    if (held_track.id, held_lane.id, held.position, held.layer) == (track, lane, position, layer) {
        return Outcome::unchanged(stated);
    }
    let Some(target) = multitrack.tracks.iter().find(|t| t.id == track) else {
        return Outcome::refused(stated, "no such track");
    };
    if !target.take_lanes.iter().any(|l| l.id == lane) {
        return Outcome::refused(stated, "that take lane is not on that track");
    }
    let mut moved = take_region(multitrack, region).expect("located a moment ago");
    moved.position = position;
    moved.layer = layer;
    multitrack
        .take_lane_mut(lane)
        .expect("checked a moment ago")
        .place(moved);
    if snapped(rules) {
        Outcome::transformed(stated, "snapped to the grid")
    } else {
        Outcome::changed(stated)
    }
}

fn trim_region(
    multitrack: &mut Multitrack,
    region: NodeId,
    position: Second,
    length: Second,
    content: Option<&Content>,
    rules: &Rules,
) -> Outcome<MultitrackIntent> {
    let position = snap(rules, position);
    let length = snap(rules, length);
    let stated = |content: Option<Content>| MultitrackIntent::TrimRegion {
        region,
        position,
        length,
        content,
    };
    if length <= Second::ZERO {
        return Outcome::refused(
            stated(content.cloned()),
            "a region cannot be shorter than nothing",
        );
    }
    let Some(lane) = multitrack
        .tracks
        .iter()
        .flat_map(|t| t.take_lanes.iter())
        .find(|l| l.region(region).is_some())
        .map(|l| l.id)
    else {
        return Outcome::refused(stated(content.cloned()), "no such region");
    };
    let held = multitrack
        .take_lane_mut(lane)
        .and_then(|l| l.regions.iter_mut().find(|r| r.id == region))
        .expect("found a moment ago");
    let moved_content = content.is_some_and(|c| *c != held.content);
    if held.position == position && held.length == length && !moved_content {
        return Outcome::unchanged(stated(Some(held.content.clone())));
    }
    // **A region's curves are kept past its edges** (`super::behaviour`): a
    // trim changes what is shown and never the curve, so a left trim moves the
    // points with the material they were drawn over (they are measured from
    // the region's start, which moved), and the ones behind the edge are
    // hidden, to be shown again when the edge is pulled back.
    let moved = (position - held.position).0;
    held.snap = carried(held.snap, moved, length);
    if moved != 0.0 {
        for curve in &mut held.automation {
            for point in &mut curve.points {
                point.at = Second(point.at.0 - moved);
            }
        }
    }
    held.position = position;
    held.length = length;
    if let Some(content) = content {
        held.content = content.clone();
    }
    let effective = stated(Some(held.content.clone()));
    // The order the take lane keeps is by position, and a left-hand trim moves one.
    reorder(multitrack, lane);
    if snapped(rules) {
        Outcome::transformed(effective, "snapped to the grid")
    } else {
        Outcome::changed(effective)
    }
}

#[allow(clippy::too_many_arguments)]
fn split_region(
    multitrack: &mut Multitrack,
    region: NodeId,
    at: Second,
    left: NodeId,
    right: NodeId,
    left_content: Option<&Content>,
    right_content: Option<&Content>,
    rules: &Rules,
) -> Outcome<MultitrackIntent> {
    let at = snap(rules, at);
    let stated = MultitrackIntent::SplitRegion {
        region,
        at,
        left,
        right,
        left_content: left_content.cloned(),
        right_content: right_content.cloned(),
    };
    let Some((_, lane, held)) = multitrack.locate(region) else {
        // Already split: the halves are there and the region is not, which is
        // what applying this twice looks like. Absolute means this is not an
        // error.
        let done = multitrack.locate(left).is_some() && multitrack.locate(right).is_some();
        return if done {
            Outcome::unchanged(stated)
        } else {
            Outcome::refused(stated, "no such region")
        };
    };
    if at <= held.position || at >= held.end() {
        return Outcome::refused(stated, "the cut is not inside the region");
    }
    let was = lane.clone();
    let source = held.clone();
    // **The second half's curves are curves of their own**: minted past
    // everything, the halves included, so a redo of this same intent over the
    // same multitrack names them the same.
    let next = super::ids::fresh(multitrack).max(left.0.max(right.0) + 1);
    let (mut first, mut second) = halves(&source, at, left, right, next, &multitrack.defaults);
    if let Some(content) = left_content {
        first.content = content.clone();
    }
    if let Some(content) = right_content {
        second.content = content.clone();
    }
    take_region(multitrack, region);
    let held = multitrack
        .take_lane_mut(was.id)
        .expect("located a moment ago");
    held.place(first);
    held.place(second);
    held.keep_stack(&was, &[(left, region), (right, region)]);
    Outcome::changed(stated)
}

/// **A region cut in two at `at`**, inside it: the half before under `left`,
/// the half after under `right`, each reading what the region read (the
/// caller moves the second's window where it knows how). The one cut a
/// split and an area's edge make.
///
/// **A region's curves are cut where it is**, measured from its start, as a
/// note's are: each half keeps its side of each curve, measured from its own
/// start, and neither jumps at the seam. The second half's curves are curves
/// of their own, numbered from `next`, since a clone would leave two curves
/// under each id. **A cut where nothing moved is not heard**: the two edges
/// it makes meet each other, so they are butt edges, stated as a fade of
/// length 0, since an edge that states none takes the multitrack's default
/// -- which is what they take where the cut is inside a fade
/// ([`cut_fades`]).
pub(super) fn halves(
    source: &Region,
    at: Second,
    left: NodeId,
    right: NodeId,
    next: u64,
    defaults: &Defaults,
) -> (Region, Region) {
    let into = (at - source.position).0;
    let cuts: Vec<_> = source
        .automation
        .iter()
        .map(|curve| super::nodes::cut_points(&curve.points, into))
        .collect();
    let mut first = source.clone();
    first.id = left;
    first.length = at - source.position;
    for (curve, (head, _)) in first.automation.iter_mut().zip(&cuts) {
        if !curve.points.is_empty() {
            curve.points.clone_from(head);
        }
    }
    let mut second = source.clone();
    [
        (first.fade_in, first.fade_out),
        (second.fade_in, second.fade_out),
    ] = cut_fades(source, into, defaults);
    second.id = right;
    for ((id, curve), (_, tail)) in (next..).zip(second.automation.iter_mut()).zip(&cuts) {
        curve.id = NodeId(id);
        if !curve.points.is_empty() {
            curve.points.clone_from(tail);
        }
    }
    second.position = at;
    second.length = source.end() - at;
    // the snap point stays over its material, in the half that has it
    first.snap = carried(source.snap, 0.0, first.length);
    second.snap = carried(source.snap, into, second.length);
    (first, second)
}

/// **The fades of the two halves of `source` cut `into` seconds from its
/// start**, each `(in, out)`: what every cut leaves, whichever way it is made.
///
/// Away from its fades the halves keep one each and meet in butt edges, which
/// go once the halves are no longer together ([`Fade::cut`]). **A
/// cut inside a fade makes new ones**: the half the fade is on keeps it, its
/// shape as it was and its length what the half has beside the edge of the
/// cut, and the two edges of the cut take the multitrack's default, so neither
/// starts or ends in a step and both are heard as long as they state. The
/// fade kept is the half's own from there on, though a crossfade wrote it:
/// what it faded against may be no longer beside it.
pub(super) fn cut_fades(
    source: &Region,
    into: f64,
    defaults: &Defaults,
) -> [(Option<Fade>, Option<Fade>); 2] {
    let (rise, fall) = source.fades(defaults);
    let left = source.length.get() - into;
    let in_rise = into < rise - 1e-9;
    let in_fall = left < fall - 1e-9;
    // `reach` is how long the fade was heard, shorter than it states where the
    // two filled the region: what is left of it is not a reason to grow
    let edge = defaults.fade.as_ref().map_or(0.0, |f| f.length.get());
    let kept = |fade: &Option<Fade>, inside: bool, reach: f64, half: f64| {
        fade.clone().map(|mut fade| {
            if inside {
                // a half with no room for both is shared between them
                fade.length = Second((half - edge).max(half / 2.0));
                fade.crossfade = false;
            } else if reach < fade.length.get() - 1e-9 {
                fade.length = Second(reach);
            }
            fade
        })
    };
    let seam = (!in_rise && !in_fall).then(Fade::of_a_cut);
    [
        (kept(&source.fade_in, in_rise, rise, into), seam.clone()),
        (seam, kept(&source.fade_out, in_fall, fall, left)),
    ]
}

/// **Where a snap point lands once a region's start moved by `moved`
/// seconds** and it is `length` long: over the same material while that
/// material is still in the region, and back at the start (zero, which is
/// what a region that names none snaps by) once it is not.
fn carried(snap: Second, moved: f64, length: Second) -> Second {
    if snap == Second::ZERO {
        return Second::ZERO;
    }
    let at = snap.0 - moved;
    if (0.0..=length.0).contains(&at) {
        Second(at)
    } else {
        Second::ZERO
    }
}

fn join_regions(
    multitrack: &mut Multitrack,
    regions: &[NodeId],
    into: NodeId,
    content: Option<&Content>,
    source: Option<&MintedSource>,
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::JoinRegions {
        regions: regions.to_vec(),
        into,
        content: content.cloned(),
        source: source.cloned(),
    };
    if regions.len() < 2 {
        return Outcome::refused(stated, "a join needs two regions or more");
    }
    if regions.iter().all(|id| multitrack.locate(*id).is_none())
        && multitrack.locate(into).is_some()
    {
        return Outcome::unchanged(stated);
    }
    let mut lane = None;
    let mut held = Vec::new();
    for id in regions {
        let Some((_, on, region)) = multitrack.locate(*id) else {
            return Outcome::refused(stated, "no such region");
        };
        if *lane.get_or_insert(on.id) != on.id {
            return Outcome::refused(stated, "those regions are not on one take lane");
        }
        held.push(region.clone());
    }
    let lane = lane.expect("two regions at least");
    held.sort_by(|a, b| {
        a.position
            .partial_cmp(&b.position)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut joined = held[0].clone();
    joined.id = into;
    // **Each region's curves go on in the join**, measured from its start, the
    // one before's last value held until the next's first point: a region's
    // automation is the inverse of what its split cuts
    for next in &held[1..] {
        let end = (joined.end() - joined.position).0;
        let offset = (next.position - joined.position).0;
        let mut theirs = next.automation.clone();
        for curve in &mut joined.automation {
            let other = theirs
                .iter()
                .position(|c| c.target == curve.target)
                .map(|i| theirs.remove(i));
            let points = other.as_ref().map_or(&[][..], |c| &c.points[..]);
            curve.points = super::nodes::join_points(&curve.points, end, points, offset);
        }
        for mut curve in theirs {
            curve.points = super::nodes::join_points(&[], 0.0, &curve.points, offset);
            joined.automation.push(curve);
        }
        joined.length = joined.end().max(next.end()) - joined.position;
    }
    joined.length = held.iter().map(Region::end).fold(Second::ZERO, Second::max) - joined.position;
    joined.fade_out = held.last().expect("two at least").fade_out.clone();
    if let Some(content) = content {
        joined.content = content.clone();
        // the joined source is what plays, with nothing under it, and
        // forwards: a part read backwards is a render of it read forwards
        joined.processed = None;
        joined.reverse = false;
    }
    for id in regions {
        take_region(multitrack, *id);
    }
    multitrack
        .take_lane_mut(lane)
        .expect("located above")
        .place(joined);
    Outcome::changed(stated)
}

fn fade_region(
    multitrack: &mut Multitrack,
    region: NodeId,
    fade_in: Option<&Fade>,
    fade_out: Option<&Fade>,
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::FadeRegion {
        region,
        fade_in: fade_in.cloned(),
        fade_out: fade_out.cloned(),
    };
    let Some(held) = multitrack
        .tracks
        .iter_mut()
        .flat_map(|t| t.take_lanes.iter_mut())
        .flat_map(|l| l.regions.iter_mut())
        .find(|r| r.id == region)
    else {
        return Outcome::refused(stated, "no such region");
    };
    if held.fade_in.as_ref() == fade_in && held.fade_out.as_ref() == fade_out {
        return Outcome::unchanged(stated);
    }
    held.fade_in = fade_in.cloned();
    held.fade_out = fade_out.cloned();
    Outcome::changed(stated)
}

fn set_automation(
    multitrack: &mut Multitrack,
    automation: NodeId,
    points: &[Point<Second>],
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetAutomation {
        automation,
        points: points.to_vec(),
    };
    let Some(curve) = multitrack.automation_mut(automation) else {
        return Outcome::refused(stated, "no such automation");
    };
    // **A value between a toggle's steps is the nearer step**: what a hand
    // dragging a point of a mute meant (`target::snapped`).
    let snapped =
        super::target::takes(curve).and_then(|takes| super::target::snapped(&takes, points));
    let points = snapped.as_deref().unwrap_or(points);
    if curve.points == points {
        return Outcome::unchanged(stated);
    }
    curve.points = points.to_vec();
    if snapped.is_some() {
        return Outcome::transformed(
            MultitrackIntent::SetAutomation {
                automation,
                points: points.to_vec(),
            },
            "snapped to the port's values",
        );
    }
    Outcome::changed(stated)
}

fn show_automation(
    multitrack: &mut Multitrack,
    automation: NodeId,
    visible: bool,
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::ShowAutomation {
        automation,
        visible,
    };
    let Some(curve) = multitrack.automation_mut(automation) else {
        return Outcome::refused(stated, "no such automation");
    };
    if curve.visible == visible {
        return Outcome::unchanged(stated);
    }
    curve.visible = visible;
    Outcome::changed(stated)
}

/// What is written about `track`: an empty text is none.
fn set_comment(
    multitrack: &mut Multitrack,
    track: NodeId,
    comment: Option<&str>,
) -> Outcome<MultitrackIntent> {
    let comment = comment.filter(|text| !text.is_empty()).map(str::to_string);
    let stated = MultitrackIntent::SetComment {
        track,
        comment: comment.clone(),
    };
    let Some(held) = multitrack.track_mut(track) else {
        return Outcome::refused(stated, "no such track");
    };
    if held.comment == comment {
        return Outcome::unchanged(stated);
    }
    held.comment = comment;
    Outcome::changed(stated)
}

fn set_marker(
    multitrack: &mut Multitrack,
    marker: NodeId,
    at: Second,
    name: Option<&str>,
    color: Option<&str>,
    rules: &Rules,
) -> Outcome<MultitrackIntent> {
    let at = snap(rules, at);
    let stated = MultitrackIntent::SetMarker {
        marker,
        at,
        name: name.map(str::to_string),
        color: color.map(str::to_string),
    };
    if let Some(held) = multitrack.markers.iter().find(|m| m.id == marker)
        && held.at == at
        && held.name.as_deref() == name
        && held.color.as_deref() == color
    {
        return Outcome::unchanged(stated);
    }
    multitrack.markers.retain(|m| m.id != marker);
    let mut placed = Marker::new(marker, at);
    placed.name = name.map(str::to_string);
    placed.color = color.map(str::to_string);
    multitrack.add_marker(placed);
    if snapped(rules) {
        Outcome::transformed(stated, "snapped to the grid")
    } else {
        Outcome::changed(stated)
    }
}

fn remove_marker(multitrack: &mut Multitrack, marker: NodeId) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::RemoveMarker { marker };
    let before = multitrack.markers.len();
    multitrack.markers.retain(|m| m.id != marker);
    if multitrack.markers.len() == before {
        return Outcome::unchanged(stated);
    }
    Outcome::changed(stated)
}

fn set_range(
    multitrack: &mut Multitrack,
    range: SpanKind,
    span: Option<Span>,
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetRange { range, span };
    let slot = match range {
        SpanKind::Loop => &mut multitrack.loop_span,
        SpanKind::Punch => &mut multitrack.punch,
    };
    if *slot == span {
        return Outcome::unchanged(stated);
    }
    *slot = span;
    Outcome::changed(stated)
}

fn set_tempo_map(multitrack: &mut Multitrack, tempo: &[Tempo]) -> Outcome<MultitrackIntent> {
    let mut ordered = tempo.to_vec();
    ordered.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    let stated = MultitrackIntent::SetTempoMap {
        tempo: ordered.clone(),
    };
    if multitrack.tempo == ordered {
        return Outcome::unchanged(stated);
    }
    multitrack.tempo = ordered;
    Outcome::changed(stated)
}

fn set_defaults(multitrack: &mut Multitrack, defaults: &Defaults) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetDefaults {
        defaults: defaults.clone(),
    };
    if multitrack.defaults == *defaults {
        return Outcome::unchanged(stated);
    }
    multitrack.defaults = defaults.clone();
    Outcome::changed(stated)
}

fn set_effects(
    multitrack: &mut Multitrack,
    owner: super::ChainOwner,
    effects: &[super::Effect],
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetEffects {
        owner,
        effects: effects.to_vec(),
    };
    // An effect's id names it in its chain, so a chain that names one twice
    // is not one: it is refused, never renamed (an intent is absolute).
    let mut ids = std::collections::BTreeSet::new();
    if let Some(twice) = effects.iter().find(|e| !ids.insert(e.id)) {
        return Outcome::refused(stated, format!("the chain names effect {} twice", twice.id));
    }
    if let super::ChainOwner::Processes(_) = owner {
        return Outcome::refused(stated, "a region's processes are applied by a render");
    }
    let Some(chain) = multitrack.chain_mut(owner) else {
        return Outcome::refused(stated, "there is no such track or region");
    };
    if chain == effects {
        return Outcome::unchanged(stated);
    }
    *chain = effects.to_vec();
    Outcome::changed(stated)
}

fn set_buses(multitrack: &mut Multitrack, buses: &[super::Bus]) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetBuses {
        buses: buses.to_vec(),
    };
    if let Some(bus) = buses
        .iter()
        .find(|b| b.channels == 0 || b.channels > crate::multitrack::MAX_BUS_CHANNELS)
    {
        return Outcome::refused(
            stated,
            format!(
                "bus {} is {} channels wide: a bus is 1 to {}",
                bus.id.0,
                bus.channels,
                crate::multitrack::MAX_BUS_CHANNELS
            ),
        );
    }
    if multitrack.buses == buses {
        return Outcome::unchanged(stated);
    }
    multitrack.buses = buses.to_vec();
    Outcome::changed(stated)
}

fn set_links(multitrack: &mut Multitrack, links: &[super::LinkSet]) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetLinks {
        links: links.to_vec(),
    };
    // a VCA is a track of the multitrack, and not a member of its own set
    for set in links {
        if let Some(vca) = set.vca {
            if multitrack.track(vca).is_none() {
                return Outcome::refused(stated, format!("no track {} for a VCA", vca.0));
            }
            if set.members.contains(&vca) {
                return Outcome::refused(stated, "a VCA does not scale itself");
            }
        }
    }
    if multitrack.links == links {
        return Outcome::unchanged(stated);
    }
    multitrack.links = links.to_vec();
    Outcome::changed(stated)
}

fn set_sections(
    multitrack: &mut Multitrack,
    sections: &[super::sections::Section],
    chain: &[NodeId],
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetSections {
        sections: sections.to_vec(),
        chain: chain.to_vec(),
    };
    if sections.iter().any(|s| s.span.is_empty()) {
        return Outcome::refused(stated, "a section covers some time");
    }
    if let Some(id) = chain
        .iter()
        .find(|id| !sections.iter().any(|s| s.id == **id))
    {
        return Outcome::refused(stated, format!("the chain names no section {}", id.0));
    }
    if multitrack.sections == sections && multitrack.chain == chain {
        return Outcome::unchanged(stated);
    }
    let mut ordered = sections.to_vec();
    ordered.sort_by(|a, b| a.span.start.0.total_cmp(&b.span.start.0));
    multitrack.sections = ordered;
    multitrack.chain = chain.to_vec();
    Outcome::changed(stated)
}

fn set_snapshots(
    multitrack: &mut Multitrack,
    snapshots: &[super::snapshots::Snapshot],
) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetSnapshots {
        snapshots: snapshots.to_vec(),
    };
    if multitrack.snapshots == snapshots {
        return Outcome::unchanged(stated);
    }
    multitrack.snapshots = snapshots.to_vec();
    Outcome::changed(stated)
}

fn set_master(multitrack: &mut Multitrack, master: &super::Master) -> Outcome<MultitrackIntent> {
    let mut master = master.clone();
    super::effects::drop_curves_left(
        &multitrack.master.effects,
        &master.effects,
        &mut master.automation,
    );
    let master = &master;
    let stated = MultitrackIntent::SetMaster {
        master: master.clone(),
    };
    if multitrack.master == *master {
        return Outcome::unchanged(stated);
    }
    let mut effects = master.effects.clone();
    super::effects::repair(&mut effects);
    if effects != master.effects {
        return Outcome::refused(stated, "the master's chain names an effect twice");
    }
    multitrack.master = master.clone();
    Outcome::changed(stated)
}

fn set_channels(multitrack: &mut Multitrack, channels: usize) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetChannels { channels };
    if channels == 0 || channels > clausters_core::graphs::mixer::MAX_TRACK_CHANNELS {
        return Outcome::refused(
            stated,
            format!(
                "a master is 1 to {} channels wide",
                clausters_core::graphs::mixer::MAX_TRACK_CHANNELS
            ),
        );
    }
    if multitrack.channels == channels {
        return Outcome::unchanged(stated);
    }
    multitrack.channels = channels;
    Outcome::changed(stated)
}

fn set_meter_map(multitrack: &mut Multitrack, meter: &[Meter]) -> Outcome<MultitrackIntent> {
    let mut ordered = meter.to_vec();
    ordered.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    let stated = MultitrackIntent::SetMeterMap {
        meter: ordered.clone(),
    };
    if multitrack.meter == ordered {
        return Outcome::unchanged(stated);
    }
    multitrack.meter = ordered;
    Outcome::changed(stated)
}

// ---- the segments the verbs share ----

/// Lifts a region out of whatever take lane holds it.
fn take_region(multitrack: &mut Multitrack, region: NodeId) -> Option<Region> {
    for track in multitrack.tracks.iter_mut() {
        for lane in track.take_lanes.iter_mut() {
            if let Some(index) = lane.regions.iter().position(|r| r.id == region) {
                return Some(lane.regions.remove(index));
            }
        }
    }
    None
}

/// Puts a take lane back in position order after an edit moved one of its regions.
fn reorder(multitrack: &mut Multitrack, lane: NodeId) {
    if let Some(held) = multitrack.take_lane_mut(lane) {
        held.regions.sort_by(|a, b| {
            order(a)
                .partial_cmp(&order(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
}

/// A position on the grid the rules state. The grid is a length on the
/// multitrack's own axis, seconds: a musical grid (a beat, a bar) reaches here
/// already resolved through the tempo map by whoever holds it.
fn snap(rules: &Rules, at: Second) -> Second {
    Second(rules.snap(at.get()))
}

fn snapped(rules: &Rules) -> bool {
    rules.quant > 0.0
}

// ---- the vocabulary as a history carries it ----

/// A multitrack's edit as a history carries it.
pub fn payload(intent: &MultitrackIntent) -> Opaque {
    Opaque(serde_json::to_value(intent).unwrap_or(serde_json::Value::Null))
}

/// The edit a payload holds, or `None` when it is written in another
/// vocabulary.
pub fn intent_of(payload: &Opaque) -> Option<MultitrackIntent> {
    serde_json::from_value(payload.0.clone()).ok()
}

/// What makes two of the multitrack's edits *the same thing done the same way*: the
/// kind of edit and what it addresses.
///
/// A hundred small drags of one region are one undo; a drag of the next one is
/// not. The edits that name the multitrack itself key on the kind alone, which is
/// right for them -- a run of tempo adjustments is also one thing the person
/// did.
pub fn coalesce_key(intent: &MultitrackIntent) -> String {
    if let MultitrackIntent::SetParameters { values } = intent {
        return format!("{}:{}", intent.kind(), super::parameters::key(values));
    }
    match intent.subject() {
        Some(id) => format!("{}:{}", intent.kind(), id.0),
        None => intent.kind().to_string(),
    }
}

/// A [`Multitrack`] as an [`Editable`], plus the two things an edit to this
/// domain needs and a curve does not.
///
/// The twin of [`crate::log::Tree`], and built for one call for the same
/// reason: `against` is the state the editor believed it was editing and
/// `rules` the grid this gesture snaps to, and neither is a property of the
/// multitrack itself.
pub struct MultitrackEdit<'a> {
    /// The multitrack being edited.
    pub multitrack: &'a mut Multitrack,
    /// The state the edit was made against. See [`Against`].
    pub against: Against,
    /// How the owner transforms the edit as it applies it. See [`Rules`].
    pub rules: Rules,
}

impl<'a> MultitrackEdit<'a> {
    /// Edited against whatever it currently says and snapping to
    /// nothing -- what a script that just read it wants.
    pub fn new(multitrack: &'a mut Multitrack) -> Self {
        Self {
            multitrack,
            against: Against::unstated(),
            rules: Rules::none(),
        }
    }
}

impl Editable for MultitrackEdit<'_> {
    fn apply(&mut self, load: &Opaque) -> Applied {
        let Some(intent) = intent_of(load) else {
            return Applied::refused(
                load.clone(),
                "not an edit written in the multitrack's vocabulary",
            );
        };
        let outcome = apply(self.multitrack, &intent, &self.against, &self.rules);
        Applied {
            effective: payload(&outcome.effective),
            applied: outcome.applied,
            reason: outcome.reason,
            stale: outcome.stale,
        }
    }

    fn current(&self, load: &Opaque) -> Option<Opaque> {
        let intent = intent_of(load)?;
        let intent = restated(self.multitrack, &intent).unwrap_or(intent);
        current(self.multitrack, &intent).map(|intent| payload(&intent))
    }

    fn coalesce_key(&self, load: &Opaque) -> Option<String> {
        Some(coalesce_key(&intent_of(load)?))
    }
}

#[cfg(test)]
mod tests;
