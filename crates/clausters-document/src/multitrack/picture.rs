//! **The multitrack as a multitrack view holds it**: rows and boxes, and a hand's
//! answer read back.
//!
//! The mapping between the model and the picture, in one place because there is
//! one of it. A multitrack view -- the standalone host's, the Python client's,
//! the web client's -- draws a **row** per track and a **box** per region, and
//! reports the whole list after any gesture. Which verb that list stands for is
//! not obvious (a move and a trim are different edits; a box the multitrack has no
//! region for is a new one), and a reader written per client is a reader that
//! disagrees per client.
//!
//! # It is in seconds, and never in frames
//!
//! A timeline axis counts sample frames and this crate has no sample rate. So
//! everything here is in the unit the multitrack is written in, seconds, and a
//! caller crosses to its axis with the rate alone. No tempo map is involved: a
//! multitrack places things in physical time, and the tempo map it holds is a
//! structure a ruler and a snap read, which places nothing.
//!
//! # A row is a track, showing the take lane it plays
//!
//! A track holds several take lanes because that is what comping is made of, and
//! which one plays is the track's own choice ([`Track::active`]). So a row is a
//! track showing its active take lane; the others are the takes behind it, and
//! showing them is an expansion a view keeps state for.
//!
//! # A name is an id
//!
//! A row is named by its track's id and a box by its region's, so a payload is
//! read with no map on the side. The one exception is the reason this module
//! has a `read` at all: **a box may come back under a name that is no id**,
//! because a split names its halves after the box they came from -- and that is
//! exactly how a new box is told from a moved one.

use std::collections::{HashMap, HashSet};

use clausters_core::graphs::mixer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::file::{Location, Part, SeamShape, Source};
use crate::intent::{Against, Rules};
use crate::multitrack::edit::{self, MintedSource, MultitrackIntent};
use crate::multitrack::effects::ChainOwner;
use crate::multitrack::parameters::Parameter;
use crate::multitrack::{
    Automation, Bus, Content, Fade, Multitrack, Region, TakeLane, Track, Window,
};
use crate::{Lifetime, NodeId, Opaque, Point, Range, Second, SourceId, SourceRef};

/// How far apart two instants a view says back may be and be one, in seconds:
/// what their rounding comes to, far under a sample.
const ROUNDING: f64 = 1e-9;

/// One row of the view: a track, and the strip that is drawn beside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// The track it draws -- its identity, and its name on the wire.
    pub track: NodeId,
    /// The take lane of that track whose regions it shows: what a box joins when it
    /// lands here.
    pub take_lane: NodeId,
    /// What the header draws.
    pub label: String,
    /// **Whether this track's automation rows are shown**: true when any of its
    /// curves is visible, which is what one toggle over the set means.
    pub curves: bool,
    /// The color it is drawn in, as the track states it; `None` is the
    /// theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// One box: a region, where it sits and what it is a window onto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Box {
    /// The region it draws -- its identity, and its name on the wire.
    pub region: NodeId,
    /// The row it sits on ([`Row::track`]).
    pub row: NodeId,
    /// Where it starts, in seconds.
    pub position: Second,
    /// How long it occupies, in seconds.
    pub length: Second,
    /// The frame of the source its own zero reads, **in seconds** -- a
    /// recording's units, which no tempo scales.
    pub start: f64,
    /// How long the window lasts, in seconds. A region may be placed for longer
    /// than this; past it there is nothing to read.
    pub content: f64,
    /// What it is a window onto, when it is a window at all. A fill this
    /// build does not know draws as a named box.
    pub source: Option<SourceId>,
    /// What the box draws as its name.
    pub label: String,
    /// Silenced by hand, and the region's own rather than its track's.
    pub muted: bool,
    /// The color it is drawn in, as the region states it; `None` is the
    /// track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Whether the window **wraps**: past the end of the source it begins
    /// again. What a box longer than what it reads means, and the only one of
    /// the three answers to that question which changes what *sounds* -- so it
    /// is the multitrack's and travels with the box.
    pub looping: bool,
    /// **How fast the box reads its source**, as a factor over the source's own
    /// pitch: the region's `playrate`, negative when it is read backwards
    /// ([`Region::rate`]). One box second is `playrate` source
    /// seconds, so it is half of what puts the samples on the box's axis -- the
    /// other half is the source's own rate against the one the box is measured
    /// in, which is a fact about the samples rather than about the box and so
    /// is not here.
    pub playrate: f64,
    /// **The fades the box is drawn and played with**, in seconds from its
    /// start and before its end: [`Region::fades`], the region's own or the
    /// multitrack's default.
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    /// The two fades' segment shapes, `(shape, curve)` -- `envshape` numbers.
    #[serde(default)]
    pub fade_shapes: [(i32, f64); 2],
}

/// The key a client's fader is kept under in a track's opaque table.
///
/// The key a track's fader was carried under before it was a field.
///
/// Kept because a multitrack written by an older build has it in [`Track::config`],
/// and [`level_of`] still reads it when the field is at unity -- what a file
/// said is what a file meant. Nothing writes it any more: the fader is
/// [`Track::level`].
pub const LEVEL: &str = "level";

/// **What a track is called on its row**: its name, or `Track N` by its id
/// for one that has none.
pub fn label(track: &Track) -> String {
    track
        .name
        .clone()
        .unwrap_or_else(|| format!("Track {}", track.id.0))
}

/// **What take lane `at` of `track` is called**, on its row and in every
/// list: its name, or `Lane N` by its place for one that has none, which is
/// the lane a track is made with. A recording's are named `Take N`.
pub fn lane_label(track: &Track, at: usize) -> String {
    let name = track.take_lanes.get(at).and_then(|lane| lane.name.clone());
    name.unwrap_or_else(|| format!("Lane {}", at + 1))
}

/// **The name a track is given when it is made or left unnamed**: `Track
/// N`, `Group N` or `Folder N` by `kind`, the first number no row of
/// `tracks` is called by, so the ones made one after another are numbered
/// one after another.
pub fn fresh_name<'a>(kind: &str, tracks: impl Iterator<Item = &'a Track> + Clone) -> String {
    (1..)
        .map(|n| format!("{kind} {n}"))
        .find(|name| tracks.clone().all(|track| label(track) != *name))
        .expect("a number no track is called by")
}

/// **The name a bus is given when it is made**: `Bus N`, the first number none
/// of `buses` is called by ([`bus_label`]), so it keeps its name whatever
/// becomes of the others.
pub fn fresh_bus_name(buses: &[Bus]) -> String {
    (1..)
        .map(|n| format!("Bus {n}"))
        .find(|name| (0..buses.len()).all(|at| bus_label(buses, at) != *name))
        .expect("a number no bus is called by")
}

/// **What bus `at` of `buses` is called**: its name, or its place among them
/// for one that a script made with none.
pub fn bus_label(buses: &[Bus], at: usize) -> String {
    let name = buses[at].name.clone().filter(|name| !name.is_empty());
    name.unwrap_or_else(|| format!("Bus {}", at + 1))
}

/// **What kind of track `track` is called by**: a group, a folder or a
/// track ([`fresh_name`]).
pub fn kind_name(track: &Track) -> &'static str {
    match (track.is_folder(), track.sums()) {
        (true, true) => "Group",
        (true, false) => "Folder",
        _ => "Track",
    }
}

/// The rows a multitrack draws as, top to bottom.
pub fn rows(multitrack: &Multitrack) -> Vec<Row> {
    multitrack
        .tracks
        .iter()
        .filter_map(|track| {
            let lane = active_take_lane(track)?;
            Some(Row {
                track: track.id,
                take_lane: lane.id,
                label: label(track),
                // **Shown when any of them is.** A track's automations are one
                // toggle in a header, and the multitrack records visibility per
                // curve -- so the row says what the header would draw, and the
                // header says what the whole set becomes.
                curves: track.automation.iter().any(|a| a.visible),
                color: track.color.clone(),
            })
        })
        .collect()
}

/// The boxes a multitrack draws as, in the order the rows hold them.
pub fn boxes(multitrack: &Multitrack) -> Vec<Box> {
    let mut out = Vec::new();
    for track in &multitrack.tracks {
        let Some(lane) = active_take_lane(track) else {
            continue;
        };
        lane_boxes(multitrack, lane, track.id, &mut out);
    }
    out
}

/// **The boxes of the take lanes `tracks` hold and do not play**, each on
/// its lane's row ([`Box::row`] is the lane's id), lane by lane in each
/// track's order: what a window that shows a track's lanes draws under it.
pub fn alternate_boxes(multitrack: &Multitrack, tracks: &[NodeId]) -> Vec<Box> {
    let mut out = Vec::new();
    for track in multitrack.tracks.iter().filter(|t| tracks.contains(&t.id)) {
        for (at, lane) in track.take_lanes.iter().enumerate() {
            if at != track.active {
                lane_boxes(multitrack, lane, lane.id, &mut out);
            }
        }
    }
    out
}

/// The boxes of `lane`'s regions, on row `row`, back to front.
fn lane_boxes(multitrack: &Multitrack, lane: &TakeLane, row: NodeId, out: &mut Vec<Box>) {
    for region in lane.stacked() {
        let (source, start, content, looping, _) = window_of(region);
        let (edge_in, edge_out) = lane.edges(region, &multitrack.defaults);
        let (fade_in, fade_out) = (edge_in.length, edge_out.length);
        out.push(Box {
            region: region.id,
            row,
            position: region.position,
            length: region.length,
            start,
            content,
            source,
            label: region
                .name
                .clone()
                .unwrap_or_else(|| format!("region {}", region.id.0)),
            muted: region.muted,
            color: region.color.clone(),
            looping,
            playrate: region.rate(),
            fade_in,
            fade_out,
            fade_shapes: [
                (edge_in.shape, edge_in.curve),
                (edge_out.shape, edge_out.curve),
            ],
        });
    }
}

/// One **curve** of the view: an automation, and where it hangs.
///
/// The same shape for both places a curve lives, because it is the same curve:
/// a track's automation is drawn as a **row of its own** under that track and
/// runs the whole timeline, a region's is drawn as a **layer inside that box**
/// and runs as long as the box does. `owner` says which -- a track's id for a
/// row, a region's for a layer -- and the two are handed out by two calls
/// ([`curves`] and [`layers`]) rather than one with a flag, since a caller
/// draws them in two different places and never mixes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    /// The automation it draws -- its identity, and its name on the wire.
    pub automation: NodeId,
    /// What it hangs from: a track (a row) or a region (a layer).
    pub owner: NodeId,
    /// What is drawn on it.
    pub label: String,
    /// **What it automates**, in the client's own terms and never read here.
    ///
    /// It travels because the value *domain* is decided from it and the domain
    /// is the client's: a gain runs over one range and a pan over another, and
    /// which is which is a fact about the parameter, not about the curve.
    #[serde(default, skip_serializing_if = "Opaque::is_empty")]
    pub target: Opaque,
    /// The break-points. `at` is in seconds, like every placement here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point<Second>>,
    /// Whether the row or layer is shown -- the view's own state, kept in the
    /// multitrack because which curves a person had open is part of reopening it as
    /// they left it.
    pub visible: bool,
    /// Whether the curve is being applied.
    pub enabled: bool,
    /// **A curve with no points yet**, drawn as the line its parameter's
    /// value makes ([`super::target::resting_line`]): `points` is that line,
    /// and the curve drives nothing until a hand writes points into it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resting: bool,
}

/// The **track automations**: one row of its own under each track that has one.
pub fn curves(multitrack: &Multitrack) -> Vec<Curve> {
    multitrack
        .tracks
        .iter()
        .flat_map(|track| {
            track.automation.iter().map(|a| {
                curve(
                    a,
                    track.id,
                    super::target::track_points(multitrack, track, a),
                )
            })
        })
        .collect()
}

/// The **region automations**: one layer inside each box that has one.
///
/// Only the boxes that are drawn -- the active take lane's -- because a layer with no
/// box under it has nowhere to be.
pub fn layers(multitrack: &Multitrack) -> Vec<Curve> {
    multitrack
        .tracks
        .iter()
        .filter_map(active_take_lane)
        .flat_map(|lane| &lane.regions)
        .flat_map(|region| {
            region
                .automation
                .iter()
                .map(|a| curve(a, region.id, super::target::region_points(region, a)))
        })
        .collect()
}

/// The picture of `automation` on `owner`, drawn as `resting` where it has
/// no points of its own.
fn curve(
    automation: &Automation<Second>,
    owner: NodeId,
    resting: Option<Vec<Point<Second>>>,
) -> Curve {
    Curve {
        automation: automation.id,
        owner,
        label: automation
            .name
            .clone()
            .unwrap_or_else(|| format!("automation {}", automation.id.0)),
        target: automation.target.clone(),
        resting: resting.is_some(),
        points: resting.unwrap_or_else(|| automation.points.clone()),
        visible: automation.visible,
        enabled: automation.enabled,
    }
}

/// A curve as a hand left it -- what [`read_points`] is given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curved {
    /// The name it came back under, which is its automation's id.
    pub name: String,
    /// Its break-points, in order.
    #[serde(default)]
    pub points: Vec<Point<Second>>,
}

/// **What a `"points"` report means**, as edits in the multitrack's own vocabulary.
///
/// The report is every curve there is, rows and layers alike, for the same
/// reason a box report is every box: applying what came back is the identity.
/// So what comes out is the difference -- a
/// [`MultitrackIntent::SetAutomation`] per curve whose points actually moved,
/// and nothing at all for a hand that looked without editing.
///
/// A name that is no automation's id is dropped rather than minted: a curve is
/// declared by whoever holds the multitrack, and a hand that dragged a break-point
/// made no new one.
///
/// **A hand's edit inside a linked curve region reaches the others of its
/// link** ([`super::curve_regions::linked_points`]): such a curve's edit is
/// the tracks stated whole, every linked region written.
pub fn read_points(multitrack: &Multitrack, reported: &[Curved]) -> Vec<MultitrackIntent> {
    let read = read_points_alone(multitrack, reported);
    let links = |id: NodeId| {
        multitrack
            .automation(id)
            .is_some_and(|c| c.regions.iter().any(|r| r.link.is_some()))
    };
    if !read.iter().any(
        |i| matches!(i, MultitrackIntent::SetAutomation { automation, .. } if links(*automation)),
    ) {
        return read;
    }
    // each curve's edit carried through its links, over what the ones
    // before it left
    let mut working = multitrack.clone();
    let mut out = Vec::new();
    for intent in read {
        let carried = match &intent {
            MultitrackIntent::SetAutomation { automation, points } if links(*automation) => {
                super::curve_regions::linked_points(&working, *automation, points)
                    .unwrap_or_else(|_| vec![intent.clone()])
            }
            _ => vec![intent],
        };
        for intent in &carried {
            let _ = edit::apply(&mut working, intent, &Against::unstated(), &Rules::none());
        }
        out.extend(carried);
    }
    out
}

/// The `"points"` report read curve by curve, each its own edit.
///
/// A curve with no points is compared with the resting line it was drawn
/// as, so a report that carries that line back unmoved is no edit, and one
/// that moved it, or put a point on it, writes its points into the curve.
fn read_points_alone(multitrack: &Multitrack, reported: &[Curved]) -> Vec<MultitrackIntent> {
    let drawn: std::collections::HashMap<NodeId, Vec<Point<Second>>> = curves(multitrack)
        .into_iter()
        .chain(layers(multitrack))
        .filter(|curve| curve.resting)
        .map(|curve| (curve.automation, curve.points))
        .collect();
    reported
        .iter()
        .flat_map(|curve| {
            if let Some(region) = curve.name.strip_prefix(FADE_LAYER) {
                return read_fades(multitrack, region, &curve.points);
            }
            let Some(id) = curve.name.parse::<u64>().ok().map(NodeId) else {
                return Vec::new();
            };
            let Some(held) = multitrack.automation(id) else {
                return Vec::new();
            };
            let held = drawn.get(&id).unwrap_or(&held.points);
            (!same_points(held, &curve.points))
                .then(|| MultitrackIntent::SetAutomation {
                    automation: id,
                    points: curve.points.clone(),
                })
                .into_iter()
                .collect()
        })
        .collect()
}

/// **What a region's fade envelope is called as a layer**: `fade:` and the
/// region's id. A box's two fades are drawn and edited as one envelope inside
/// it -- the trapezoid [`fade_points`] writes -- with the editing of a clip's
/// automation and none of its standing: it is no automation, and a report of
/// it is read back as the region's own fades ([`read_points`]).
pub const FADE_LAYER: &str = "fade:";

/// **A region's fades as the envelope they make over its box**: silence at
/// its start, the region's level where the fade in ends, the same level where
/// the fade out begins, silence at its end -- four points in seconds from the
/// box's start, each carrying the shape of the segment it starts (`shape` and
/// `curve`, `envshape` numbers), the flat top a straight line at the level.
///
/// **The top is drawn between silence and unity** ([`TOP`]): a level above
/// unity, which a script may set, is drawn at the top, and a hand that drags
/// the top sets a level between the two.
pub fn fade_points(
    lane: &TakeLane,
    region: &Region,
    defaults: &crate::multitrack::Defaults,
) -> Vec<Point<Second>> {
    let (fade_in, fade_out) = lane.edges(region, defaults);
    let length = region.length.get().max(0.0);
    let point = |at: f64, value: f64, shape: i32, curve: f64| Point {
        at: Second(at),
        value,
        data: Opaque(json!({ "shape": shape, "curve": curve })),
    };
    let lin = clausters_core::math::envshape::SHAPE_LINEAR;
    let top = region.level.clamp(0.0, TOP);
    vec![
        point(0.0, 0.0, fade_in.shape, fade_in.curve),
        point(fade_in.length, top, lin, 0.0),
        point(
            length - fade_out.length,
            top,
            fade_out.shape,
            fade_out.curve,
        ),
        point(length, 0.0, lin, 0.0),
    ]
}

/// **How high a box's fade envelope is drawn**: its layer's range is from
/// silence to this, unity.
pub const TOP: f64 = 1.0;

/// A region's fades and level as a hand left its envelope: the fade in is
/// the first sloped side and the fade out the last, each a length and its
/// shape, and the top is the level. A side that did not move is left exactly
/// as the region states it -- a region following the multitrack's default
/// keeps following it -- and so is a level the top did not move, one above
/// unity among them, which is drawn at the top.
fn read_fades(
    multitrack: &Multitrack,
    region: &str,
    points: &[Point<Second>],
) -> Vec<MultitrackIntent> {
    let Some(id) = region.parse().ok().map(NodeId) else {
        return Vec::new();
    };
    let Some((_, lane, held)) = multitrack.locate(id) else {
        return Vec::new();
    };
    let [p0, p1, p2, p3] = points else {
        return Vec::new();
    };
    let shape_of = |p: &Point<Second>| {
        let data = p.data.0.as_object();
        let read = |key: &str| data.and_then(|d| d.get(key)).and_then(Value::as_f64);
        (
            read("shape").map_or(clausters_core::math::envshape::SHAPE_WELCH, |s| s as i32),
            read("curve").unwrap_or(0.0),
        )
    };
    let side = |length: f64,
                (shape, curve): (i32, f64),
                was: &crate::multitrack::Edge,
                own: &Option<Fade>| {
        let length = length.max(0.0);
        let as_long = (length - was.length).abs() < 1e-6;
        let as_shaped = shape == was.shape && (curve - was.curve).abs() < 1e-6;
        match own {
            _ if as_long && as_shaped => own.clone(),
            // **a side only bent keeps the length it has**, and with it
            // whether that length is the overlap's
            Some(fade) if as_long => Some(fade.clone().shaped(shape, curve)),
            _ => Some(Fade::of(Second(length)).shaped(shape, curve)),
        }
    };
    let (was_in, was_out) = lane.edges(held, &multitrack.defaults);
    let fade_in = side((p1.at - p0.at).get(), shape_of(p0), &was_in, &held.fade_in);
    let fade_out = side(
        (p3.at - p2.at).get(),
        shape_of(p2),
        &was_out,
        &held.fade_out,
    );
    let mut out = Vec::new();
    if fade_in != held.fade_in || fade_out != held.fade_out {
        out.push(MultitrackIntent::FadeRegion {
            region: id,
            fade_in,
            fade_out,
        });
    }
    let drawn = held.level.clamp(0.0, TOP);
    let top = p1.value.max(p2.value).clamp(0.0, TOP);
    if (top - drawn).abs() > 1e-6 {
        let gain = Parameter::strip(ChainOwner::Region(id), mixer::GAIN);
        out.push(MultitrackIntent::SetParameters {
            values: [(gain, Some(top))].into(),
        });
    }
    out
}

/// Whether two runs of break-points say the same thing.
///
/// **A JSON number compares by value and not by spelling**, which derived
/// equality on [`Opaque`] cannot do. A point's `data` is opaque and travels
/// through whichever serializer the endpoint has, and JavaScript writes `0.0`
/// as `0` -- so a curve reported back exactly as it was drawn came out as an
/// *edit* in the page and as nothing in a script, which is one report meaning
/// two things. Everything else compares as it always did.
fn same_points(held: &[Point<Second>], reported: &[Point<Second>]) -> bool {
    held.len() == reported.len()
        && held
            .iter()
            .zip(reported)
            .all(|(a, b)| a.at == b.at && a.value == b.value && same_segment(&a.data.0, &b.data.0))
}

/// Whether two points start the same segment: a point that states no shape
/// starts a straight line, which a window says of it as it draws it.
fn same_segment(a: &Value, b: &Value) -> bool {
    use clausters_core::math::envshape::SHAPE_LINEAR;
    let stated = |data: &Value| {
        let mut data = data.as_object().cloned().unwrap_or_default();
        data.entry("shape").or_insert(SHAPE_LINEAR.into());
        data.entry("curve").or_insert(0.0.into());
        Value::Object(data)
    };
    crate::same_json(a, b) || crate::same_json(&stated(a), &stated(b))
}

/// A row as a hand left it -- what [`read_rows`] is given, and the same shape
/// [`rows`] hands out with the two fields a picture answers for itself dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Strip {
    /// The name it came back under. **An id where the row is one the view was
    /// given, and anything at all where a hand made one**: a track added by a
    /// gesture is named by whoever added it, which is how a new row is told
    /// from a moved one -- the same rule a box's name follows.
    pub name: String,
    /// **Whether this track's automation rows are shown.**
    ///
    /// One statement for however many curves the track has, because it is one
    /// toggle: what a header offers is *show me this track's automation*, and
    /// spelling it per curve would be a report of a control nobody drew.
    #[serde(default = "yes")]
    pub curves: bool,
}

fn yes() -> bool {
    true
}

/// **What a `"rows"` report means**, as edits in the multitrack's own vocabulary.
///
/// The report is the *multitrack* -- every row, in the order they are shown -- for the
/// same reason a box report is every box: applying what came back is the
/// identity, and there is no gesture to ask about. What comes out is the
/// difference, and it is **one** [`MultitrackIntent::SetTracks`] whatever
/// changed, because the tracks are one list and a hand that adds, removes or
/// reorders did one thing to it. What a fader or a mute writes is no row's: it
/// is a parameter's ([`super::parameters`]):
///
/// - a name that is a track's id is **that track**, its curves shown or hidden
///   as the strip says;
/// - a name that is no track's id is a **new track**, minted here with one
///   empty take lane, since a track that could hold nothing is not one,
///   and named `Track N` by the first number no row is called by;
/// - a track the report does not name is **gone**, and its take lanes and regions
///   with it -- which is what makes deleting a track one edit rather than a
///   removal per box on it;
/// - the order is the report's, so the rows are the tracks and moving one moves
///   the other.
///
/// The minting walks up from [`fresh_id`], two at a time: a track and its take lane.
/// Unlike [`read`] this asks the multitrack for that itself -- a row report carries
/// no ids a caller had to reserve, so there is nothing for one to say.
///
/// **The label is not read.** A row's label is the track's name where it has
/// one and a made-up `Track N` where it has not ([`rows`]), so believing a
/// report would write that made-up string into the document the first time
/// anything else on the row moved. Renaming a track is its own verb, and the
/// wire has no gesture for it yet.
pub fn read_rows(multitrack: &Multitrack, reported: &[Strip]) -> Vec<MultitrackIntent> {
    let mut next = fresh_id(multitrack);
    let mut tracks: Vec<Track> = Vec::with_capacity(reported.len());
    for strip in reported {
        let held = strip
            .name
            .parse::<u64>()
            .ok()
            .map(NodeId)
            .and_then(|id| multitrack.tracks.iter().find(|t| t.id == id));
        let mut track = match held {
            Some(track) => track.clone(),
            None => {
                let mut made = Track::new(NodeId(next), NodeId(next + 1));
                next += 2;
                // named as it is made, never by its id: the ids of a track
                // and its take lane are minted together
                made.name = Some(fresh_name(
                    "Track",
                    multitrack.tracks.iter().chain(tracks.iter()),
                ));
                made
            }
        };
        // **Only when the toggle actually moved.** A row reports its automation
        // as shown when *any* of its curves is, so writing every curve on every
        // report would flatten a track that shows one and hides another the
        // first time somebody moved its fader -- and would make a multitrack that
        // changed nothing look edited.
        if track.automation.iter().any(|a| a.visible) != strip.curves {
            // **Asking to see what is not there opens its lane.** A track
            // with no automation has nothing to show, so the toggle gives it
            // the *gain* curve, the one every track has a port for and the
            // one a hand reaches for first, with no points, as every curve
            // is made ([`super::target::add_curve`]): its lane draws the
            // track's level as a resting line, and nothing is automated,
            // nor any control taken from the hand, until a point is put on
            // it.
            if track.automation.is_empty() && strip.curves {
                track.automation.push(super::target::blank_curve(
                    NodeId(next),
                    &super::target::CurveTarget::strip(clausters_core::graphs::mixer::GAIN),
                ));
                next += 1;
            }
            for curve in &mut track.automation {
                curve.visible = strip.curves;
            }
        }
        tracks.push(track);
    }
    // **a row added takes the folder of where it lands**; one moved is told
    // apart, by where it was let go ([`super::routing::drop_row`])
    super::routing::contain_by_place(multitrack, &mut tracks);
    if tracks == multitrack.tracks {
        return Vec::new();
    }
    // **a track gone takes the bus it alone played with it**, a return's as a
    // group's
    let mut after = Multitrack {
        tracks,
        ..multitrack.clone()
    };
    super::routing::leave_unheard(multitrack, &mut after);
    let (tracks, buses) = (after.tracks, after.buses);
    let mut out = vec![MultitrackIntent::SetTracks { tracks }];
    if buses != multitrack.buses {
        out.push(MultitrackIntent::SetBuses { buses });
    }
    out
}

/// A box as a hand left it -- what [`read`] is given, and the same shape
/// [`boxes`] hands out with the two fields a picture cannot answer for dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    /// The name it came back under. **An id where the box is one the view was
    /// given, and anything at all where a hand made it**: a split names its
    /// halves after the box they came from, which is how a new box is told from
    /// a moved one.
    pub name: String,
    /// The row it is on, by its track's id. A row is never renamed, so this is
    /// always an id.
    pub row: NodeId,
    /// Where it now starts.
    pub position: Second,
    /// How long it now occupies.
    pub length: Second,
    /// The frame of the source its zero reads, in seconds.
    pub start: f64,
    /// How much of the source it shows, in seconds.
    pub content: f64,
    /// What it is a window onto, where the caller could resolve one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceId>,
}

/// **What a `"boxes"` report means**, as edits in the multitrack's own vocabulary.
///
/// The report is the *multitrack*, not the gesture -- a move, a block drag, a trim, a
/// split, a delete and a paste all arrive as one list -- so nothing here asks
/// which gesture ran. What comes out is the difference:
///
/// - a box that stayed on its row and changed length is a
///   [`MultitrackIntent::TrimRegion`], which is the verb that changes what a
///   region reads;
/// - a box that moved, or changed row, is a
///   [`MultitrackIntent::PlaceRegion`] -- one verb for both, which is why a
///   crossing is not a second mechanism;
/// - a row that gained a box the multitrack has no region for, or lost one the
///   report no longer names, is stated **whole**
///   ([`MultitrackIntent::SetTakeLane`]), which is the multitrack's own verb for a
///   take lane's contents and what a split, a join and a paste all invert to.
///
/// `next_id` is where minted region ids start; a caller with nothing better to
/// say passes [`fresh_id`]. Ids are the multitrack's and a hand that made a box has
/// none to offer.
///
/// `reach_of` answers how long a source is, in seconds, where the caller knows:
/// a box a hand made is a window onto its **whole** source, so that is the
/// duration its window is written with (see [`crate::SegmentRef::duration`]).
/// Unknown, it falls back to what the box shows.
///
/// What the edit does beyond itself is the `policies`' ([`super::area::settle`]):
/// the curves that follow a region a hand moved, and what its overlaps do.
pub fn read(
    multitrack: &Multitrack,
    placed: &[Placed],
    next_id: u64,
    reach_of: &dyn Fn(SourceId) -> Option<f64>,
    policies: &super::area::Policies,
) -> Vec<MultitrackIntent> {
    let rows = rows(multitrack);
    // looked up once for the list, which names every box there is
    let row_of: HashMap<NodeId, &Row> = rows.iter().map(|row| (row.track, row)).collect();
    let held = held_by_id(multitrack);
    let mut out = Vec::new();
    let mut seen: HashSet<NodeId> = HashSet::new();
    let mut fresh: Vec<(NodeId, Placed)> = Vec::new();
    for box_ in placed {
        // A box naming a row the multitrack has none of is **kept where it is**: the
        // view hands back what it could not place so it can be re-homed, and
        // acting on it would be moving a region onto a track that is not there.
        let Some(row) = row_of.get(&box_.row) else {
            continue;
        };
        let found = box_
            .name
            .parse::<u64>()
            .ok()
            .map(NodeId)
            .and_then(|id| held.get(&id).map(|held| (id, *held)));
        let Some((region_id, (track, _, region))) = found else {
            fresh.push((row.take_lane, box_.clone()));
            continue;
        };
        seen.insert(region_id);
        let crossed = track.id != box_.row;
        let moved = (box_.position - region.position).0.abs() > ROUNDING;
        let resized = (box_.length - region.length).0.abs() > ROUNDING;
        // **What the box reads, and from where.** A trim of the *left* edge
        // slides the window over the source -- that is what makes an edge drag
        // a trim and not a squeeze -- so a report whose `start` moved is saying
        // the box reads from somewhere else now, and dropping that left the
        // picture and the document disagreeing about which samples a box is
        // over.
        let (_, start, ..) = window_of(region);
        let rewound = (box_.start - start).abs() > ROUNDING;
        if resized || rewound {
            out.push(MultitrackIntent::TrimRegion {
                region: region_id,
                position: box_.position,
                length: box_.length,
                // Only what actually moved: the window's own **duration** is
                // left as the multitrack states it, since a flat report says how
                // long the box is and not how much of the source is behind it.
                content: rewound.then(|| rewound_content(region, box_)),
            });
        }
        if crossed || (moved && !resized && !rewound) {
            out.push(MultitrackIntent::PlaceRegion {
                region: region_id,
                track: box_.row,
                take_lane: row.take_lane,
                position: box_.position,
                layer: region.layer,
            });
        }
    }
    // **A region group moves whole** (`super::regions::grouped`): a member
    // the hand moved takes the others of its group the same way in time,
    // each on its own track, in the same edit
    let mut followers = Vec::new();
    let mut moved: HashSet<NodeId> = out.iter().filter_map(placed_by).collect();
    for intent in &out {
        let MultitrackIntent::PlaceRegion {
            region, position, ..
        } = intent
        else {
            continue;
        };
        let Some((_, _, region)) = held.get(region) else {
            continue;
        };
        let Some(group) = region.group else {
            continue;
        };
        let by = *position - region.position;
        let members: Vec<NodeId> = multitrack
            .regions()
            .filter(|r| r.group == Some(group) && !moved.contains(&r.id))
            .map(|r| r.id)
            .collect();
        for member in super::lock::editable(multitrack, &members, super::lock::Held::Position) {
            let Some((track, lane, r)) = held.get(&member) else {
                continue;
            };
            moved.insert(member);
            followers.push(MultitrackIntent::PlaceRegion {
                region: member,
                track: track.id,
                take_lane: lane.id,
                position: (r.position + by).max(crate::timebase::Second::ZERO),
                layer: r.layer,
            });
        }
    }
    out.extend(followers);
    out.extend(lane_lists(
        multitrack, &rows, &seen, &fresh, next_id, placed, reach_of,
    ));
    super::area::settle(multitrack, out, policies)
}

/// **The crossfades a hand's edit makes**, as the fades it writes: while the
/// multitrack's [`Defaults::crossfade`](crate::multitrack::Defaults::crossfade)
/// is on, an edit that leaves two regions overlapping writes the crossfade into
/// their own fades ([`TakeLane::crossfaded`]), in the same report and so in the
/// same entry of the history -- one undo takes the move and its crossfade back
/// together.
///
/// A facility of editing and not of reading: turning the switch off changes no
/// region, and an overlap made while it was off keeps the fades it has until an
/// edit touches one of its regions. The regions an edit touches are the ones
/// it placed, resized or made.
///
/// **What this answers does not read the switch**: [`super::area::settle`] says
/// whether it `makes` crossfades, where the switch is on and where the edit was
/// told to crossfade whatever it says (`area::Overlap::Crossfade`). One that
/// makes none still has the crossfades that are there follow their overlaps,
/// and go with them.
pub(crate) fn crossfaded(
    before: &Multitrack,
    intents: &[MultitrackIntent],
    makes: bool,
) -> Vec<MultitrackIntent> {
    if intents.is_empty() {
        return Vec::new();
    }
    // of an edit that says which tracks' boxes it reaches, those tracks: an
    // overlap on any other is as it was
    let narrow = intents
        .iter()
        .all(|intent| !super::reach::Reach::of(intent, before).picture);
    let reached = narrow.then(|| {
        let tracks = intents
            .iter()
            .flat_map(|intent| super::reach::tracks(intent, before))
            .collect();
        super::reach::part(before, &tracks)
    });
    let before = reached.as_ref().unwrap_or(before);
    let mut after = before.clone();
    for intent in intents {
        edit::apply(&mut after, intent, &Against::unstated(), &Rules::none());
    }
    let placements = |multitrack: &Multitrack| -> HashMap<NodeId, (NodeId, Second, Second)> {
        every_take_lane(multitrack)
            .flat_map(|lane| lane.regions.iter().map(move |r| (lane.id, r)))
            .map(|(lane, region)| (region.id, (lane, region.position, region.length)))
            .collect()
    };
    let touched: HashSet<NodeId> = if makes {
        let was = placements(before);
        let cut = cut_pieces(before, &after);
        placements(&after)
            .into_iter()
            .filter(|(id, now)| was.get(id) != Some(now) && !cut.contains(id))
            .map(|(id, _)| id)
            .collect()
    } else {
        HashSet::new()
    };
    let counts = |id: NodeId| touched.contains(&id);
    let mut out = Vec::new();
    for lane in every_take_lane(&after) {
        for region in &lane.regions {
            if !makes && !region.crossfades() {
                continue;
            }
            let (fade_in, fade_out) = lane.crossfaded(region, &after.defaults, &counts);
            if fade_in != region.fade_in || fade_out != region.fade_out {
                out.push(MultitrackIntent::FadeRegion {
                    region: region.id,
                    fade_in,
                    fade_out,
                });
            }
        }
    }
    out
}

/// **The regions of `after` that are pieces of one `before` holds**: new, on
/// the same lane, over time that one covered and reading what it read there --
/// with what is left of it under its own id. A cut moves nothing, so its pieces
/// overlap nothing they did not, and make no crossfade.
fn cut_pieces(before: &Multitrack, after: &Multitrack) -> HashSet<NodeId> {
    let held: HashMap<NodeId, &TakeLane> = every_take_lane(before).map(|l| (l.id, l)).collect();
    let mut out = HashSet::new();
    for lane in every_take_lane(after) {
        let Some(was) = held.get(&lane.id) else {
            continue;
        };
        out.extend((lane.pieces_of(was).into_iter()).flat_map(|(piece, of)| [piece, of]));
    }
    out
}

/// Every take lane of `multitrack`.
fn every_take_lane(multitrack: &Multitrack) -> impl Iterator<Item = &TakeLane> {
    multitrack
        .tracks
        .iter()
        .flat_map(|track| track.take_lanes.iter())
}

/// **A cut where nothing moved is not heard**, whichever way it arrived: a box
/// the report adds that begins where a box beside it ends, reading on from
/// where that one stops in the same source, is the other half of a cut, and
/// the edge the two share is a butt edge on both sides -- as
/// [`MultitrackIntent::SplitRegion`] leaves it. Without it the two halves of a
/// cut made in a window would each fade into the seam by the multitrack's
/// default, a dip in the middle of a recording nobody moved.
///
/// Only a box the report adds is a half: `before` is the take lane as the
/// multitrack held it, so two boxes that were already there and happen to
/// meet keep the fades they have. The halves in `cut` are the ones read as a
/// cut of a region the lane holds, whose fades that cut settled
/// ([`cut_half`]).
fn butt_cuts(regions: &mut [Region], before: &[Region], cut: &[NodeId]) {
    let is_new = |r: &Region| before.iter().all(|b| b.id != r.id);
    let reads_on = |a: &Region, b: &Region| {
        let (Some(sa), sta, _, false, ra) = window_of(a) else {
            return false;
        };
        let (Some(sb), stb, _, false, _) = window_of(b) else {
            return false;
        };
        sa == sb
            && (a.end().0 - b.position.0).abs() < 1e-9
            && (sta + a.length.get() * ra - stb).abs() < 1e-6
    };
    for i in 0..regions.len() {
        for j in 0..regions.len() {
            if i == j
                || cut.contains(&regions[j].id)
                || !(is_new(&regions[i]) || is_new(&regions[j]))
            {
                continue;
            }
            if reads_on(&regions[i], &regions[j]) {
                regions[i].fade_out = Some(Fade::of(Second(0.0)));
                regions[j].fade_in = Some(Fade::of(Second(0.0)));
            }
        }
    }
}

/// An id past everything the multitrack already names -- its tracks, its take lanes, its
/// regions, its markers **and its automations**, which share one id space
/// ([`super::ids`]).
///
/// The curves are in the count because they are in the space: a multitrack looks an
/// id up by number ([`Multitrack::automation`]) and does not ask what kind of
/// thing it expected, so handing out an id a curve already holds is how two
/// things come to answer to one name.
pub fn fresh_id(multitrack: &Multitrack) -> u64 {
    super::ids::fresh(multitrack)
}

/// A source id nothing is using -- neither this multitrack **nor whoever holds the
/// samples**.
///
/// Minted the way a region's id is: from what is there, so the same multitrack
/// answers the same way twice and a test can say what a join will be called.
///
/// **`taken` is not an optimization and leaving it out was a defect** *(found
/// 2026-09-12 by the user: a second join left an empty box)*. A source stops
/// being named by the multitrack the moment nothing windows it -- an undo, a box
/// deleted -- while the client still holds the buffer it made for it. Minted off
/// the multitrack alone, the next join hands back an id that already has samples
/// behind it, and the box is then a window onto **the previous join**: the
/// client sees an id it knows, makes nothing, and the box draws and plays
/// whatever that was. The multitrack cannot see the table, so the table says.
pub fn fresh_source(multitrack: &Multitrack, taken: &[SourceId]) -> SourceId {
    let used = multitrack
        .tracks
        .iter()
        .flat_map(|track| track.take_lanes.iter())
        .flat_map(|lane| lane.regions.iter())
        .filter_map(|region| window_of(region).0)
        .chain(taken.iter().copied())
        .map(|id| id.0)
        .max()
        .unwrap_or(0);
    SourceId(used + 1)
}

/// **What a join asks of the sources its boxes are over**, which whoever holds
/// them answers: this crate has their ids and not what is behind them.
pub struct Takes<'a> {
    /// The segments of a source that is itself a join, or `None` for a take.
    pub parts: &'a dyn Fn(SourceId) -> Option<Vec<Part>>,
    /// How many frames a take holds, where it is known.
    pub frames: &'a dyn Fn(SourceId) -> Option<u64>,
    /// Whether a source is a sequence of events, which has no samples.
    pub sequence: &'a dyn Fn(SourceId) -> bool,
}

impl Takes<'_> {
    /// Nothing is known of any source: each is a take of any length.
    pub const UNKNOWN: Takes<'static> = Takes {
        parts: &|_| None,
        frames: &|_| None,
        sequence: &|_| false,
    };
}

/// **What a `"join"` report means**: these boxes become one.
///
/// The one verb of the multitrack that cannot be read out of the picture it
/// leaves. A move, a trim, a split and a delete are all differences -- the
/// report is the multitrack and [`read`] says what changed -- but a join and a
/// "delete one, lengthen the other" leave a take lane holding exactly the same
/// thing, and a box in the report names **one** source and one start. So a join
/// is stated, and this is the statement.
///
/// Two answers, and which one it is depends on the material rather than on the
/// gesture:
///
/// - The boxes read **one run of one source, in order** -- the halves of a cut
///   put back -- so the join is a plain window over the whole of it, which is
///   what it always was. Nothing is minted: a source made of one span of one
///   take is a pseudobuffer that says nothing the take does not.
/// - They do not, which is the case a region **cannot state**: a region is one
///   window onto one source, so fragments in an order their source does not
///   have have no region that describes them. What is missing is the source, so
///   the join makes one ([`Location::Segments`]) and the box is then a plain
///   window onto it, from its zero, for the whole of it, read forwards.
///
/// **A part reads its span forwards, at the source's own speed.** A box that
/// does not -- read backwards, at another playrate, or around a loop -- has
/// no span to name, so it is **rendered** as it reads its window, and its
/// part is that render from its zero ([`super::render::for_join`]). Which
/// boxes those are is [`join_renders`]; whoever holds an engine renders
/// them and answers each render's source through `rendered`, and a box
/// `rendered` has no source for is refused. What the joined region carries
/// for every part (its transposition, its matrix) is the first box's, as
/// every other property of a join is, so a render takes none of it.
///
/// `rate` is frames per second on the shared axis: the parts of a join are
/// **frames**, which is what the server takes them in and what
/// [`SourceRef::range`] speaks, while a box's window is seconds.
///
/// The refusals are the cases a join is not, and they are returned rather
/// than dropped: a verb that does nothing and says nothing is indistinguishable
/// from one that does not work.
pub fn read_join(
    multitrack: &Multitrack,
    names: &[String],
    rate: f64,
    taken: &[SourceId],
    takes: &Takes<'_>,
    rendered: &dyn Fn(NodeId) -> Option<SourceId>,
) -> Result<Vec<MultitrackIntent>, &'static str> {
    let mut held: Vec<(NodeId, NodeId, &Region)> = Vec::new();
    for name in names {
        // **A box the hand is holding and the multitrack does not have is refused,
        // not dropped.** Joining the rest would leave that one where it is,
        // under the box that now spans over it -- and a verb that quietly acts
        // on less than it was given is the shape of every bug this seam has
        // produced.
        let found =
            name.parse::<u64>().ok().map(NodeId).and_then(|id| {
                lane_of_region(multitrack, id).map(|(lane, region)| (id, lane, region))
            });
        let Some(found) = found else {
            return Err("one of these boxes is not one the multitrack has");
        };
        held.push(found);
    }
    if held.len() < 2 {
        return Err("a join needs two boxes or more in hand");
    }
    if held.iter().any(|(_, lane, _)| *lane != held[0].1) {
        return Err("a join is one track's, and these boxes are on two");
    }
    held.sort_by(|a, b| {
        a.2.position
            .partial_cmp(&b.2.position)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // **What each box reads**, beside where it sits. A box that is not a window
    // onto samples has nothing a part could name.
    let mut spans = Vec::new();
    for (id, _, region) in &held {
        let (Some(source), start, _, looping, _) = window_of(region) else {
            return Err("one of these boxes is not a window onto samples");
        };
        // **What the box shows, not what its window claims.** A trim slides the
        // window's start and leaves its duration as the multitrack had it (`read`),
        // so after a left-hand trim or a split a window claims more of its
        // source than the box plays -- and a part built from that claim asked
        // the server for samples the take does not have, which refused the
        // whole stitch and left the joined box empty (found 2026-09-13). What
        // is heard is the box's length from its start, so that is the span.
        let shown = region.length.get();
        if shown <= 0.0 {
            return Err("one of these boxes reads nothing");
        }
        spans.push(JoinSpan {
            id: *id,
            source,
            start,
            shown,
            looping,
            region,
        });
    }
    // **Where two boxes meet is asked in samples**, at the view's rate: a
    // second is a double, and an end and the next start that land on one
    // sample may still differ in their last bit.
    let sample = |secs: f64| {
        if rate > 0.0 {
            (secs * rate).round_ties_even()
        } else {
            secs
        }
    };
    for pair in held.windows(2) {
        let (end, next) = (sample(pair[0].2.end().0), sample(pair[1].2.position.0));
        if next > end {
            return Err("there is a gap between these boxes, and a join cannot state silence yet");
        }
        if end > next {
            return Err("these boxes overlap, and a join cannot state a mix yet");
        }
    }
    let regions: Vec<NodeId> = held.iter().map(|(id, ..)| *id).collect();
    let into = regions[0];
    // **One run of one source, in order**: the join it always was. Each box
    // reads on from where the one before it stops, in the same direction
    // and at the same speed (`area::advanced` is how a cut moves the second
    // half's window), so the halves of a cut of a box read backwards or at
    // another playrate are a run as much as a cut of a plain one is.
    let frame = if rate > 0.0 { 0.5 / rate } else { f64::EPSILON };
    let one_run = spans.windows(2).all(|pair| {
        let (a, b) = (&pair[0], &pair[1]);
        let speed = a.region.rate();
        !a.looping
            && !b.looping
            && a.source == b.source
            && speed == b.region.rate()
            && a.region.keep_pitch == b.region.keep_pitch
            && (b.start - (a.start + a.shown * speed)).abs() <= frame * speed.abs().max(1.0)
    });
    if one_run {
        return Ok(vec![MultitrackIntent::JoinRegions {
            regions,
            into,
            content: None,
            source: None,
        }]);
    }
    // **Boxes over a sequence have no list of parts to become**: a source of
    // segments is one of samples, and a box over it would hold no note.
    if spans.iter().any(|span| (takes.sequence)(span.source)) {
        return Err("boxes of notes join only where each reads on from the one before");
    }
    let id = fresh_source(multitrack, taken);
    let frames = |secs: f64| (secs * rate).round().max(0.0) as u64;
    let mut parts = Vec::new();
    let last_span = spans.len() - 1;
    for (i, span) in spans.iter().enumerate() {
        let region = span.region;
        // **A seam is faded as the boxes on either side of it say, and no
        // more**: a box's fade at an edge the join makes inner -- its own, or
        // the multitrack's default where it states none -- is carried
        // into the part that edge begins or ends, and a box with none there
        // meets its neighbour butt to butt. The join's outer edges are the
        // joined box's own fades, which the edit gives it, and are not
        // repeated in the parts. Nothing is invented here: a fade the boxes
        // did not have is a fade nobody can see or change.
        //
        // **And in the shape it was drawn with**: the seam plays the edge's
        // own segment, so a curve bent on a box before the join is the curve
        // heard after it, and an equal-power edge stays equal power.
        let (own_in, own_out) = region.edges(&multitrack.defaults);
        let shape = |edge: &crate::multitrack::Edge| SeamShape::new(edge.shape, edge.curve);
        let fade_in = if i > 0 { frames(own_in.length) } else { 0 };
        let fade_out = if i < last_span {
            frames(own_out.length)
        } else {
            0
        };
        // **Flat, whatever the box windows.** A segment names a take and a
        // span of it, and a join is a new list of those -- never a list of
        // lists. A box over a join reads through to the takes that join is
        // made of, cut to what the box shows; built over the join itself, a
        // join of joins nested one source inside another until the server
        // refused it (found 2026-09-13: `sources are stitched more than 4
        // deep`).
        //
        // **A box a span cannot say is read from its render**: the render
        // is what the box played, from its first frame, as long as it shows.
        let mut segments = if span.reads_forwards() {
            segments_of(
                span.source,
                frames(span.start),
                frames(span.start + span.shown),
                takes,
            )?
        } else {
            let Some(render) = rendered(span.id) else {
                return Err("a box read backwards, at another speed or around a loop \
                     is joined by rendering it, and nothing here renders");
            };
            vec![take_part(render, 0, frames(span.shown))]
        };
        let last = segments.len() - 1;
        for (k, part) in segments.iter_mut().enumerate() {
            if k == 0 {
                part.fade_in = fade_in;
                part.fade_in_shape = if fade_in > 0 {
                    shape(&own_in)
                } else {
                    SeamShape::default()
                };
            }
            if k == last {
                part.fade_out = fade_out;
                part.fade_out_shape = if fade_out > 0 {
                    shape(&own_out)
                } else {
                    SeamShape::default()
                };
            }
        }
        parts.extend(segments);
    }
    let total: f64 = spans.iter().map(|span| span.shown).sum();
    Ok(vec![MultitrackIntent::JoinRegions {
        regions,
        into,
        content: Some(Content::window(Window {
            source: SourceRef {
                source: id,
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: total,
        })),
        source: Some(MintedSource {
            id,
            source: Source {
                location: Location::Segments { parts },
                lifetime: Lifetime::Session,
                generation: 0,
                // **Left unstated, and that is the honest answer.** How wide a
                // join is depends on the takes it is over, and this crate holds
                // source ids rather than sources: whoever has the samples fills
                // it in when it builds the join.
                channels: None,
                frames: Some(frames(total)),
                sample_rate: Some(rate),
                provenance: None,
                editing: None,
                stamp: None,
                extra: Default::default(),
            },
        }),
    }])
}

/// **The boxes a join over `names` renders before it is made**: those whose
/// reading no part can say ([`read_join`]), in the order they are shown --
/// none when the boxes are one run, which is a window again and renders
/// nothing. Refused for every reason the join itself would be, so nothing
/// is rendered for a join that would then be refused.
///
/// The join is read once here with a stand-in for every render, and the
/// edit it comes to is not kept: what is asked is only which boxes it asked
/// a render of.
pub fn join_renders(
    multitrack: &Multitrack,
    names: &[String],
    rate: f64,
    taken: &[SourceId],
    takes: &Takes<'_>,
) -> Result<Vec<NodeId>, &'static str> {
    let asked = std::cell::RefCell::new(Vec::new());
    read_join(multitrack, names, rate, taken, takes, &|id| {
        asked.borrow_mut().push(id);
        Some(SourceId(0))
    })?;
    Ok(asked.into_inner())
}

/// **One box of a join**: which region, what it is a window onto, from where,
/// how much of it shows and whether it wraps.
struct JoinSpan<'a> {
    id: NodeId,
    source: SourceId,
    start: f64,
    shown: f64,
    looping: bool,
    region: &'a Region,
}

impl JoinSpan<'_> {
    /// **Whether a part can say what the box reads**: its window forwards,
    /// at the source's own speed, and once.
    fn reads_forwards(&self) -> bool {
        !self.looping && self.region.rate() == 1.0
    }
}

/// **Frames `from`..`to` of the take `source`**, as one part with no fades.
fn take_part(source: SourceId, from: u64, to: u64) -> Part {
    Part {
        source: SourceRef {
            source,
            lifetime: Lifetime::Session,
            generation: 0,
            range: Some(Range {
                start: from,
                end: to,
            }),
        },
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: SeamShape::default(),
        fade_out_shape: SeamShape::default(),
        channels: None,
    }
}

/// **The segments frames `from`..`to` of `source` are**: one span of the
/// source itself when it is a take, or -- when it is a join `takes` knows --
/// the spans of the takes that join is made of that fall inside, each cut to
/// the span and keeping its own seam's fade only where that seam is kept.
///
/// Not recursive, and it does not need to be: a join's parts name takes, since
/// every join is made flat, so what this returns names takes too. A part that
/// states no range cannot be cut, and a span past the end of the join reads
/// nothing; both are refused rather than joined around.
fn segments_of(
    source: SourceId,
    from: u64,
    to: u64,
    takes: &Takes<'_>,
) -> Result<Vec<Part>, &'static str> {
    let Some(parts) = (takes.parts)(source) else {
        // **A box trimmed past the end of its take is refused here**, as an
        // edit with its reason, rather than minted into a source the server
        // then refuses to stitch -- which left the multitrack holding a joined box
        // over nothing (found 2026-09-13). A trim is not bounded by its take,
        // so this is the first place the two meet. One frame over is the
        // rounding of seconds to frames, and is cut rather than refused.
        let mut to = to;
        if let Some(length) = (takes.frames)(source)
            && to > length
        {
            if from >= length || to - length > 1 {
                return Err("one of these boxes reads past the end of its take");
            }
            to = length;
        }
        return Ok(vec![take_part(source, from, to)]);
    };
    let out = crate::parts::span(&parts, from, to, &crate::parts::Rates::SAME)
        .map_err(|_| "one of these boxes is a join whose parts do not say which frames they are")?;
    if out.is_empty() {
        return Err("one of these boxes reads past the end of the join it is a window onto");
    }
    Ok(out)
}

/// The take lane a region is on, and the region.
fn lane_of_region(multitrack: &Multitrack, region: NodeId) -> Option<(NodeId, &Region)> {
    multitrack.tracks.iter().find_map(|track| {
        track.take_lanes.iter().find_map(|lane| {
            lane.regions
                .iter()
                .find(|r| r.id == region)
                .map(|found| (lane.id, found))
        })
    })
}

/// **What each take lane now holds**, for the two changes a placement cannot state:
/// a region the report no longer names, and a box the multitrack has no region for.
fn lane_lists(
    multitrack: &Multitrack,
    rows: &[Row],
    seen: &HashSet<NodeId>,
    fresh: &[(NodeId, Placed)],
    mut next: u64,
    placed: &[Placed],
    reach_of: &dyn Fn(SourceId) -> Option<f64>,
) -> Vec<MultitrackIntent> {
    // the first box that names a region, as the list is read
    let mut reported: HashMap<u64, &Placed> = HashMap::new();
    for box_ in placed {
        if let Ok(id) = box_.name.parse() {
            reported.entry(id).or_insert(box_);
        }
    }
    let mut out = Vec::new();
    for row in rows {
        let Some(lane) = multitrack.track(row.track).and_then(active_take_lane) else {
            continue;
        };
        // **A box over samples nobody resolved is not invented**: the document
        // would name a source that cannot be opened, and a multitrack that will not
        // reopen is worse than a box that did not stick. Dropped here rather
        // than while building, so a take lane that gained only such boxes is not
        // rewritten to say nothing. The second half of a cut invents nothing
        // whatever the report says of its source: it reads what its region
        // reads, and a sequence is in no buffer a report could name.
        let added: Vec<&Placed> = fresh
            .iter()
            .filter(|(id, box_)| {
                *id == lane.id && (box_.source.is_some() || half_of(lane, box_).is_some())
            })
            .map(|(_, box_)| box_)
            .collect();
        let gone = lane.regions.iter().any(|r| !seen.contains(&r.id));
        if added.is_empty() && !gone {
            continue;
        }
        // **A kept region is kept as the report left it**, not as the multitrack
        // still holds it. A take lane stated whole is stated *last*, so a clone of
        // what the multitrack says would undo the trim and the move the same report
        // asked for a moment earlier -- which is what made a split leave its
        // first half at full length, playing over the second.
        let mut regions: Vec<Region> = lane
            .regions
            .iter()
            .filter(|r| seen.contains(&r.id))
            .map(|region| {
                let mut region = region.clone();
                if let Some(box_) = reported.get(&region.id.0) {
                    region.position = box_.position;
                    region.length = box_.length;
                    if let Content::Window { window, .. } = &mut region.content {
                        window.start = box_.start;
                    }
                }
                region
            })
            .collect();
        // the halves whose fades the cut they are of settled
        let mut cut: Vec<NodeId> = Vec::new();
        for box_ in added {
            if let Some(tail) = cut_half(lane, &mut regions, box_, &mut next, &multitrack.defaults)
            {
                cut.push(tail.id);
                regions.push(tail);
                continue;
            }
            let Some(source) = box_.source else { continue };
            regions.push(Region::new(
                NodeId(next),
                box_.position,
                box_.length,
                Content::Window {
                    window: crate::multitrack::Window {
                        source: crate::SourceRef {
                            source,
                            lifetime: crate::Lifetime::Session,
                            generation: 0,
                            range: None,
                        },
                        start: box_.start,
                        // What the window reaches, not what the box shows: a
                        // box a hand made can be pulled out to its whole source.
                        duration: reach_of(source)
                            .filter(|secs| *secs > 0.0)
                            .unwrap_or(box_.content),
                    },
                    playrate: 1.0,
                    args: crate::Opaque::none(),
                    // A box a hand made does not loop: looping is what a box
                    // longer than its source means, and a new one is exactly
                    // as long as what it was given.
                    looping: false,
                },
            ));
            next += 1;
        }
        butt_cuts(&mut regions, &lane.regions, &cut);
        out.push(MultitrackIntent::SetTakeLane {
            take_lane: lane.id,
            regions,
        });
    }
    out
}

/// **The region of `lane` that `box_` says it was cut from**, by its name: a
/// window names the second half after the box it cut (`"12 2"`).
fn half_of<'a>(lane: &'a TakeLane, box_: &Placed) -> Option<&'a Region> {
    let (origin, _) = box_.name.split_once(' ')?;
    let origin = NodeId(origin.parse().ok()?);
    lane.regions.iter().find(|r| r.id == origin)
}

/// **The other half of a cut a hand made**, as the region it was cut from:
/// `None` unless `box_` is one.
///
/// A window cuts a box by duplicating it and naming the copy after it
/// (`"12 2"` for a cut of region 12), and the report says the two halves as a
/// shortened box and a new one. Read as a box a hand made, the second half
/// would be a bare window onto the source and lose everything the region it
/// came from carried: its curves, its fade out, its layer, whether it is
/// muted. So a new box whose name starts with the id of a region of this take
/// lane, and that begins where that region's reported box now ends, reading on
/// from it in the same source, is that region's second half: the region,
/// placed where the box is, with each curve cut at the seam
/// ([`super::nodes::cut_points`], the cut a note's split and
/// [`MultitrackIntent::SplitRegion`] make) and its second half under an id of
/// its own; and the first half keeps its side of each curve. The fades of both
/// are any cut's ([`edit::cut_fades`]).
fn cut_half(
    lane: &TakeLane,
    regions: &mut [Region],
    box_: &Placed,
    next: &mut u64,
    defaults: &crate::multitrack::Defaults,
) -> Option<Region> {
    let was = half_of(lane, box_)?;
    let head = regions.iter_mut().find(|r| r.id == was.id)?;
    let (Some(source), start, _, _, rate) = window_of(head) else {
        return None;
    };
    // a report that names no source is of a box over what is in no buffer,
    // and its region says what that is
    let reads_on = box_.source.is_none_or(|said| said == source)
        && (head.end().0 - box_.position.0).abs() < 1e-9
        && (start + head.length.get() * rate - box_.start).abs() < 1e-6
        && head.position == was.position;
    if !reads_on {
        return None;
    }
    let seam = (box_.position - was.position).0;
    let mut tail = was.clone();
    tail.id = NodeId(*next);
    *next += 1;
    tail.position = box_.position;
    tail.length = box_.length;
    [(head.fade_in, head.fade_out), (tail.fade_in, tail.fade_out)] =
        edit::cut_fades(was, seam, defaults);
    if let Content::Window { window, .. } = &mut tail.content {
        window.start = box_.start;
    }
    for (kept, (curve, original)) in head
        .automation
        .iter_mut()
        .zip(tail.automation.iter_mut().zip(&was.automation))
    {
        curve.id = NodeId(*next);
        *next += 1;
        if original.points.is_empty() {
            continue;
        }
        let (before, after) = super::nodes::cut_points(&original.points, seam);
        kept.points = before;
        curve.points = after;
    }
    Some(tail)
}

/// The take lane a track plays, which is the one a row draws.
pub fn active_take_lane(track: &Track) -> Option<&TakeLane> {
    track
        .active_take_lane()
        .or_else(|| track.take_lanes.first())
}

/// The fader a track is at: its own field, falling back to the key an older
/// multitrack carried it under (see [`LEVEL`]).
pub fn level_of(track: &Track) -> f64 {
    if track.level != 1.0 {
        return track.level;
    }
    track
        .config
        .0
        .get(LEVEL)
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(1.0)
}

/// Puts a track's fader at `level`, in its own field. What an older multitrack
/// carried in the table goes, since leaving it would be two answers to one
/// question ([`level_of`]).
pub(super) fn set_level(track: &mut Track, level: f64) {
    track.level = level;
    if let Some(table) = track.config.0.as_object_mut() {
        table.remove(LEVEL);
    }
}

/// **The same content, over the part of the source the report names** -- the
/// window slid to the reported `start`, looping as the report says, and every
/// other field of it untouched.
///
/// A region whose content is not a window (a fill this build does not know)
/// is handed back unchanged: there is no window to slide, and inventing one would replace what
/// the box actually holds.
fn rewound_content(region: &Region, box_: &Placed) -> Content {
    let mut content = region.content.clone();
    if let Content::Window { window, .. } = &mut content {
        window.start = box_.start;
    }
    content
}

/// The samples a region is a window onto, where it opens, how much there is,
/// and whether the window wraps.
fn window_of(region: &Region) -> (Option<SourceId>, f64, f64, bool, f64) {
    let Content::Window {
        window,
        looping,
        playrate,
        ..
    } = &region.content
    else {
        return (None, 0.0, 0.0, false, 1.0);
    };
    (
        Some(window.source.source),
        window.start,
        window.duration,
        *looping,
        *playrate,
    )
}

/// **Every region by its id**, with the track and the take lane it is on.
fn held_by_id(multitrack: &Multitrack) -> HashMap<NodeId, (&Track, &TakeLane, &Region)> {
    let mut out = HashMap::new();
    for track in &multitrack.tracks {
        for lane in &track.take_lanes {
            for region in &lane.regions {
                out.entry(region.id).or_insert((track, lane, region));
            }
        }
    }
    out
}

/// The region `intent` places, when that is what it does.
fn placed_by(intent: &MultitrackIntent) -> Option<NodeId> {
    match intent {
        MultitrackIntent::PlaceRegion { region, .. } => Some(*region),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::{Automation, Track};

    /// A multitrack of one track with one box on it, a track automation and a box
    /// envelope.
    fn multitrack() -> Multitrack {
        let mut region = Region::new(
            NodeId(3),
            Second(0.0),
            Second(4.0),
            Content::Unknown(serde_json::Value::Null),
        );
        region.automation.push(curve_at(NodeId(5), 0.25));
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0].regions.push(region);
        track.automation.push(curve_at(NodeId(4), 0.5));
        let mut multitrack = Multitrack::default();
        multitrack.tracks.push(track);
        multitrack
    }

    fn curve_at(id: NodeId, value: f64) -> Automation<Second> {
        let mut a = Automation::new(id, Opaque::none());
        a.name = Some(format!("curve {}", id.0));
        a.points = vec![Point {
            at: Second(0.0),
            value,
            data: Opaque::none(),
        }];
        a
    }

    /// **The same curve in two places, handed out by two calls** -- a track's is
    /// a row of its own, a region's a layer inside its box, and a caller draws
    /// them somewhere different, so it never has to tell them apart.
    #[test]
    fn a_track_curve_is_a_row_and_a_region_curve_is_a_layer() {
        let multitrack = multitrack();
        let rows = curves(&multitrack);
        let layers = layers(&multitrack);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].automation, NodeId(4));
        assert_eq!(rows[0].owner, NodeId(1), "the track it is under");
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].owner, NodeId(3), "the box it is inside");
        assert_eq!(rows[0].label, "curve 4");
    }

    /// A curve with no name is still addressable: the label falls back to
    /// something a header can draw, and the identity stays the id.
    #[test]
    fn a_nameless_curve_is_labelled_by_its_id() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].automation[0].name = None;
        assert_eq!(curves(&multitrack)[0].label, "automation 4");
    }

    /// **What a report of the points means**: one edit per curve that actually
    /// moved, and nothing at all for a hand that looked without editing.
    #[test]
    fn the_points_report_is_read_as_the_difference() {
        let multitrack = multitrack();
        let same: Vec<Curved> = curves(&multitrack)
            .into_iter()
            .chain(layers(&multitrack))
            .map(|c| Curved {
                name: c.automation.0.to_string(),
                points: c.points,
            })
            .collect();
        assert!(read_points(&multitrack, &same).is_empty(), "nothing moved");

        let mut moved = same.clone();
        moved[0].points[0].value = 0.9;
        let intents = read_points(&multitrack, &moved);
        assert_eq!(intents.len(), 1, "the one that moved");
        assert!(matches!(
            &intents[0],
            MultitrackIntent::SetAutomation { automation, points }
                if *automation == NodeId(4) && points[0].value == 0.9
        ));
    }

    /// **A trim of the left edge slides the window over the source.** That is
    /// what makes an edge drag a trim and not a squeeze, so a report whose
    /// `start` moved is saying the box reads from somewhere else now -- and
    /// dropping it left the picture and the document disagreeing about which
    /// samples a box is over, which is heard as both halves of a split playing
    /// the beginning.
    #[test]
    fn a_report_that_moved_the_window_says_what_the_box_now_reads() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].take_lanes[0].regions[0].content =
            Content::window(crate::multitrack::Window {
                source: crate::SourceRef {
                    source: crate::SourceId(1),
                    lifetime: crate::Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: 8.0,
            });
        let held = boxes(&multitrack)[0].clone();
        let placed = |start: f64| Placed {
            name: held.region.0.to_string(),
            row: held.row,
            position: held.position,
            length: held.length,
            start,
            content: held.content,
            source: held.source,
        };
        // What is already true is no edit at all.
        let out = read(
            &multitrack,
            &[placed(0.0)],
            fresh_id(&multitrack),
            &|_| None,
            &Default::default(),
        );
        assert!(out.is_empty(), "nothing moved: {out:?}");

        // The window slid: the box reads from two seconds in.
        let out = read(
            &multitrack,
            &[placed(2.0)],
            fresh_id(&multitrack),
            &|_| None,
            &Default::default(),
        );
        let [MultitrackIntent::TrimRegion { content, .. }] = &out[..] else {
            panic!("one trim, carrying what it now reads: {out:?}");
        };
        let Some(Content::Window { window, .. }) = content else {
            panic!("the window, slid");
        };
        assert_eq!(window.start, 2.0);
        assert_eq!(window.duration, 8.0, "and nothing else");
    }

    /// **A box moved is placed, and not trimmed**, where its length is said
    /// back with the rounding of a view's arithmetic.
    #[test]
    fn a_box_moved_by_a_view_that_rounds_is_placed() {
        let mut multitrack = multitrack();
        let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        region.position = Second(9.009_895_8);
        region.length = Second(0.96);
        let held = boxes(&multitrack)[0].clone();
        let end = 9.009_895_8_f64 + 0.96;
        let length = end - 9.009_895_8;
        assert_ne!(length, 0.96, "the arithmetic rounds");
        let out = read(
            &multitrack,
            &[Placed {
                name: held.region.0.to_string(),
                row: held.row,
                position: Second(12.0),
                length: Second(length),
                start: 0.0,
                content: 0.0,
                source: None,
            }],
            fresh_id(&multitrack),
            &|_| None,
            &Default::default(),
        );
        assert!(
            matches!(&out[..], [MultitrackIntent::PlaceRegion { .. }]),
            "{out:?}"
        );
    }

    /// **A box a hand made is a window onto its whole source** (decided
    /// 2026-09-13). The box shows two seconds of an eight-second take; its
    /// window reaches all eight, so pulling an edge out later shows the rest.
    /// A caller that does not know the source's length writes what the box
    /// shows, as before.
    #[test]
    fn a_new_box_windows_its_whole_source() {
        let multitrack = multitrack();
        let held = boxes(&multitrack)[0].clone();
        let made = Placed {
            name: "new".into(),
            row: held.row,
            position: Second(4.0),
            length: Second(2.0),
            start: 1.0,
            content: 2.0,
            source: Some(crate::SourceId(1)),
        };
        let window_of_new = |out: &[MultitrackIntent]| {
            out.iter()
                .find_map(|intent| match intent {
                    MultitrackIntent::SetTakeLane { regions, .. } => regions
                        .iter()
                        .find(|r| r.position == Second(4.0))
                        .and_then(|r| r.content.as_window().cloned()),
                    _ => None,
                })
                .expect("the new box, windowing its source")
        };
        let known = read(
            &multitrack,
            std::slice::from_ref(&made),
            fresh_id(&multitrack),
            &|s| (s == crate::SourceId(1)).then_some(8.0),
            &Default::default(),
        );
        let window = window_of_new(&known);
        assert_eq!((window.start, window.duration), (1.0, 8.0));

        let unknown = read(
            &multitrack,
            &[made],
            fresh_id(&multitrack),
            &|_| None,
            &Default::default(),
        );
        assert_eq!(window_of_new(&unknown).duration, 2.0);
    }

    /// **A cut made in a window keeps what the region carried, on both
    /// halves**: the second half is the region it was cut from, with its fade
    /// out, its layer and its curves, each curve cut at the seam so that every
    /// instant reads what the whole read there; and each curve of the second
    /// half has an id of its own.
    #[test]
    fn a_cut_made_in_a_window_keeps_the_region_s_curves_on_both_halves() {
        use crate::multitrack::nodes::value_at;
        let mut multitrack = multitrack();
        let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        region.content = Content::window(crate::multitrack::Window {
            source: crate::SourceRef {
                source: crate::SourceId(1),
                lifetime: crate::Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 8.0,
        });
        region.layer = 2;
        region.fade_out = Some(Fade::of(Second(0.5)));
        let mut gain = Automation::new(NodeId(40), Opaque(json!({"port": "gain"})));
        gain.points = [(0.0, 0.0), (1.0, 1.0), (3.0, 0.5)]
            .into_iter()
            .map(|(at, value)| Point {
                at: Second(at),
                value,
                data: Opaque(json!({"shape": 1})),
            })
            .collect();
        region.automation = vec![gain.clone()];
        let id = region.id;
        let held = boxes(&multitrack)[0].clone();
        let same = |name: String, at: f64, len: f64, start: f64| Placed {
            name,
            row: held.row,
            position: Second(at),
            length: Second(len),
            start,
            content: len,
            source: held.source,
        };
        let out = read(
            &multitrack,
            &[
                same(id.0.to_string(), 0.0, 2.0, 0.0),
                same(format!("{} 2", id.0), 2.0, 2.0, 2.0),
            ],
            fresh_id(&multitrack),
            &|_| None,
            &Default::default(),
        );
        for intent in &out {
            let done = crate::multitrack::edit::apply(
                &mut multitrack,
                intent,
                &Default::default(),
                &Default::default(),
            );
            assert!(done.reason.is_none(), "{intent:?}: {:?}", done.reason);
        }
        let lane = &multitrack.tracks[0].take_lanes[0];
        let head = lane.region(id).expect("the half that stayed");
        let tail = lane
            .regions
            .iter()
            .find(|r| r.id != id)
            .expect("the half that was made");
        assert_eq!(tail.layer, 2);
        assert_eq!(tail.fade_out, Some(Fade::of(Second(0.5))));
        assert_eq!(tail.automation.len(), 1);
        assert_ne!(tail.automation[0].id, head.automation[0].id);
        for step in 0..=40 {
            let t = f64::from(step) * 0.1;
            let heard = if t < 2.0 {
                value_at(&head.automation[0].points, Second(t))
            } else {
                value_at(&tail.automation[0].points, Second(t - 2.0))
            };
            assert!(
                (heard - value_at(&gain.points, Second(t))).abs() < 1e-9,
                "at {t}"
            );
        }
        assert!(
            super::super::ids::repair(&mut multitrack.clone()).is_empty(),
            "every id names one thing"
        );
    }

    /// **A cut names no source where there is no buffer to name it by**: a box
    /// over a sequence is cut in two all the same, the second half reading on
    /// where the first ends, and a looping one goes on looping. A new box that
    /// is no half of a cut and names nothing is still not invented.
    #[test]
    fn a_cut_of_a_box_in_no_buffer_keeps_both_halves() {
        for looping in [false, true] {
            let mut multitrack = multitrack();
            let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
            region.content = Content::window(crate::multitrack::Window {
                source: crate::SourceRef {
                    source: crate::SourceId(7),
                    lifetime: crate::Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.5,
                duration: 8.0,
            });
            if let Content::Window { looping: held, .. } = &mut region.content {
                *held = looping;
            }
            let held = boxes(&multitrack)[0].clone();
            let same = |name: &str, at: f64, start: f64| Placed {
                name: name.into(),
                row: held.row,
                position: Second(at),
                length: Second(2.0),
                start,
                content: 2.0,
                source: None,
            };
            let out = read(
                &multitrack,
                &[
                    same("3", 0.0, 0.5),
                    same("3 2", 2.0, 2.5),
                    same("stray", 6.0, 0.0),
                ],
                fresh_id(&multitrack),
                &|_| None,
                &Default::default(),
            );
            for intent in &out {
                crate::multitrack::edit::apply(
                    &mut multitrack,
                    intent,
                    &Default::default(),
                    &Default::default(),
                );
            }
            let regions = &multitrack.tracks[0].take_lanes[0].regions;
            assert_eq!(regions.len(), 2, "looping {looping}");
            let tail = regions.iter().find(|r| r.id != NodeId(3)).expect("a tail");
            assert_eq!((tail.position, tail.length), (Second(2.0), Second(2.0)));
            let (source, start, _, loops, _) = window_of(tail);
            assert_eq!(
                (source, start, loops),
                (Some(crate::SourceId(7)), 2.5, looping)
            );
        }
    }

    /// **A take lane stated whole is stated as the report left it**, not as the
    /// multitrack still holds it.
    ///
    /// A take lane's whole list is the *last* intent a report produces, so a clone
    /// of what the multitrack says undoes the trim and the move the same report
    /// asked for a moment earlier. That is what made a split leave its first
    /// half at full length, playing over the second -- the picture was right and
    /// the document was not.
    ///
    /// Found by use 2026-09-10.
    #[test]
    fn a_split_leaves_the_first_half_short() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].take_lanes[0].regions[0].content =
            Content::window(crate::multitrack::Window {
                source: crate::SourceRef {
                    source: crate::SourceId(1),
                    lifetime: crate::Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: 8.0,
            });
        let held = boxes(&multitrack)[0].clone();
        let same = |name: &str, at: f64, len: f64, start: f64| Placed {
            name: name.into(),
            row: held.row,
            position: Second(at),
            length: Second(len),
            start,
            content: len,
            source: held.source,
        };
        // The report a split sends: the original shortened, and a tail beside
        // it under a name that is no region's id.
        let out = read(
            &multitrack,
            &[same("3", 0.0, 2.0, 0.0), same("3 2", 2.0, 2.0, 2.0)],
            fresh_id(&multitrack),
            &|_| None,
            &Default::default(),
        );
        for intent in &out {
            crate::multitrack::edit::apply(
                &mut multitrack,
                intent,
                &Default::default(),
                &Default::default(),
            );
        }
        let lane = &multitrack.tracks[0].take_lanes[0];
        assert_eq!(
            lane.regions.len(),
            2,
            "the half that stayed and the new one"
        );
        let first = lane
            .regions
            .iter()
            .find(|r| r.id == NodeId(3))
            .expect("the original");
        assert_eq!(
            first.length,
            Second(2.0),
            "shortened, and it stayed shortened"
        );
        let tail = lane
            .regions
            .iter()
            .find(|r| r.id != NodeId(3))
            .expect("the tail");
        assert_eq!(tail.position, Second(2.0));
        assert_eq!(tail.content.as_window().map(|w| w.start), Some(2.0));
        // **And the cut is not heard**: the two edges it made are butt edges,
        // and the outer ones keep the multitrack's default.
        let defaults = &multitrack.defaults;
        assert_eq!(
            first.fades(defaults),
            (crate::multitrack::DEFAULT_FADE, 0.0)
        );
        assert_eq!(tail.fades(defaults), (0.0, crate::multitrack::DEFAULT_FADE));
    }

    /// **A box's fade envelope comes back as its fades**: a report that moved
    /// the corner of its top is the region's fade in at that length, the side
    /// it did not touch stays as the region states it (here, the multitrack's
    /// default), and a report that moved nothing is no edit.
    #[test]
    fn a_fade_envelope_report_is_the_regions_fades() {
        let multitrack = multitrack();
        let region = multitrack.tracks[0].take_lanes[0].regions[0].clone();
        let name = format!("{FADE_LAYER}{}", region.id.0);
        let mut points = fade_points(
            &multitrack.tracks[0].take_lanes[0],
            &region,
            &multitrack.defaults,
        );
        let same = read_points(
            &multitrack,
            &[Curved {
                name: name.clone(),
                points: points.clone(),
            }],
        );
        assert!(same.is_empty(), "a look is not an edit: {same:?}");

        points[1].at = Second(0.5);
        let moved = read_points(&multitrack, &[Curved { name, points }]);
        let [
            MultitrackIntent::FadeRegion {
                region: id,
                fade_in,
                fade_out,
            },
        ] = moved.as_slice()
        else {
            panic!("one fade edit: {moved:?}");
        };
        assert_eq!(*id, region.id);
        assert_eq!(fade_in.as_ref().map(|f| f.length), Some(Second(0.5)));
        assert_eq!(
            fade_in.as_ref().map(|f| f.shape),
            Some(clausters_core::math::envshape::SHAPE_WELCH),
            "the shape it had"
        );
        assert_eq!(*fade_out, region.fade_out, "the side nobody touched");
    }

    /// **A curve holds an id like anything else does.** `fresh_id` answers
    /// with an id past everything the multitrack names, and a multitrack looks one up by
    /// number without asking what kind of thing it expected -- so a count that
    /// skipped the automations would hand out an id a curve already had.
    ///
    /// Found 2026-09-09 while adding a track from the header: the new track was
    /// minted onto the track curve's id.
    #[test]
    fn a_fresh_id_is_past_the_curves_too() {
        let multitrack = multitrack();
        // Track 1, take lane 2, region 3, the track curve 4, the box envelope 5.
        assert_eq!(fresh_id(&multitrack), 6);
    }

    /// **A header's automation toggle opens a lane, and automates
    /// nothing**: on a track with no curve it makes the gain curve with no
    /// points, drawn as a resting line at the track's level, never at unity.
    /// The line carried back unmoved is no edit; a point put on it writes
    /// the curve, which then drives the track.
    #[test]
    fn a_header_s_toggle_opens_a_resting_gain_lane_at_the_track_s_level() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].automation.clear();
        multitrack.tracks[0].level = 0.36;
        let shown = Strip {
            name: "1".into(),
            curves: true,
        };
        for intent in read_rows(&multitrack, &[shown]) {
            assert!(
                edit::apply(
                    &mut multitrack,
                    &intent,
                    &Against::unstated(),
                    &Rules::none()
                )
                .applied
            );
        }
        let curve = &multitrack.tracks[0].automation[0];
        assert!(curve.visible && curve.points.is_empty());
        let gain = super::super::parameters::Parameter::strip(
            crate::multitrack::effects::ChainOwner::Track(NodeId(1)),
            "gain",
        );
        assert!(multitrack.curve_of(&gain).is_none(), "nothing automated");
        let drawn = curves(&multitrack).remove(0);
        assert!(drawn.resting);
        assert!(drawn.points.iter().all(|p| p.value == 0.36));
        let name = drawn.automation.0.to_string();
        let back = Curved {
            name: name.clone(),
            points: drawn.points.clone(),
        };
        assert!(read_points(&multitrack, &[back]).is_empty(), "looked at");
        let mut points = drawn.points.clone();
        points[1].value = 0.8;
        let moved = read_points(&multitrack, &[Curved { name, points }]);
        assert_eq!(moved.len(), 1, "a hand on the line writes the curve");
        for intent in &moved {
            assert!(
                edit::apply(
                    &mut multitrack,
                    intent,
                    &Against::unstated(),
                    &Rules::none()
                )
                .applied
            );
        }
        assert!(
            multitrack.curve_of(&gain).is_some(),
            "and it drives the track"
        );
    }

    /// **A rows report is the tracks, whole.** A name that is an id is that
    /// track; one that is not is a track a hand made; a track the report does
    /// not name is gone, and its boxes with it. All of it is one `SetTracks`,
    /// because the tracks are one list and a hand did one thing to it.
    #[test]
    fn the_rows_report_states_the_tracks_and_a_new_name_makes_one() {
        let multitrack = multitrack();
        let held = Strip {
            name: "1".into(),
            // What this multitrack's own row reports: its curve is not visible.
            curves: false,
        };
        // What is already true is no edit at all.
        assert!(read_rows(&multitrack, std::slice::from_ref(&held)).is_empty());

        // A name that is no track's id is a track a hand added -- with a take lane,
        // since a track that could hold nothing is not one -- and the ids come
        // from the multitrack's own counter.
        let out = read_rows(
            &multitrack,
            &[
                held.clone(),
                Strip {
                    name: "new".into(),
                    ..held.clone()
                },
            ],
        );
        let [MultitrackIntent::SetTracks { tracks }] = &out[..] else {
            panic!("one statement: {out:?}");
        };
        assert_eq!(tracks.len(), 2);
        assert_eq!(
            tracks[1].id,
            NodeId(6),
            "past everything the multitrack names"
        );
        assert_eq!(tracks[1].take_lanes.len(), 1, "and it can hold a box");

        // A track the report leaves out is gone, and it takes its boxes.
        let out = read_rows(&multitrack, &[]);
        let [MultitrackIntent::SetTracks { tracks }] = &out[..] else {
            panic!("one statement: {out:?}");
        };
        assert!(tracks.is_empty());
    }

    /// **A track deleted takes the bus it alone played with it**, and the sends
    /// to it; one an effect listens to stays.
    #[test]
    fn a_group_deleted_leaves_no_bus_that_nothing_uses() {
        use crate::multitrack::routing::{Send, sum_on};
        let (group, bus) = (NodeId(50), NodeId(51));
        let mut multitrack = multitrack();
        let mut folder = Track::new(group, NodeId(52));
        folder.children = vec![NodeId(1)];
        multitrack.tracks.insert(0, folder);
        sum_on(&mut multitrack.tracks, &mut multitrack.buses, group, bus);
        let left = [Strip {
            name: "1".into(),
            curves: false,
        }];
        let out = read_rows(&multitrack, &left);
        assert!(
            matches!(&out[..], [MultitrackIntent::SetTracks { .. }, MultitrackIntent::SetBuses { buses }] if buses.is_empty()),
            "{out:?}"
        );
        // an effect of the master that listens to it is a use of it
        let mut listened = multitrack.clone();
        let mut effect = crate::multitrack::Effect::new(1, "duck");
        effect.sidechain = Some(bus);
        listened.master.effects.push(effect);
        let out = read_rows(&listened, &left);
        assert!(matches!(&out[..], [MultitrackIntent::SetTracks { .. }]));
        let one = multitrack.tracks.iter_mut().find(|t| t.id == NodeId(1));
        one.expect("there").sends.push(Send::new(1, bus));
        // and what sent to it sends nowhere: there is nothing to hear it by
        let out = read_rows(&multitrack, &left);
        let [
            MultitrackIntent::SetTracks { tracks },
            MultitrackIntent::SetBuses { buses },
        ] = &out[..]
        else {
            panic!("the bus goes: {out:?}");
        };
        assert!(buses.is_empty() && tracks[0].sends.is_empty(), "{out:?}");
    }

    /// **A bus made is called by a number none is called by**, and one a script
    /// left unnamed by its place.
    #[test]
    fn a_bus_made_has_a_name_of_its_own() {
        let mut buses = vec![
            Bus::new(NodeId(1), 2),
            Bus::new(NodeId(2), 2).named("Bus 3"),
        ];
        assert_eq!(bus_label(&buses, 0), "Bus 1");
        assert_eq!(fresh_bus_name(&buses), "Bus 2");
        buses.push(Bus::new(NodeId(3), 2).named("Bus 2"));
        assert_eq!(fresh_bus_name(&buses), "Bus 4");
    }

    /// **The label is not read.** A row's label is a made-up `Track N` where
    /// the track has no name of its own, so believing the report would write
    /// that string into the document the first time anything else moved.
    #[test]
    fn a_rows_label_is_drawn_and_never_written_back() {
        let multitrack = multitrack();
        let out = read_rows(
            &multitrack,
            &[Strip {
                name: "1".into(),
                curves: false,
            }],
        );
        assert!(out.is_empty(), "the picture's own label is not a change");
        assert_eq!(
            rows(&multitrack)[0].label,
            "Track 1",
            "which is what it draws"
        );
        assert!(multitrack.tracks[0].name.is_none(), "and not what it holds");
    }

    /// **Tracks a hand adds are numbered one after another**, past the
    /// rows already called `Track N`, and never by the ids they are minted
    /// under (a track and its take lane take two).
    #[test]
    fn tracks_added_one_after_another_are_numbered_so() {
        let strip = |name: &str| Strip {
            name: name.into(),
            curves: false,
        };
        let mut multitrack = Multitrack::default();
        let names = |multitrack: &Multitrack| -> Vec<String> {
            rows(multitrack).into_iter().map(|r| r.label).collect()
        };
        for added in 1..=3 {
            let mut report: Vec<Strip> = multitrack
                .tracks
                .iter()
                .map(|t| strip(&t.id.0.to_string()))
                .collect();
            report.push(strip(&format!("new {added}")));
            for intent in read_rows(&multitrack, &report) {
                crate::multitrack::handle::apply(&mut multitrack, &intent, true);
            }
        }
        assert_eq!(names(&multitrack), ["Track 1", "Track 2", "Track 3"]);
        // one that has no name keeps its row's number taken
        let mut multitrack = self::multitrack();
        let report = [strip("1"), strip("new")];
        let [MultitrackIntent::SetTracks { tracks }] = &read_rows(&multitrack, &report)[..] else {
            panic!("one edit of the tracks");
        };
        assert_eq!(tracks[1].name.as_deref(), Some("Track 2"));
        multitrack.tracks = tracks.clone();
        assert_eq!(names(&multitrack), ["Track 1", "Track 2"]);
    }

    /// A name that is no automation's id is dropped rather than minted: a
    /// curve is declared by whoever holds the multitrack.
    #[test]
    fn a_curve_the_multitrack_never_declared_is_not_made_by_dragging_it() {
        let multitrack = multitrack();
        let stray = vec![Curved {
            name: "hello".into(),
            points: vec![Point {
                at: Second(0.0),
                value: 1.0,
                data: Opaque::none(),
            }],
        }];
        assert!(read_points(&multitrack, &stray).is_empty());
    }

    /// **A number compares by value, not by spelling.** A page writes `0.0` as
    /// `0` and a script writes it as `0.0`; a curve reported back exactly as it
    /// was drawn is no edit in either.
    #[test]
    fn a_point_s_data_compares_by_what_it_says() {
        let mut multitrack = Multitrack::default();
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut curve = Automation::new(NodeId(4), Opaque::none());
        curve.points = vec![Point {
            at: Second(0.0),
            value: 0.0,
            data: Opaque(serde_json::json!({ "shape": 1, "curve": 0.0 })),
        }];
        track.automation.push(curve);
        multitrack.tracks.push(track);

        let spelled = vec![Curved {
            name: "4".into(),
            points: vec![Point {
                at: Second(0.0),
                value: 0.0,
                data: Opaque(serde_json::json!({ "shape": 1.0, "curve": 0 })),
            }],
        }];
        assert!(read_points(&multitrack, &spelled).is_empty());

        let moved = vec![Curved {
            name: "4".into(),
            points: vec![Point {
                at: Second(0.0),
                value: 0.0,
                data: Opaque(serde_json::json!({ "shape": 1, "curve": 0.5 })),
            }],
        }];
        assert_eq!(read_points(&multitrack, &moved).len(), 1);
    }

    /// **The top of a box's fade envelope is the region's level**: drawn at
    /// it, and a report whose top moved sets it, the two corners together. A
    /// level above unity is drawn at the top, and a fade edited under it
    /// leaves it as it is.
    #[test]
    fn the_top_of_the_fade_envelope_is_the_region_s_level() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].take_lanes[0].regions[0].level = 0.5;
        let region = multitrack.tracks[0].take_lanes[0].regions[0].clone();
        let name = format!("{FADE_LAYER}{}", region.id.0);
        let lane = multitrack.tracks[0].take_lanes[0].clone();
        let mut points = fade_points(&lane, &region, &multitrack.defaults);
        assert_eq!((points[1].value, points[2].value), (0.5, 0.5));
        points[1].value = 0.25;
        points[2].value = 0.25;
        let read = read_points(
            &multitrack,
            &[Curved {
                name: name.clone(),
                points,
            }],
        );
        assert_eq!(
            read,
            vec![MultitrackIntent::SetParameters {
                values: [(
                    Parameter::strip(ChainOwner::Region(region.id), mixer::GAIN),
                    Some(0.25)
                )]
                .into()
            }]
        );
        multitrack.tracks[0].take_lanes[0].regions[0].level = 2.0;
        let loud = multitrack.tracks[0].take_lanes[0].regions[0].clone();
        let mut points = fade_points(&lane, &loud, &multitrack.defaults);
        assert_eq!(points[1].value, TOP, "drawn at the top");
        points[1].at = Second(0.5);
        let read = read_points(&multitrack, &[Curved { name, points }]);
        assert!(
            read.iter()
                .all(|intent| !matches!(intent, MultitrackIntent::SetParameters { .. })),
            "a fade edited under a loud box keeps its level: {read:?}"
        );
    }

    /// **A region group moves whole**: the hand moves one member, the others
    /// move the same way in the same edit, each on its own track, and a
    /// member whose lock holds its position stays.
    #[test]
    fn a_hand_moving_one_member_moves_its_group() {
        let window = |at: f64| {
            Content::window(Window {
                source: SourceRef {
                    source: SourceId(1),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: at,
                duration: 8.0,
            })
        };
        let mut a = Track::new(NodeId(1), NodeId(2));
        let mut b = Track::new(NodeId(3), NodeId(4));
        let mut first = Region::new(NodeId(10), Second(0.0), Second(1.0), window(0.0));
        first.group = Some(1);
        let mut second = Region::new(NodeId(20), Second(2.0), Second(1.0), window(0.0));
        second.group = Some(1);
        let mut third = Region::new(NodeId(21), Second(4.0), Second(1.0), window(0.0));
        third.group = Some(1);
        third.lock.position = true;
        a.take_lanes[0].regions = vec![first];
        b.take_lanes[0].regions = vec![second, third];
        let mut m = Multitrack {
            tracks: vec![a, b],
            ..Multitrack::default()
        };
        let report: Vec<Placed> = boxes(&m)
            .into_iter()
            .map(|b| Placed {
                name: b.region.0.to_string(),
                row: b.row,
                position: if b.region == NodeId(10) {
                    Second(1.5)
                } else {
                    b.position
                },
                length: b.length,
                start: b.start,
                content: b.content,
                source: b.source,
            })
            .collect();
        let intents = read(&m, &report, fresh_id(&m), &|_| None, &Default::default());
        for intent in &intents {
            let done = edit::apply(&mut m, intent, &Against::unstated(), &Rules::none());
            assert!(done.applied, "{intent:?}: {:?}", done.reason);
        }
        assert_eq!(m.locate(NodeId(10)).unwrap().2.position, Second(1.5));
        assert_eq!(
            m.locate(NodeId(20)).unwrap().2.position,
            Second(3.5),
            "with it"
        );
        assert_eq!(
            m.locate(NodeId(20)).unwrap().0.id,
            NodeId(3),
            "on its own track"
        );
        assert_eq!(
            m.locate(NodeId(21)).unwrap().2.position,
            Second(4.0),
            "locked: stays"
        );
    }

    /// Boxes of five seconds, one second over each other, on `tracks` tracks.
    fn overlapping(tracks: u64) -> Multitrack {
        let mut multitrack = Multitrack::new();
        multitrack.defaults.crossfade = true;
        for t in 0..tracks {
            let mut track = Track::new(NodeId(100 * t + 1), NodeId(100 * t + 2));
            track.take_lanes[0].regions = (0..3)
                .map(|k| {
                    Region::new(
                        NodeId(100 * t + 10 + k),
                        Second(4.0 * k as f64),
                        Second(5.0),
                        Content::Unknown(serde_json::Value::Null),
                    )
                })
                .collect();
            multitrack.tracks.push(track);
        }
        multitrack
    }

    /// The boxes as a hand that moved none reports them.
    fn unmoved(multitrack: &Multitrack) -> Vec<Placed> {
        boxes(multitrack)
            .into_iter()
            .map(|b| Placed {
                name: b.region.0.to_string(),
                row: b.row,
                position: b.position,
                length: b.length,
                start: b.start,
                content: b.content,
                source: b.source,
            })
            .collect()
    }

    /// **An edit writes the crossfades of the tracks it touches**, and leaves
    /// an overlap on any other as it was.
    #[test]
    fn a_crossfade_is_of_the_tracks_the_edit_reaches() {
        let multitrack = overlapping(3);
        let mut placed = unmoved(&multitrack);
        placed[0].position = Second(0.5);
        let intents = read(&multitrack, &placed, 1000, &|_| None, &Default::default());
        let faded: Vec<u64> = intents
            .iter()
            .filter_map(|intent| match intent {
                MultitrackIntent::FadeRegion { region, .. } => Some(region.0),
                _ => None,
            })
            .collect();
        assert_eq!(faded, vec![10, 11], "{intents:?}");
        assert_eq!(intents.len(), 3, "and the box placed: {intents:?}");
    }

    /// **A group goes whole from one of its boxes**, each once, whatever track
    /// it is on and however many of them the hand moved itself.
    #[test]
    fn a_group_follows_whichever_of_its_boxes_moved() {
        let mut multitrack = overlapping(3);
        multitrack.defaults.crossfade = false;
        for track in &mut multitrack.tracks {
            track.take_lanes[0].regions[2].group = Some(900);
        }
        let mut placed = unmoved(&multitrack);
        for at in [2, 5] {
            placed[at].position = Second(10.0);
        }
        let intents = read(&multitrack, &placed, 1000, &|_| None, &Default::default());
        let moved: Vec<(u64, f64)> = intents
            .iter()
            .map(|intent| match intent {
                MultitrackIntent::PlaceRegion {
                    region, position, ..
                } => (region.0, position.0),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(moved, vec![(12, 10.0), (112, 10.0), (212, 10.0)]);
    }
}
