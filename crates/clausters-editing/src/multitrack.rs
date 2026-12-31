//! **A multitrack as the props the multitrack widget is drawn with.**
//!
//! The projection over [`clausters_document::multitrack::picture`]: that module
//! says what a row and a box *are*, and this says how they reach a host. Every
//! payload here is a flat array, which is what the wire carries, and every one
//! of them was written three times before this existed -- once in each client
//! and once in the standalone host, which needs the same picture with no client
//! in the process at all.
//!
//! # What the caller brings, and why it is not in the document
//!
//! Two things, both [`Look`]. **The sample rate**, which puts the multitrack's
//! seconds on the shared frame axis by the core's one rule -- a position lands on
//! a whole sample and a length is the difference of its ends -- and no tempo is
//! involved, since a multitrack is placed in physical time. And
//! **which server buffer a source was read into**, which is a running server's
//! fact and never a document's.
//!
//! # What is here and what is the caller's
//!
//! Here: everything a multitrack has **from the document alone** -- the rows, the
//! boxes, the automations over both, their break-points, which of them are
//! hidden and which boxes loop. Not here: the position cursor (a window's), the
//! meter buses (a playback's, so the instance projection's) and the widget's
//! own chrome. The line is not taste -- it is that a projection is a function of
//! the structure, and anything that is a function of something else would drag
//! that something else in behind it.
//!
//! # The heights are here too, and that is deliberate
//!
//! A row is [`ROW_H`] tall and an automation lane [`CURVE_H`], and those are
//! written here rather than in each drawing because they were the same three
//! numbers in three files: a constant that agrees by coincidence is a constant
//! waiting to stop agreeing.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};

use serde_json::{Map, Value, json};

use clausters_core::graphs::mixer;
use clausters_core::timing::tempoclock::{
    samples_to_secs, samples_to_secs_over, secs_to_samples, secs_to_samples_over,
};
use clausters_core::timing::tempomap::TempoMap;
use clausters_document::multitrack::edit::{MultitrackIntent, SpanKind};
use clausters_document::multitrack::effects::NOTE_CONTROLS;
use clausters_document::multitrack::nodes::{self, SourceInfo};
use clausters_document::multitrack::parameters::Parameter;
use clausters_document::multitrack::reach::{self, Reach};
use clausters_document::multitrack::{ChainOwner, Multitrack, Track, picture, routing, target};
use clausters_document::{NodeId, Second, SourceId};

use crate::intake::{Intake, groups, number, text};

/// How tall a track's row is drawn.
pub const ROW_H: f64 = 96.0;

/// How tall an automation's own row under a track is drawn.
pub const CURVE_H: f64 = 40.0;

/// How tall a take lane's row under its track is drawn.
pub const TAKE_H: f64 = 48.0;

/// **The tempo a multitrack that states none is drawn at**: the document's
/// ([`clausters_document::multitrack::beats::DEFAULT_TEMPO`]), which a region
/// fixed on beats is placed by too.
pub use clausters_document::multitrack::beats::DEFAULT_TEMPO;

/// **The shapes a hand chooses for a fade**, each by its name, what a menu
/// and a list call it and its `envshape` number. A shape bent by hand is none
/// of them, and neither is what only a script writes.
pub const FADE_SHAPES: [(&str, &str, i32); 5] = {
    use clausters_core::math::envshape::{
        SHAPE_CUBED, SHAPE_LINEAR, SHAPE_SINE, SHAPE_SQUARED, SHAPE_WELCH, shape_title,
    };
    [
        ("equal_power", shape_title(SHAPE_WELCH), SHAPE_WELCH),
        ("linear", shape_title(SHAPE_LINEAR), SHAPE_LINEAR),
        ("s_curve", shape_title(SHAPE_SINE), SHAPE_SINE),
        ("squared", shape_title(SHAPE_SQUARED), SHAPE_SQUARED),
        ("cubed", shape_title(SHAPE_CUBED), SHAPE_CUBED),
    ]
};

/// **What a verb that chooses a fade's shape chooses**: `fade_in_<name>` or
/// `fade_out_<name>`, by a name of [`FADE_SHAPES`]. Whether it is the fade in,
/// and the shape.
#[must_use]
pub fn fade_shape_of(verb: &str) -> Option<(bool, i32)> {
    let (rise, name) = match verb.strip_prefix("fade_in_") {
        Some(name) => (true, name),
        None => (false, verb.strip_prefix("fade_out_")?),
    };
    let found = FADE_SHAPES.iter().find(|(n, ..)| *n == name)?;
    Some((rise, found.2))
}

/// What a caller knows that the document does not.
///
/// The rate that puts a second on the shared axis, and the table saying which
/// server buffer each source was read into. Both are the reason this is a
/// projection rather than a picture: the document describes the multitrack
/// and stops exactly where a *running* system begins.
pub struct Look<'a> {
    /// Frames per second on the shared axis.
    pub rate: f64,
    /// Which server buffer each source was read into. A source nobody answers
    /// for draws as a box over nothing, which is honest: a window onto notes,
    /// or samples nobody has read in yet.
    pub sources: &'a dyn Buffers,
    /// **The policies the window passes to every verb**: what follows a box
    /// a hand moved and what its overlaps do
    /// ([`clausters_document::multitrack::area::Policies`]).
    pub policies: clausters_document::multitrack::area::Policies,
}

/// **Which server buffer a source was read into.**
///
/// A trait rather than a map because the three callers hold it three ways and
/// none of them should have to build a fourth: a client keeps a table keyed by
/// source, the standalone host keeps its resolved takes, and the JSON door
/// parses one off the wire. What they share is the question, and this is the
/// question.
pub trait Buffers {
    /// The buffer `source` was read into, or `-1` for a source nobody read.
    fn bufnum(&self, source: SourceId) -> i64;

    /// **Every source this holds samples for**, in no particular order.
    ///
    /// What minting a source needs and a multitrack cannot answer: a source stops
    /// being named by the multitrack the moment nothing windows it, while whoever
    /// loaded it still holds the buffer. An id handed out off the multitrack alone
    /// can therefore already have samples behind it, and a box over it is then
    /// a window onto whatever that was.
    ///
    /// Defaulted to nothing so a caller that has no table is still a
    /// `Buffers` -- it means *I hold none*, which is the honest answer for one.
    fn taken(&self) -> Vec<SourceId> {
        Vec::new()
    }

    /// **The other direction**: the source a buffer number came from, or `None`
    /// for a buffer this multitrack knows nothing about.
    ///
    /// Both are here because a box is *drawn* from a buffer and *read back*
    /// into a source, and a caller that answered only one of them would have
    /// the other written beside it -- which is the second table this trait
    /// exists to prevent.
    fn source(&self, bufnum: i64) -> Option<SourceId>;

    /// **The event sequence `source` is, placed on its own axis**
    /// ([`crate::notes_playback::placed`]), when it is one this caller holds --
    /// a notes region's source -- as it stands now. Defaulted to none: a
    /// caller that holds no sequence states none, and a box over one it does
    /// not hold draws empty.
    fn placed(&self, _source: SourceId) -> Option<crate::notes_playback::Placement> {
        None
    }

    /// Whether `source` is a sequence this caller holds, where it can say so
    /// without [placing](Self::placed) it.
    fn holds_sequence(&self, source: SourceId) -> bool {
        self.placed(source).is_some()
    }

    /// **The segments a source is made of**, when it is a join this caller
    /// knows -- a take and a span of it, per part -- or `None` for a take.
    ///
    /// What lets a join over a box that is itself a join read through to the
    /// takes, so the source it mints is one flat list rather than a join of
    /// joins. Defaulted to none: a caller that knows no joins states none.
    fn parts(&self, _source: SourceId) -> Option<Vec<clausters_document::file::Part>> {
        None
    }

    /// **The rate `source`'s samples were written at**, when this caller knows
    /// -- or `None`, which means "assume the axis the box is measured on".
    ///
    /// A box is placed and drawn in the **view's** samples and filled with the
    /// **source's** frames, and the two are the same number only while the two
    /// rates are. It is asked here rather than carried on a box because it is a
    /// fact about the samples and not about the placement: six boxes over one
    /// 44.1 kHz take all read it at 44.1 kHz.
    fn rate(&self, _source: SourceId) -> Option<f64> {
        None
    }

    /// **How many frames `source` holds**, when this caller knows -- or `None`.
    ///
    /// What lets a join be refused as an edit instead of applied and left
    /// hollow: a box trimmed past the end of its take reads frames the take
    /// does not have, and a join asking for them is refused only after the
    /// multitrack already holds the joined box. Defaulted to unknown, which
    /// checks nothing.
    fn frames(&self, _source: SourceId) -> Option<u64> {
        None
    }
}

/// **A source table with the takes' lengths beside it**, as a request carries
/// one: `{"<id>": {"buffer", "channels", "frames"}}`.
pub struct Held {
    /// Which buffer each source was read into.
    pub buffers: HashMap<SourceId, i64>,
    /// How many frames each holds, where the table said.
    pub lengths: HashMap<SourceId, u64>,
    /// What rate each was written at, where the table said. A source that says
    /// none is read as one frame per sample of the view.
    pub rates: HashMap<SourceId, f64>,
}

impl Held {
    /// Both tables off one request value.
    pub fn of(sources: &Value) -> Self {
        Self {
            buffers: table(sources),
            lengths: lengths(sources),
            rates: source_rates(sources),
        }
    }
}

impl Buffers for Held {
    fn bufnum(&self, source: SourceId) -> i64 {
        self.buffers.bufnum(source)
    }

    fn taken(&self) -> Vec<SourceId> {
        self.buffers.taken()
    }

    fn source(&self, bufnum: i64) -> Option<SourceId> {
        self.buffers.source(bufnum)
    }

    fn frames(&self, source: SourceId) -> Option<u64> {
        self.lengths.get(&source).copied()
    }

    fn rate(&self, source: SourceId) -> Option<f64> {
        self.rates.get(&source).copied()
    }
}

impl Buffers for HashMap<SourceId, i64> {
    fn bufnum(&self, source: SourceId) -> i64 {
        self.get(&source).copied().unwrap_or(-1)
    }

    fn taken(&self) -> Vec<SourceId> {
        self.keys().copied().collect()
    }

    fn source(&self, bufnum: i64) -> Option<SourceId> {
        (bufnum >= 0)
            .then(|| {
                self.iter()
                    .find(|(_, held)| **held == bufnum)
                    .map(|(id, _)| *id)
            })
            .flatten()
    }
}

/// Nothing was resolved: every box is a box over nothing.
impl Buffers for () {
    fn bufnum(&self, _source: SourceId) -> i64 {
        -1
    }

    fn source(&self, _bufnum: i64) -> Option<SourceId> {
        None
    }
}

/// **The one rule a multitrack's seconds cross to a view's samples by**, and
/// back: the core's. A position lands on a whole sample
/// ([`secs_to_samples`]), and a length is the difference of its two ends
/// ([`secs_to_samples_over`]), so a box that ends where the next begins still
/// does after any number of round trips.
impl Look<'_> {
    /// The sample a position in seconds lands on.
    pub fn frame_at(&self, secs: f64) -> f64 {
        secs_to_samples(secs, self.rate) as f64
    }

    /// How many samples `length` seconds from `start` cover: the difference of
    /// the two ends, each landed on its sample.
    pub fn frames_over(&self, start: f64, length: f64) -> f64 {
        secs_to_samples_over(start, length, self.rate) as f64
    }

    /// The second a sample position falls on, the sample rounded first: the
    /// inverse of [`frame_at`](Self::frame_at), and the way an edit comes back.
    pub fn secs_at(&self, frame: f64) -> f64 {
        if self.rate <= 0.0 {
            return 0.0;
        }
        samples_to_secs(frame.round_ties_even() as i64, self.rate)
    }

    /// How many seconds `frames` samples from `at` cover: the difference of the
    /// two ends' seconds, for the reason [`frames_over`](Self::frames_over) is.
    pub fn secs_over(&self, at: f64, frames: f64) -> f64 {
        if self.rate <= 0.0 {
            return 0.0;
        }
        samples_to_secs_over(
            at.round_ties_even() as i64,
            frames.round_ties_even() as i64,
            self.rate,
        )
    }

    fn bufnum(&self, source: Option<SourceId>) -> i64 {
        source.map_or(-1, |id| self.sources.bufnum(id))
    }

    /// **The rate a source's samples were written at**, or this view's own
    /// where nobody says -- which makes one frame one sample, the answer for
    /// every source recorded at the rate the multitrack runs at.
    pub fn source_rate(&self, source: Option<SourceId>) -> f64 {
        let rate = source
            .and_then(|id| self.sources.rate(id))
            .filter(|rate| *rate > 0.0)
            .unwrap_or(self.rate);
        // The same floor every crossing here takes: a rate of zero is no axis
        // at all, and frames and seconds are then the same number.
        if rate > 0.0 { rate } else { 1.0 }
    }
}

/// The value range a curve is drawn over, out of what it automates
/// ([`crate::points::range`]).
fn domain(curve: &picture::Curve) -> (f64, f64) {
    crate::points::range(&curve.target.0)
}

/// The rows as the widget's flat quadruples: name, label, height, curves
/// shown. What a header's controls show is their parameters' to say
/// ([`clausters_document::multitrack::parameters`]).
pub fn tracks(multitrack: &Multitrack) -> Vec<Value> {
    let mut out = Vec::new();
    for row in picture::rows(multitrack) {
        out.extend([
            json!(row.track.0.to_string()),
            json!(row.label),
            json!(ROW_H),
            json!(row.curves),
        ]);
    }
    out
}

/// **How many frames of a box's source one sample of the box is**: the source's
/// own rate against the axis the box is measured on, times the box's playrate.
///
/// One number, because the picture, the edge a hand pulls and the reader that
/// sounds all ask the same question and any two of them answering it apart is
/// how a box comes to be drawn a different length than its samples. The
/// reader's half is `BufRateScale(buf) * rate` off the buffer itself
/// (`clausters_core::graphs::mixer`); this is the same product for everyone who has to
/// say it in the view's samples.
pub fn box_rate(box_: &picture::Box, look: &Look<'_>) -> f64 {
    let axis = if look.rate > 0.0 { look.rate } else { 1.0 };
    let rate = look.source_rate(box_.source) * box_.playrate / axis;
    // negative for a box read backwards, which the host draws mirrored
    if rate.is_finite() && rate != 0.0 {
        rate
    } else {
        1.0
    }
}

/// The boxes whose samples are **not** one frame per sample, as flat
/// `name rate` pairs: how many frames of its source one sample of that box is.
///
/// A name list like `loops` rather than a field of the septuple, and for the
/// same two reasons: the septuple is a fixed width every reader chunks by, and
/// this is not a fact a hand can edit -- it follows from the source's rate and
/// the box's playrate. A box not named here reads one frame per sample, which
/// is every box of a multitrack recorded at its own rate.
pub fn rates(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    rates_of(&picture::boxes(multitrack), look)
}

/// [`rates`], of `boxes`.
fn rates_of(boxes: &[picture::Box], look: &Look<'_>) -> Vec<Value> {
    let mut out = Vec::new();
    for box_ in boxes {
        let rate = box_rate(box_, look);
        if (rate - 1.0).abs() > f64::EPSILON {
            out.extend([json!(box_.region.0.to_string()), json!(rate)]);
        }
    }
    out
}

/// **Where each box's snap point is**, as flat `name samples` pairs from
/// its start on the view's axis: a box not named snaps by its start.
pub fn snaps(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    let mut out = Vec::new();
    for track in &multitrack.tracks {
        for region in track
            .active_take_lane()
            .into_iter()
            .flat_map(|l| &l.regions)
        {
            let snap = region.snap.get();
            if snap != 0.0 {
                let at = look.frames_over(region.position.get(), snap);
                out.extend([json!(region.id.0.to_string()), json!(at)]);
            }
        }
    }
    out
}

pub fn clips(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    clips_of(&picture::boxes(multitrack), look)
}

/// [`clips`], of `boxes`.
fn clips_of(boxes: &[picture::Box], look: &Look<'_>) -> Vec<Value> {
    let mut out = Vec::new();
    for box_ in boxes {
        out.extend([
            json!(box_.region.0.to_string()),
            json!(box_.row.0.to_string()),
            json!(look.frame_at(box_.position.0)),
            json!(look.frames_over(box_.position.0, box_.length.0)),
            // The window's start is a **second of the source**, so it crosses
            // to a frame at the source's own rate -- the same crossing the
            // reader makes with `BufSampleRate`, and not the view's.
            json!(box_.start * look.source_rate(box_.source)),
            json!(box_.label),
            json!(look.bufnum(box_.source)),
        ]);
    }
    out
}

/// The **track automations** as flat sextuples: a row of its own under the
/// track it names -- name, owner, label, low, high, height.
pub fn curves(multitrack: &Multitrack) -> Vec<Value> {
    let mut out = Vec::new();
    for curve in picture::curves(multitrack) {
        let (lo, hi) = domain(&curve);
        out.extend([
            json!(curve.automation.0.to_string()),
            json!(curve.owner.0.to_string()),
            json!(curve.label),
            json!(lo),
            json!(hi),
            json!(CURVE_H),
        ]);
    }
    out
}

/// **The spans of the track curves that are objects**, as flat `curve start
/// end label` quadruples: each curve region, by its curve's id as
/// [`curves`] names it, in the axis' samples, labelled by its name or by
/// nothing.
pub fn curve_regions(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    let mut out = Vec::new();
    for curve in multitrack.tracks.iter().flat_map(|t| &t.automation) {
        for region in &curve.regions {
            out.extend([
                json!(curve.id.0.to_string()),
                json!(look.frame_at(region.start.0)),
                json!(look.frame_at(region.end.0)),
                json!(region.name.clone().unwrap_or_default()),
            ]);
        }
    }
    out
}

/// The **region automations** as flat quintuples: a layer inside the box it
/// names, and no height, because it is as tall as that box.
pub fn layers(multitrack: &Multitrack) -> Vec<Value> {
    let mut out = Vec::new();
    for curve in picture::layers(multitrack) {
        let (lo, hi) = domain(&curve);
        out.extend([
            json!(curve.automation.0.to_string()),
            json!(curve.owner.0.to_string()),
            json!(curve.label),
            json!(lo),
            json!(hi),
        ]);
    }
    out
}

/// **Every box's fade envelope, as a layer of its own** -- the same
/// quintuple a clip's automation is, named `fade:<region>`
/// ([`picture::FADE_LAYER`]), from 0 to 1. The host draws and edits it with a
/// clip automation's editing and a trapezoid's rules (its corners at
/// silence, its top at full level), and a report of it comes back as the
/// region's fades. A box of notes has one too: its voices are heard through
/// it, as a box of samples' readers are.
fn fade_layers(boxes: &[picture::Box]) -> Vec<Value> {
    let mut out = Vec::new();
    for box_ in boxes {
        let name = box_.region.0.to_string();
        out.extend([
            json!(format!("{}{name}", picture::FADE_LAYER)),
            json!(name),
            json!("fade"),
            json!(0.0),
            json!(1.0),
        ]);
    }
    out
}

/// The break-points of every `fade_layers` envelope, as `points` carries
/// any curve's: measured from the box's start.
pub fn fade_points(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    let mut out = Vec::new();
    let lanes = multitrack
        .tracks
        .iter()
        .filter_map(picture::active_take_lane);
    for (lane, region) in lanes.flat_map(|lane| lane.regions.iter().map(move |r| (lane, r))) {
        let name = format!("{}{}", picture::FADE_LAYER, region.id.0);
        for point in picture::fade_points(lane, region, &multitrack.defaults) {
            out.push(json!(name));
            out.extend(
                crate::points::quad(look.frame_at(point.at.get()), &point)
                    .into_iter()
                    .map(|n| json!(n)),
            );
        }
    }
    out
}

/// Every curve's break-points as flat quintuples, each naming the curve it is
/// on -- one list for the rows and the layers alike.
///
/// **What each curve's time is measured from** is the one thing that differs
/// between the two: a track automation runs the timeline and is measured from
/// the origin, and a clip envelope is drawn inside its box and is measured from
/// where that box starts. Both are seconds, and a length of seconds is the same
/// frames wherever it starts, so the difference reaches no number here.
pub fn points(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    let mut out = Vec::new();
    for curve in picture::curves(multitrack)
        .iter()
        .chain(&picture::layers(multitrack))
    {
        for point in &curve.points {
            out.push(json!(curve.automation.0.to_string()));
            out.extend(
                crate::points::quad(look.frame_at(point.at.get()), point)
                    .into_iter()
                    .map(|n| json!(n)),
            );
        }
    }
    out
}

/// **The curves turned off**, by name, space-separated: the `off` prop. A
/// curve turned off is drawn in quieter roles and drives nothing.
pub fn off(multitrack: &Multitrack) -> String {
    let mut names = Vec::new();
    for curve in picture::curves(multitrack)
        .iter()
        .chain(&picture::layers(multitrack))
    {
        if !curve.enabled {
            names.push(curve.automation.0.to_string());
        }
    }
    names.join(" ")
}

/// **The curves with no points yet**, by name, space-separated: the
/// `resting` prop. Each is drawn as the line its parameter's value makes,
/// in quieter roles, and drives nothing until a hand puts a point on it.
pub fn resting(multitrack: &Multitrack) -> String {
    let mut names = Vec::new();
    for curve in picture::curves(multitrack)
        .iter()
        .chain(&picture::layers(multitrack))
    {
        if curve.resting {
            names.push(curve.automation.0.to_string());
        }
    }
    names.join(" ")
}

/// **The tracks that have automation**, as flat `name heard` pairs: the
/// `automating` prop, which their headers say whether the curves are shown or
/// not. `heard` is `1` where some curve with points is on and its track plays
/// its automation, and `0` where none is.
pub fn automating(multitrack: &Multitrack) -> Vec<Value> {
    use clausters_document::multitrack::AutomationMode;
    let mut out = Vec::new();
    for track in &multitrack.tracks {
        let mut curves = (track.automation.iter())
            .filter(|curve| !curve.points.is_empty())
            .peekable();
        if curves.peek().is_some() {
            let heard = track.automation_mode != Some(AutomationMode::Off)
                && curves.any(|curve| curve.enabled);
            out.extend([json!(track.id.0.to_string()), json!(i32::from(heard))]);
        }
    }
    out
}

/// **The chains of effects there are**, as flat `name heard` pairs over the
/// tracks and the boxes that have any: the `effects` prop. `heard` is `1`
/// where some effect of the chain is not bypassed, and `0` where every one is.
pub fn effects(multitrack: &Multitrack) -> Vec<Value> {
    let tracks = multitrack.tracks.iter().map(|t| (t.id, &t.effects));
    let boxes = multitrack.regions().map(|r| (r.id, &r.effects));
    tracks
        .chain(boxes)
        .filter(|(_, chain)| !chain.is_empty())
        .flat_map(|(id, chain)| {
            let heard = chain.iter().any(|effect| !effect.bypass);
            [json!(id.0.to_string()), json!(i32::from(heard))]
        })
        .collect()
}

/// The automations a hand has folded away, by name -- **read out of the multitrack**,
/// because which curves a person had showing is part of reopening the multitrack as
/// they left it.
pub fn hidden(multitrack: &Multitrack) -> String {
    let mut names = Vec::new();
    for curve in picture::curves(multitrack)
        .iter()
        .chain(&picture::layers(multitrack))
    {
        if !curve.visible {
            names.push(curve.automation.0.to_string());
        }
    }
    names.join(" ")
}

/// **Which parameter of its track's graph each track automation moves**, as flat
/// `curve port` pairs: what a control of that parameter reads, and what a hand on
/// it takes over from while it holds. Only a curve the engine reads is here, and
/// only one over the track's own strip: a send's or an effect's curve moves a
/// port of the same name on another node, which no header control shows.
pub fn automated(multitrack: &Multitrack) -> Vec<Value> {
    picture::curves(multitrack)
        .iter()
        .filter(|curve| curve.enabled && !curve.resting && !curve.points.is_empty())
        .filter_map(|curve| {
            let target = clausters_document::multitrack::target::CurveTarget::read(&curve.target)?;
            if target.owner.is_some() {
                return None;
            }
            Some([json!(curve.automation.0.to_string()), json!(target.port)])
        })
        .flatten()
        .collect()
}

/// Which boxes wrap, by name. A box that loops has always more past its end,
/// which is what an edge drag may do and how the samples draw under a box
/// longer than they are.
fn loops(boxes: &[picture::Box]) -> String {
    boxes
        .iter()
        .filter(|b| b.looping)
        .map(|b| b.region.0.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// **The boxes whose channels a matrix sets**, as flat `name route` pairs:
/// the route the box's channels read its take's by, space separated (`"1
/// 0"` a swap, `"0"` the first channel alone, `-1` a channel silent), or
/// `"mix"` for a matrix no routing is, which the box draws as recorded and
/// says so. A box not named reads its take's channels as they are.
pub fn routes(multitrack: &Multitrack) -> Vec<Value> {
    let mut out = Vec::new();
    let regions = multitrack
        .tracks
        .iter()
        .flat_map(|t| t.take_lanes.iter().flat_map(|l| l.regions.iter()));
    for region in regions {
        let Some(matrix) = &region.matrix else {
            continue;
        };
        let route = match matrix.routing() {
            Some(map) => map.iter().map(i32::to_string).collect::<Vec<_>>().join(" "),
            None => "mix".to_string(),
        };
        out.extend([json!(region.id.0.to_string()), json!(route)]);
    }
    out
}

/// **What does not sound**, by name, space separated: the tracks and the
/// boxes the plan silences (`nodes::silent`) -- a mute, a solo elsewhere, a
/// muted folder or VCA over a track, a box muted -- which a group's sum
/// leaves out and a folder's minimap greys.
pub fn silent(multitrack: &Multitrack) -> String {
    nodes::silent(multitrack)
        .iter()
        .map(|id| id.0.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// **The boxes a lock holds**, by name, space separated: the `locked`
/// prop, which marks each with a padlock where its name is. A lock of the
/// position, of the length or of everything is one mark: what it refuses
/// is said when an edit reaches it. Every take lane's boxes are named, as
/// for [`routes`].
pub fn locked(multitrack: &Multitrack) -> String {
    multitrack
        .tracks
        .iter()
        .flat_map(|t| t.take_lanes.iter().flat_map(|l| l.regions.iter()))
        .filter(|r| r.lock.holds_any())
        .map(|r| r.id.0.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// **The boxes not played at unity**, as flat `name level` pairs: the
/// linear gain each plays its samples at, which a box's samples are drawn
/// at. The fade layer's top says it too, but only up to unity, and a box
/// normalized or raised above it is drawn at the level it plays. Every take
/// lane's boxes are named, as for [`routes`].
pub fn levels(multitrack: &Multitrack) -> Vec<Value> {
    let mut out = Vec::new();
    let regions = multitrack
        .tracks
        .iter()
        .flat_map(|t| t.take_lanes.iter().flat_map(|l| l.regions.iter()));
    for region in regions {
        if (region.level - 1.0).abs() > f64::EPSILON {
            out.extend([json!(region.id.0.to_string()), json!(region.level)]);
        }
    }
    out
}

/// **The boxes panned**, as flat `name pan` pairs, `-1` to `1`: what the sum of
/// a group is added with, since a box's own samples are drawn as recorded.
pub fn pans(multitrack: &Multitrack) -> Vec<Value> {
    (multitrack.tracks.iter())
        .flat_map(|t| t.take_lanes.iter().flat_map(|l| l.regions.iter()))
        .filter(|region| region.pan != 0.0)
        .flat_map(|region| [json!(region.id.0.to_string()), json!(region.pan)])
        .collect()
}

/// **The tracks played from a render of themselves**, by name, space
/// separated: the `frozen` prop, which also offers every header its freeze
/// toggle.
pub fn frozen(multitrack: &Multitrack) -> String {
    tracks_named(multitrack, |t| t.frozen.is_some())
}

/// **The tracks never recorded onto**, by name, space separated: the
/// `record_safe` prop, which marks their headers.
pub fn record_safe(multitrack: &Multitrack) -> String {
    tracks_named(multitrack, |t| t.record_safe)
}

/// The tracks `of` picks, by name, space separated.
fn tracks_named(multitrack: &Multitrack, of: impl Fn(&Track) -> bool) -> String {
    let named: Vec<String> = (multitrack.tracks.iter())
        .filter(|t| of(t))
        .map(|t| t.id.0.to_string())
        .collect();
    named.join(" ")
}

/// **The tracks that play no regions**, by name, space separated: the
/// `boxless` prop. A bus track, a folder and a VCA have no take for a box
/// to be part of, so the multitrack's rows take none there
/// ([`routing::check_boxes`]).
///
/// [`routing::check_boxes`]: clausters_document::multitrack::routing::check_boxes
pub fn boxless(multitrack: &Multitrack) -> String {
    use clausters_document::multitrack::routing::plays_regions;
    multitrack
        .tracks
        .iter()
        .filter(|t| !plays_regions(multitrack, t))
        .map(|t| t.id.0.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// **What the multitrack calls its rows and its boxes**, by the names the wire
/// carries them under.
///
/// The minting correction's half that is a fact about the multitrack. A gesture is
/// normally answered with an acknowledgement and nothing else, because the
/// report described the result: the host drew what it sent and the multitrack
/// agreed. The cases where it does not are the ones where the host **makes**
/// something -- a track from a double click, a box from a split or a paste.
/// There the host mints the word (`track 1`, `white 2`) and the document mints
/// the id, so until the picture goes back the two are naming the same thing
/// differently.
///
/// And a name the multitrack does not know is not ignored: it is read as something
/// *new*. So the next report about that row or that box mints it again, and
/// again after that -- a split box took a fresh id on every drag, losing
/// whatever was hung on it, and a box dropped on a new track landed on a track
/// nobody had.
///
/// So a view keeps what it was last told and compares. It is here rather than
/// read off the props by striding them because a stride is a flat array's
/// shape restated at the call site, and the shape is this module's.
pub fn names(multitrack: &Multitrack) -> Value {
    json!({
        "rows": picture::rows(multitrack)
            .iter()
            .map(|row| row.track.0.to_string())
            .collect::<Vec<_>>(),
        "boxes": picture::boxes(multitrack)
            .iter()
            .map(|box_| box_.region.0.to_string())
            .collect::<Vec<_>>(),
        // **And the curves** *(found 2026-09-12 by the user: "al crear un track
        // y activar A no hace nada, al crear otro track aparece la
        // automatizacion del anterior")*. A curve the owner made is the same
        // fact a box the owner made is: the host cannot have drawn it, because
        // it did not make it. Left out, the toggle that asks a track for its
        // gain automation worked the whole way down and changed nothing on
        // screen -- until the next gesture that added a *row* fired the
        // correction, which then carried the previous track's curve with it.
        // That is why the two lists were never enough: they are not "what the
        // multitrack is called", they are "what the host was told", and the host is
        // told about rows, boxes **and** curves.
        "curves": picture::curves(multitrack)
            .iter()
            .chain(&picture::layers(multitrack))
            .map(|curve| curve.automation.0.to_string())
            .collect::<Vec<_>>(),
    })
}

/// [`names`] against a multitrack given as JSON.
pub fn names_json(multitrack: &str) -> String {
    let Ok(multitrack) = serde_json::from_str::<Multitrack>(multitrack) else {
        return r#"{"rows":[],"boxes":[],"curves":[]}"#.into();
    };
    names(&multitrack).to_string()
}

/// **The rows and boxes drawn in a color of their own**, as flat `name
/// color` pairs: the tracks and the regions that state one. A box not named
/// is drawn in its track's, and a track not named in the theme's.
fn colors(multitrack: &Multitrack, boxes: &[picture::Box]) -> Vec<Value> {
    let rows = picture::rows(multitrack)
        .into_iter()
        .filter_map(|row| Some([json!(row.track.0.to_string()), json!(row.color?)]));
    rows.flatten().chain(box_colors(boxes)).collect()
}

/// The boxes of `boxes` drawn in a color of their own, as [`colors`] names
/// them.
fn box_colors(boxes: &[picture::Box]) -> Vec<Value> {
    boxes
        .iter()
        .filter_map(|box_| Some([json!(box_.region.0.to_string()), json!(box_.color.clone()?)]))
        .flatten()
        .collect()
}

/// **Which port each curve drives**, as flat `curve port` pairs, rows and
/// layers alike: a port of its holder's strip by its name, a control of one
/// of its effects as `fx/<id>/<control>`. What a lane is drawn and edited
/// as (a toggle's only steps, by the strip's table) and which ports of an
/// owner a menu still offers a curve for. A curve whose target names
/// neither is not here.
pub fn targets(multitrack: &Multitrack) -> Vec<Value> {
    picture::curves(multitrack)
        .iter()
        .chain(&picture::layers(multitrack))
        .filter_map(|curve| {
            let target = clausters_document::multitrack::target::CurveTarget::read(&curve.target)?;
            // a strip's port by its name, an effect's control by its path
            let port = match &target.owner {
                Some(owner) if owner.starts_with("fx/") => format!("{owner}/{}", target.port),
                Some(_) => return None,
                None => {
                    target.port()?;
                    target.port
                }
            };
            Some([json!(curve.automation.0.to_string()), json!(port)])
        })
        .flatten()
        .collect()
}

/// **How each curve's range is drawn where it is not straight**, as flat
/// `curve warp` pairs, rows and layers alike: what its target states beside
/// the range (`exp`, a frequency's). A strip's level says its own by its port.
pub fn warps(multitrack: &Multitrack) -> Vec<Value> {
    picture::curves(multitrack)
        .iter()
        .chain(&picture::layers(multitrack))
        .filter_map(|curve| {
            let warp = curve.target.0.get("warp")?.as_str()?;
            Some([json!(curve.automation.0.to_string()), json!(warp)])
        })
        .flatten()
        .collect()
}

/// **The curves that only step**, as flat `curve count` pairs, each with how
/// many steps its range has: those of an effect's switch or list, as their
/// targets say. A strip's say it by their port.
pub fn stepped(multitrack: &Multitrack) -> Vec<Value> {
    picture::curves(multitrack)
        .iter()
        .chain(&picture::layers(multitrack))
        .filter_map(|curve| {
            let of = |key: &str| curve.target.0.get(key).and_then(Value::as_f64);
            let count = ((of("max")? - of("min")?) / of("step")?).round();
            Some([json!(curve.automation.0.to_string()), json!(count as i64)])
        })
        .flatten()
        .collect()
}

/// **Which folder holds each track**, as flat `track folder` pairs by id:
/// the document's containment ([`Track::children`]), which the view folds.
/// A track no folder holds is not here.
///
/// [`Track::children`]: clausters_document::multitrack::Track::children
pub fn folders(multitrack: &Multitrack) -> Vec<Value> {
    multitrack
        .tracks
        .iter()
        .flat_map(|folder| {
            folder
                .children
                .iter()
                .map(move |child| [json!(child.0.to_string()), json!(folder.id.0.to_string())])
        })
        .flatten()
        .collect()
}

/// **Every folder of the multitrack, with whether it sums**: the flat
/// `folder 1|0` pairs, by name, an empty folder among them. A folder that
/// does not sum has no strip: its header has no dials and no meter.
pub fn folder_sums(multitrack: &Multitrack) -> Vec<Value> {
    multitrack
        .tracks
        .iter()
        .filter(|t| t.is_folder())
        .flat_map(|t| [json!(t.id.0.to_string()), json!(i64::from(t.sums()))])
        .collect()
}

/// **What reaches each folder's sum**, as flat `track folder level fader`
/// quadruples by id: each output and each send that goes to it, the level it is
/// carried at and whether it is read after the track's fader (`1|0`), whichever
/// folder holds the track ([`routing::reaching`]).
///
/// [`routing::reaching`]: clausters_document::multitrack::routing::reaching
pub fn reaching(multitrack: &Multitrack) -> Vec<Value> {
    let folders = multitrack.tracks.iter().filter(|t| t.is_folder());
    folders
        .flat_map(|folder| {
            let to = folder.id.0.to_string();
            clausters_document::multitrack::routing::reaching(multitrack, folder)
                .into_iter()
                .flat_map(move |r| {
                    [
                        json!(r.track.0.to_string()),
                        json!(to),
                        json!(r.level),
                        json!(i64::from(r.after_fader)),
                    ]
                })
        })
        .collect()
}

/// **The tracks out of sight**, by name: each hidden, and what it holds
/// ([`routing::out_of_sight`]). They take no row, and sound as they did.
///
/// [`routing::out_of_sight`]: clausters_document::multitrack::routing::out_of_sight
pub fn tracks_hidden(multitrack: &Multitrack) -> String {
    let hidden = clausters_document::multitrack::routing::out_of_sight(multitrack);
    let names: Vec<String> = hidden.iter().map(|id| id.0.to_string()).collect();
    names.join(" ")
}

/// **The multitrack's markers as the ruler draws them**
/// ([`crate::markers::ruler`]).
pub fn markers(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    crate::markers::ruler(&multitrack.markers, &crate::markers::Seconds(look.rate))
}

/// **The multitrack's sections as the ruler draws them**: flat `start end
/// label color` quadruples in the axis' samples, a section with no name
/// labelled by nothing.
pub fn spans(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    multitrack
        .sections
        .iter()
        .flat_map(|s| {
            [
                json!(look.frame_at(s.span.start.0)),
                json!(look.frame_at(s.span.end.0)),
                json!(s.name.clone().unwrap_or_default()),
                json!(""),
            ]
        })
        .collect()
}

/// **Where a recording is kept, as the ruler draws it**: `start end`, or
/// nothing where the multitrack has no punch.
pub fn punch(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    multitrack
        .punch
        .iter()
        .flat_map(|p| [p.start.0, p.end.0])
        .map(|secs| json!(look.frame_at(secs)))
        .collect()
}

/// **The punch a hand moved on the ruler, as an edit**: an end it did not move
/// stays exactly where it was.
fn read_punch(multitrack: &Multitrack, values: &[Value], look: &Look<'_>) -> Vec<MultitrackIntent> {
    let (Some(held), [start, end]) = (multitrack.punch, values) else {
        return Vec::new();
    };
    let read = |value: &Value, was: Second| {
        let at = number(value);
        if (at - look.frame_at(was.0)).abs() < 1.0 {
            was
        } else {
            Second(look.secs_at(at))
        }
    };
    let span = clausters_document::multitrack::Span {
        start: read(start, held.start),
        end: read(end, held.end),
    };
    if span == held || span.end.0 <= span.start.0 {
        return Vec::new();
    }
    vec![MultitrackIntent::SetRange {
        range: SpanKind::Punch,
        span: Some(span),
    }]
}

/// **The ruler's markers as edits** ([`crate::markers::read`]): each
/// change the multitrack's own intent.
fn read_markers(
    multitrack: &Multitrack,
    values: &[Value],
    look: &Look<'_>,
) -> Vec<MultitrackIntent> {
    use crate::markers::Change;
    crate::markers::read(
        &multitrack.markers,
        values,
        &crate::markers::Seconds(look.rate),
        picture::fresh_id(multitrack),
    )
    .into_iter()
    .map(|change| match change {
        Change::Set {
            marker,
            at,
            name,
            color,
        } => MultitrackIntent::SetMarker {
            marker,
            at,
            name,
            color,
        },
        Change::Remove { marker } => MultitrackIntent::RemoveMarker { marker },
    })
    .collect()
}

/// **The ruler's spans as an edit of the sections** ([`spans`]): the
/// `start end label color` quadruples a hand left on the strip, one per
/// section in the order they were stated, each section's span and name
/// read from its own; one edit of the sections where any changed, none
/// where the list is not the one stated (a hand on the ruler edits a
/// section, it neither adds nor takes one away).
fn read_spans(multitrack: &Multitrack, values: &[Value], look: &Look<'_>) -> Vec<MultitrackIntent> {
    let told = values.as_chunks::<4>().0;
    if told.len() != multitrack.sections.len() {
        return Vec::new();
    }
    let mut sections = multitrack.sections.clone();
    for (section, [start, end, label, _]) in sections.iter_mut().zip(told) {
        let (start, end) = (look.secs_at(number(start)), look.secs_at(number(end)));
        if end <= start {
            return Vec::new();
        }
        section.span = clausters_document::multitrack::Span {
            start: Second(start),
            end: Second(end),
        };
        section.name = Some(text(label)).filter(|n| !n.is_empty());
    }
    if sections == multitrack.sections {
        return Vec::new();
    }
    sections.sort_by(|a, b| a.span.start.0.total_cmp(&b.span.start.0));
    vec![MultitrackIntent::SetSections {
        sections,
        chain: multitrack.chain.clone(),
    }]
}

/// **Which tracks share their height**, as flat `track link` pairs by id:
/// each member of an active link set that shares it
/// ([`EditLink::Height`]), with the set's id. A track in two such sets is
/// named with the first.
///
/// [`EditLink::Height`]: clausters_document::multitrack::links::EditLink::Height
pub fn heights(multitrack: &Multitrack) -> Vec<Value> {
    use clausters_document::multitrack::links::EditLink;
    let mut named = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for set in multitrack
        .links
        .iter()
        .filter(|s| s.active && s.edit.contains(&EditLink::Height))
    {
        for member in &set.members {
            if named.insert(*member) {
                out.extend([json!(member.0.to_string()), json!(set.id.0.to_string())]);
            }
        }
    }
    out
}

/// **The take lanes each track holds and does not play**, as flat `lane
/// track label height` quadruples by id: each a row of its own under its
/// track when the window shows the track's lanes, labelled by its name, else
/// by its place among the track's lanes (`take 2`).
pub fn lanes(multitrack: &Multitrack) -> Vec<Value> {
    let mut out = Vec::new();
    for track in multitrack
        .tracks
        .iter()
        .filter(|t| t.active_take_lane().is_some())
    {
        for (at, lane) in track.take_lanes.iter().enumerate() {
            if at == track.active {
                continue;
            }
            out.extend([
                json!(lane.id.0.to_string()),
                json!(track.id.0.to_string()),
                json!(picture::lane_label(track, at)),
                json!(TAKE_H),
            ]);
        }
    }
    out
}

/// **The props a multitrack has from the document alone**, by name, as
/// [`Drawing::prop`] makes each.
const PROPS: &[&str] = &[
    "tracks",
    "folders",
    "folder_sums",
    "reaching",
    "tracks_hidden",
    "heights",
    "clips",
    "curves",
    "curve_regions",
    "layers",
    "points",
    "hidden",
    "off",
    "resting",
    "automated",
    "automating",
    "effects",
    "loops",
    "frozen",
    "record_safe",
    "boxless",
    "rates",
    "routes",
    "levels",
    "pans",
    "silent",
    "locked",
    "snaps",
    "colors",
    "targets",
    "warps",
    "stepped",
    "notes",
];

/// **Those a window whose lanes may be shown has besides**: which tracks show
/// them, every lane a track does not play, and the boxes on those shown, each
/// naming its lane as its row.
const LANES: &[&str] = &["lanes_shown", "lanes", "lane_clips"];

/// **Those read from where the boxes are** ([`Reach::boxes`]): what a box
/// moved, trimmed or faded may change, and what lists the boxes in their
/// order, which a box that passes another or crosses to a track changes.
const OF_BOXES: &[&str] = &[
    "clips",
    "layers",
    "points",
    "hidden",
    "off",
    "resting",
    "loops",
    "rates",
    "routes",
    "levels",
    "pans",
    "locked",
    "snaps",
    "colors",
    "targets",
    "warps",
    "stepped",
    "notes",
    "lane_clips",
];

/// **The picture of a multitrack**, a prop at a time, over what each is read
/// from, read once.
struct Drawing<'a> {
    multitrack: &'a Multitrack,
    look: &'a Look<'a>,
    /// The tracks whose take lanes are drawn as rows.
    shown: &'a [NodeId],
    boxes: OnceCell<Vec<picture::Box>>,
    /// The boxes on the lanes shown.
    beside: OnceCell<Vec<picture::Box>>,
}

impl<'a> Drawing<'a> {
    fn new(multitrack: &'a Multitrack, look: &'a Look<'a>, shown: &'a [NodeId]) -> Self {
        Self {
            multitrack,
            look,
            shown,
            boxes: OnceCell::new(),
            beside: OnceCell::new(),
        }
    }

    fn beside(&self) -> &[picture::Box] {
        self.beside
            .get_or_init(|| picture::alternate_boxes(self.multitrack, self.shown))
    }

    /// The boxes the tracks play, and after them those on the lanes shown.
    fn boxes(&self) -> &[picture::Box] {
        self.boxes.get_or_init(|| {
            let mut boxes = picture::boxes(self.multitrack);
            boxes.extend_from_slice(self.beside());
            boxes
        })
    }

    /// The prop called `name`.
    fn prop(&self, name: &str) -> Value {
        let (multitrack, look) = (self.multitrack, self.look);
        let played = || &self.boxes()[..self.boxes().len() - self.beside().len()];
        match name {
            "tracks" => tracks(multitrack).into(),
            "folders" => folders(multitrack).into(),
            "folder_sums" => folder_sums(multitrack).into(),
            "reaching" => reaching(multitrack).into(),
            "tracks_hidden" => tracks_hidden(multitrack).into(),
            "heights" => heights(multitrack).into(),
            "clips" => clips_of(played(), look).into(),
            "curves" => curves(multitrack).into(),
            "curve_regions" => curve_regions(multitrack, look).into(),
            "layers" => {
                let mut drawn = layers(multitrack);
                drawn.extend(fade_layers(played()));
                drawn.into()
            }
            "points" => {
                let mut every = points(multitrack, look);
                every.extend(fade_points(multitrack, look));
                every.into()
            }
            "hidden" => hidden(multitrack).into(),
            "off" => off(multitrack).into(),
            "resting" => resting(multitrack).into(),
            "automated" => automated(multitrack).into(),
            "automating" => automating(multitrack).into(),
            "effects" => effects(multitrack).into(),
            "loops" => loops(self.boxes()).into(),
            "frozen" => frozen(multitrack).into(),
            "record_safe" => record_safe(multitrack).into(),
            "boxless" => boxless(multitrack).into(),
            "rates" => rates_of(self.boxes(), look).into(),
            "routes" => routes(multitrack).into(),
            "levels" => levels(multitrack).into(),
            "pans" => pans(multitrack).into(),
            "silent" => silent(multitrack).into(),
            "locked" => locked(multitrack).into(),
            "snaps" => snaps(multitrack, look).into(),
            "colors" => colors(multitrack, self.boxes()).into(),
            "targets" => targets(multitrack).into(),
            "warps" => warps(multitrack).into(),
            "stepped" => stepped(multitrack).into(),
            "notes" => notes_of(self.boxes(), look).into(),
            "lanes_shown" => {
                let names: Vec<String> = self.shown.iter().map(|t| t.0.to_string()).collect();
                names.join(" ").into()
            }
            "lanes" => lanes(multitrack).into(),
            "lane_clips" => clips_of(self.beside(), look).into(),
            _ => Value::Null,
        }
    }

    /// Each of `names`.
    fn props<'n>(&self, names: impl Iterator<Item = &'n str>) -> Map<String, Value> {
        names.map(|name| (name.into(), self.prop(name))).collect()
    }
}

/// Every prop a multitrack has **from the document alone**, in one object.
///
/// What a caller adds is what is a function of something other than the multitrack:
/// the position cursor, the meter buses, and the widget's own chrome.
pub fn props(multitrack: &Multitrack, look: &Look<'_>) -> Map<String, Value> {
    Drawing::new(multitrack, look, &[]).props(PROPS.iter().copied())
}

/// **[`props`] with the take lanes of the tracks `shown` drawn as rows**:
/// which tracks show them (`lanes_shown`), every lane a track does not play
/// (`lanes`), the boxes on those of `shown` (`lane_clips`, as `clips` states a
/// track's, each naming its lane as its row), and what those boxes need beside
/// their place, after what the lists that say it say of a track's boxes
/// (`rates`, `colors`, `notes`, `loops`). Which are shown is the window's.
pub fn props_with_lanes(
    multitrack: &Multitrack,
    look: &Look<'_>,
    shown: &[NodeId],
) -> Map<String, Value> {
    Drawing::new(multitrack, look, shown).props(PROPS.iter().chain(LANES).copied())
}

/// **The props an edit that reaches `reach` may move**, by name, where it does
/// not reach the whole picture ([`Reach::picture`]).
pub fn reached(reach: Reach) -> Vec<&'static str> {
    let of_boxes = if reach.boxes { OF_BOXES } else { &[] };
    let values = [
        ("points", reach.points),
        ("levels", reach.levels),
        ("pans", reach.levels),
        ("silent", reach.silent),
        ("reaching", reach.sends),
    ];
    let values = values
        .into_iter()
        .filter(|(name, on)| *on && !of_boxes.contains(name));
    of_boxes
        .iter()
        .copied()
        .chain(values.map(|(name, _)| name))
        .collect()
}

/// **What the props `names` say of the tracks `tracks`**, to tell which of them
/// an edit of those moved by reading it before and after ([`moved`]): the list
/// of one track's is made and not everybody's, of which it is a stretch.
pub fn traces(
    multitrack: &Multitrack,
    look: &Look<'_>,
    shown: &[NodeId],
    names: &[&'static str],
    tracks: &BTreeSet<NodeId>,
) -> Vec<(&'static str, Value)> {
    let part = reach::part(multitrack, tracks);
    let drawing = Drawing::new(&part, look, shown);
    names
        .iter()
        .map(|name| {
            let trace = match *name {
                // a solo on one track silences the others
                "silent" => silent(multitrack).into(),
                // a send's bus is not one of a track's own
                "reaching" => reaching(multitrack).into(),
                // the notes are their sequence's, which no edit of a box is
                "notes" => drawing
                    .boxes()
                    .iter()
                    .filter(|box_| box_.source.is_some_and(|s| look.sources.holds_sequence(s)))
                    .map(|box_| json!([box_.region.0, box_.source]))
                    .collect(),
                // a curve with no points runs to the last box of them all
                "points" => {
                    let rests = multitrack
                        .tracks
                        .iter()
                        .flat_map(|track| &track.automation)
                        .any(|curve| curve.points.is_empty());
                    let span = rests.then(|| target::track_span(multitrack));
                    json!([drawing.prop(name), span])
                }
                _ => drawing.prop(name),
            };
            (*name, trace)
        })
        .collect()
}

/// **The props `names`** of [`props_with_lanes`], whole.
pub fn said(
    multitrack: &Multitrack,
    look: &Look<'_>,
    shown: &[NodeId],
    names: &[&'static str],
) -> Map<String, Value> {
    Drawing::new(multitrack, look, shown).props(names.iter().copied())
}

/// **The props that moved**, whole, from what [`traces`] read `before` an edit
/// and `after` it.
pub fn moved(
    multitrack: &Multitrack,
    look: &Look<'_>,
    shown: &[NodeId],
    before: &[(&'static str, Value)],
    after: &[(&'static str, Value)],
) -> Map<String, Value> {
    let was = |name: &str| before.iter().find(|(was, _)| *was == name);
    let names: Vec<&'static str> = after
        .iter()
        .filter(|(name, now)| was(name).is_none_or(|(_, was)| was != now))
        .map(|(name, _)| *name)
        .collect();
    said(multitrack, look, shown, &names)
}

/// **What a placed note's `instrument` names the track by**, `{"track": id}`,
/// when what plays it is the one node the track holds
/// (`crate::playback::MultitrackPlayback::notes` says which that is).
pub const TRACK: &str = "track";

/// **What the boxes over a sequence play**, placed in seconds of the
/// multitrack: every event a box's window reads, at the box's place plus its
/// distance from the window's start (a second of the sequence, through its
/// own tempo map, read at the box's playrate). A note that runs past the box
/// is released where the box ends.
///
/// **A silenced box still places its notes.** A note sounds into its box and
/// through its track (`crate::playback::MultitrackPlayback::notes`), so the
/// box's mute and the mixer's rule over its track are its strips' -- a
/// control of the fader, as for a take -- and a note that began under a mute
/// is there when the mute is lifted. A MIDI message and a command go where
/// they name, which no strip reaches, so a box that is muted, or on a track
/// the mixer's rule silences, places none of those.
///
/// **The curves go with them**: a note's own, read at the box's playrate, and
/// the sequence's automation, placed as the box places the sequence. Each box is a
/// scope of its own, so a curve reaches the notes of its box and no other --
/// two boxes over one sequence are two passes over its channels.
///
/// **A track's curve over its instrument's control goes with each box too**,
/// where a def made for each note plays them: every note the instrument plays
/// follows it while it sounds, whatever value the note or the instrument says
/// of that control, as an effect's control does under a curve. A curve of the
/// box's own sequence, or of the note, over the same control is nearer to it
/// and wins. The one node a hosted plugin is has the curve mapped on it.
///
/// **A box that has a MIDI output, its own or its track's**, sends out of it
/// what the track's instrument would play and its MIDI messages
/// ([`crate::outputs`]). No strip is after a port, so a silenced one places
/// none of them.
pub fn placed_notes(
    multitrack: &Multitrack,
    sources: &dyn Buffers,
) -> crate::notes_playback::Placement {
    use crate::notes_playback::{Placed, PlacedCurve, Placement};
    use clausters_core::events::event::render::{self, Type};
    let mut out = Placement::default();
    // a frozen track plays its render, and none of the boxes it keeps
    let multitrack = &*clausters_document::multitrack::render::played(multitrack);
    for box_ in picture::boxes(multitrack) {
        let track = multitrack.tracks.iter().find(|t| t.id == box_.row);
        let silent = box_.muted || track.is_none_or(|t| nodes::track_mute(multitrack, t) > 0.0);
        // **the track's instrument plays the notes that name none of their own**,
        // the default's name being none (a client writes it in every event)
        // -- a def made for each, or the one node a hosted plugin is, which
        // the playback names ([`TRACK`])
        let instrument = track.and_then(|t| Some((t.id, t.instrument.as_ref()?)));
        let Some(placement) = box_.source.and_then(|s| sources.placed(s)) else {
            continue;
        };
        let output = track.and_then(|t| t.output_for(box_.region));
        let over = match (track, instrument) {
            _ if output.is_some() => Vec::new(),
            (Some(track), Some((_, held))) if held.plugin.is_none() => {
                instrument_curves(track, &held.def)
            }
            _ => Vec::new(),
        };
        // a box of notes plays its notes forwards: what a reverse turns is a
        // window onto samples
        let rate = if box_.playrate != 0.0 {
            box_.playrate.abs()
        } else {
            1.0
        };
        let (position, length) = (box_.position.0, box_.length.0);
        let scope = box_.region.0.to_string();
        for event in placement.events {
            if silent && Type::of(&event.keys) != Type::Note {
                continue;
            }
            let from = (event.start - box_.start) / rate;
            if from < 0.0 || from >= length {
                continue;
            }
            let to = ((event.end - box_.start) / rate).min(length);
            let curves = event
                .curves
                .into_iter()
                .map(|curve| PlacedCurve {
                    points: scaled(curve.points, 0.0, 1.0 / rate),
                    ..curve
                })
                .collect();
            let mut keys = event.keys;
            if let Some(port) = output {
                crate::outputs::send_to(&mut keys, port);
                if silent && crate::outputs::goes_out(&keys) {
                    continue;
                }
            } else if let Some((track, held)) = instrument
                && Type::of(&keys) == Type::Note
                && render::plays_default(&keys)
            {
                if held.plugin.is_some() {
                    // the node is the track's, past the box's strip: what
                    // silences the box is that it gives the node nothing
                    if box_.muted {
                        continue;
                    }
                    keys.insert("instrument".into(), json!({ TRACK: track.0 }));
                } else {
                    keys.insert("instrument".into(), held.def.clone().into());
                    for (control, value) in &held.values {
                        if !NOTE_CONTROLS.contains(&control.as_str()) {
                            keys.entry(control.clone()).or_insert(json!(value));
                        }
                    }
                }
            }
            out.events.push(Placed {
                start: position + from,
                end: position + to.max(from),
                keys,
                id: format!("{scope}:{}", event.id),
                scope: scope.clone(),
                curves,
            });
        }
        for curve in placement.curves {
            let mut points: Vec<_> = curve
                .points
                .into_iter()
                .map(|p| clausters_document::Point {
                    at: Second(position + (p.at.get() - box_.start) / rate),
                    ..p
                })
                .collect();
            // what a box holds ends with it, the pedal's notes too
            if crate::pedal::is_pedal(&curve.target) {
                points = crate::pedal::windowed(&points, position, position + length);
            }
            out.curves.push(PlacedCurve {
                id: format!("{scope}:{}", curve.id),
                scope: scope.clone(),
                points,
                target: curve.target,
            });
        }
        // after the sequence's own, which win over them
        for (target, points) in over {
            let control = target["control"].as_str().unwrap_or_default();
            out.curves.push(PlacedCurve {
                id: format!("{scope}:instrument:{control}"),
                scope: scope.clone(),
                points: scaled(
                    nodes::span_points(&points, position, position + length),
                    position,
                    1.0,
                ),
                target,
            });
        }
    }
    out.events.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

/// **The curves over the controls of `track`'s instrument**, the def `def` made
/// for each note, on the multitrack's axis: each as its target among a box's
/// notes and its points, a trim folded in.
fn instrument_curves(
    track: &clausters_document::multitrack::Track,
    def: &str,
) -> Vec<(Value, Vec<clausters_document::Point<Second>>)> {
    use clausters_document::multitrack::effects::{INSTRUMENT, effect_of};
    use clausters_document::multitrack::target::CurveTarget;
    let of = |target: &CurveTarget| target.owner.as_deref().and_then(effect_of) == Some(INSTRUMENT);
    let over: Vec<_> = (track.automation.iter())
        .filter(|curve| CurveTarget::read(&curve.target).is_some_and(|t| of(&t)))
        .cloned()
        .collect();
    let played = clausters_document::multitrack::trims::played(&over, &|_| 0.0);
    (played.iter())
        .filter(|curve| curve.enabled && !curve.points.is_empty())
        .filter_map(|curve| {
            let control = CurveTarget::read(&curve.target)?.port;
            let target = json!({"control": control, "instrument": def});
            Some((target, curve.points.clone()))
        })
        .collect()
}

/// Points with every `at` taken to `origin + at * scale`.
fn scaled(
    points: Vec<clausters_document::Point<Second>>,
    origin: f64,
    scale: f64,
) -> Vec<clausters_document::Point<Second>> {
    points
        .into_iter()
        .map(|p| clausters_document::Point {
            at: Second(origin) + p.at * scale,
            ..p
        })
        .collect()
}

/// **The notes each box over a sequence draws**, as the flat `box start dur
/// pitch velocity channel` sextuples the widget takes: every note of the
/// sequence the box is a window onto, placed in **the sequence's own frames**
/// -- a second of it, through its own tempo map, at the source's rate -- as a
/// take's samples are its own frames. The box reads them through its window,
/// as it reads a take: where its zero falls in the sequence and how many of
/// the sequence's frames one of its samples is (`rates`). So a trim, which
/// moves the window and not the notes, is drawn right the moment the edge
/// moves, with nothing to state again; and which notes the box holds is the
/// window's to say, the host drawing none that starts before it.
pub fn notes(multitrack: &Multitrack, look: &Look<'_>) -> Vec<Value> {
    notes_of(&picture::boxes(multitrack), look)
}

/// [`notes`], of `boxes`.
fn notes_of(boxes: &[picture::Box], look: &Look<'_>) -> Vec<Value> {
    let domain = crate::notes::YDomain::midi();
    let mut out = Vec::new();
    for box_ in boxes {
        let Some(placement) = box_.source.and_then(|s| look.sources.placed(s)) else {
            continue;
        };
        let rate = look.source_rate(box_.source);
        let name = box_.region.0.to_string();
        for event in placement.events {
            let keys = event.keys;
            let Some(pitch) = domain.value(&keys) else {
                continue;
            };
            let level = clausters_core::events::event::render::level_of(&keys);
            out.extend([
                json!(name),
                json!(event.start * rate),
                json!((event.end - event.start).max(0.0) * rate),
                json!(pitch),
                json!(level.velocity()),
                json!(keys.get("channel").and_then(Value::as_f64).unwrap_or(0.0)),
            ]);
        }
    }
    out
}

/// [`props`] against a multitrack and a source table given as JSON, which is how the
/// two client doors carry them.
///
/// `sources` is **the same table the instance plan takes** -- source id to
/// `{"buffer", "channels"}` -- rather than a second one shaped for drawing: a
/// client that had to keep two would eventually keep two that disagree, and
/// what a box is drawn from and what it is played from are the same samples.
///
/// An unreadable multitrack answers an empty object rather than an error: a
/// projection has nothing to refuse.
pub fn props_json(multitrack: &str, rate: f64, sources: &str) -> String {
    let Ok(multitrack) = serde_json::from_str::<Multitrack>(multitrack) else {
        return "{}".into();
    };
    let table = table(&serde_json::from_str::<Value>(sources).unwrap_or(Value::Null));
    let look = Look {
        rate,
        sources: &table,
        policies: Default::default(),
    };
    Value::Object(props(&multitrack, &look)).to_string()
}

/// The tempo map a multitrack holds, with [`DEFAULT_TEMPO`] where it states
/// none: what its ruler draws beats and bars from. It places nothing.
pub fn tempo_map(multitrack: &Multitrack) -> TempoMap {
    nodes::tempo_map(multitrack, DEFAULT_TEMPO)
}

/// **Where a multitrack's bars fall**, in its beats, as a sequence's do
/// ([`crate::notes::bars`]): flat `beat length number` triples, a run per
/// entry of the meter map. A beat is a quarter, so a bar of 7/8 is three and a
/// half of them. A change inside a bar cuts it short, and the bar it starts is
/// the next one. Before the first entry the bars are of 4/4, and a multitrack
/// that states no meter has none here: its ruler counts bars of its own.
#[must_use]
pub fn bars(multitrack: &Multitrack) -> Vec<f64> {
    let mut runs: Vec<[f64; 3]> = Vec::new();
    for meter in &multitrack.meter {
        let length = f64::from(meter.beats) * 4.0 / f64::from(meter.unit.max(1));
        if length <= 0.0 {
            continue;
        }
        let at = meter.at.0.max(0.0);
        if runs.is_empty() && at > 0.0 {
            runs.push([0.0, 4.0, 1.0]);
        }
        let number = runs.last().map_or(1.0, |[from, length, number]| {
            number + ((at - from) / length - 1e-9).ceil()
        });
        runs.push([at, length, number]);
    }
    runs.concat()
}

/// **The time signatures a multitrack states**, for its ruler's axis: flat
/// `beat beats unit` triples in order. Empty where it states none, and what is
/// read is then the 4/4 the ruler counts in.
#[must_use]
pub fn meter_map(multitrack: &Multitrack) -> Vec<f64> {
    multitrack
        .meter
        .iter()
        .flat_map(|m| [m.at.0.max(0.0), f64::from(m.beats), f64::from(m.unit)])
        .collect()
}

/// What the `tracks` prop takes and reports: flat `name label height mute solo
/// gain curves pan width` nonuples.
pub const TRACK_FIELDS: usize = 4;

/// What the `clips` prop takes and reports: flat `name track at duration start
/// label source` septuples.
pub const SEPTUPLE: usize = 7;

/// What the `points` prop takes and reports: flat `curve t v shape amount`
/// quintuples, each naming the curve it is on.
pub const POINT_QUINTUPLE: usize = 5;

/// The flat `clips` report as the crate's boxes: names as they came, and every
/// number in seconds.
///
/// A row is named by its **track's id** and never renamed, so a name that is
/// not one names no row this multitrack has and the box on it is dropped rather than
/// placed somewhere it was not.
fn placed(values: &[Value], look: &Look<'_>) -> Vec<picture::Placed> {
    let mut out = Vec::new();
    for group in groups(values, SEPTUPLE) {
        let Ok(row) = text(&group[1]).parse::<u64>() else {
            continue;
        };
        let (at, dur) = (number(&group[2]), number(&group[3]));
        let position = look.secs_at(at);
        let length = look.secs_over(at, dur);
        out.push(picture::Placed {
            name: text(&group[0]),
            row: NodeId(row),
            position: Second(position),
            length: Second(length),
            // A box's start comes back as a **frame of its source**, so it
            // crosses back at that source's own rate and not at the view's.
            start: {
                let source = look.sources.source(number(&group[6]) as i64);
                number(&group[4]) / look.source_rate(source)
            },
            // How much a **new** box shows: the stretch it occupies.
            content: length,
            source: look.sources.source(number(&group[6]) as i64),
        });
    }
    out
}

/// The flat `points` report as the crate's curves: one entry per curve named,
/// its break-points back in seconds.
///
/// The widget reports **every** curve there is, in one list, so they are
/// gathered by name here -- the reader says nothing about the ones that did not
/// move.
fn curved(values: &[Value], look: &Look<'_>) -> Vec<picture::Curved> {
    let mut order: Vec<String> = Vec::new();
    let mut found: HashMap<String, Vec<clausters_document::points::Point<Second>>> = HashMap::new();
    for group in groups(values, POINT_QUINTUPLE) {
        let name = text(&group[0]);
        // A layer's time is its box's own, so a break-point inside one comes
        // back as seconds from that box's start, as it went out.
        let points = found.entry(name.clone()).or_insert_with(|| {
            order.push(name.clone());
            Vec::new()
        });
        points.push(crate::points::point(
            Second(look.secs_at(number(&group[1]))),
            number(&group[2]),
            number(&group[3]),
            number(&group[4]),
        ));
    }
    order
        .into_iter()
        .map(|name| picture::Curved {
            points: found.remove(&name).unwrap_or_default(),
            name,
        })
        .collect()
}

/// The flat `tracks` report as the crate's strips.
///
/// The label and the height are **dropped rather than reported**: a row's label
/// is the track's name where it has one and a made-up one where it has not, and
/// its height is this window's. Neither is a fact about the multitrack.
fn strips(values: &[Value]) -> Vec<picture::Strip> {
    groups(values, TRACK_FIELDS)
        .map(|group| picture::Strip {
            name: text(&group[0]),
            curves: number(&group[3]) != 0.0,
        })
        .collect()
}

/// **What an undo menu calls `effect`'s control `port` set**: by the name the
/// def gives it for a person where there is one, else by its own. A plugin's
/// parameter with no name to say is left out, since its own is a number.
#[must_use]
pub fn control_set(
    effect: &clausters_document::multitrack::effects::Effect,
    port: &str,
    named: Option<String>,
) -> String {
    let called = effect.called();
    let own = || (!port.starts_with("param:")).then(|| port.replace('_', " "));
    match named.or_else(own) {
        Some(control) => format!("set {called} {control}"),
        None => format!("set {called}"),
    }
}

/// **What an undo menu calls a parameter set to `value`**, by what it is of: a
/// mute put on and one taken off are two things done. `named` is what an
/// effect's def calls a control for a person ([`control_set`]), which only
/// who holds the catalog of defs knows.
pub fn parameter_label(
    multitrack: &Multitrack,
    parameter: &Parameter,
    value: Option<f64>,
    named: &dyn Fn(&clausters_document::multitrack::effects::Effect, &str) -> Option<String>,
) -> String {
    let port = parameter.target.port.as_str();
    if let Some(owner) = &parameter.target.owner {
        let id = owner.strip_prefix("fx/").and_then(|id| id.parse().ok());
        let chain = multitrack.chain(parameter.holder).into_iter().flatten();
        return match id.and_then(|id: u64| chain.into_iter().find(|e| e.id == id)) {
            Some(effect) => control_set(effect, port, named(effect, port)),
            None if owner.starts_with("fx/") => "set an effect".into(),
            None => "set a send".into(),
        };
    }
    let on = value.is_none_or(|v| v != 0.0);
    match (parameter.holder, port) {
        (ChainOwner::Track(_), mixer::GAIN) => "set a track's level",
        (ChainOwner::Track(_), mixer::PAN) => "pan a track",
        (ChainOwner::Track(_), mixer::WIDTH) => "set a track's width",
        (ChainOwner::Track(_), mixer::MUTE) if on => "mute a track",
        (ChainOwner::Track(_), mixer::MUTE) => "unmute a track",
        (ChainOwner::Region(_), mixer::GAIN) => "set a box's level",
        (ChainOwner::Region(_), mixer::PAN) => "pan a box",
        (ChainOwner::Region(_), mixer::MUTE) if on => "mute a box",
        (ChainOwner::Region(_), mixer::MUTE) => "unmute a box",
        (ChainOwner::Master, _) => "set the master",
        _ => "set a value",
    }
    .into()
}

/// **What an undo menu calls each of the multitrack's verbs.**
///
/// One table, because a menu entry a hand reads is part of what an edit *is* to
/// the person who made it -- and a verb named two ways in two clients is the same
/// divergence as a verb applied two ways, only quieter.
///
/// `multitrack` is what the edit is made to.
pub fn label(multitrack: &Multitrack, intent: &MultitrackIntent) -> String {
    match intent {
        MultitrackIntent::SetParameters { values } => {
            return values.iter().next().map_or_else(
                || "set a value".into(),
                |(parameter, value)| parameter_label(multitrack, parameter, *value, &|_, _| None),
            );
        }
        MultitrackIntent::PlaceRegion { .. } => "move a box",
        MultitrackIntent::TrimRegion { .. } => "trim a box",
        MultitrackIntent::SetTakeLane { .. } => "edit the boxes",
        MultitrackIntent::SetTracks { .. } => "edit the tracks",
        MultitrackIntent::SetActiveTakeLane { .. } => "choose a take lane",
        MultitrackIntent::FadeRegion { .. } => "fade a box",
        MultitrackIntent::SplitRegion { .. } => "split a box",
        MultitrackIntent::JoinRegions { .. } => "join the boxes",
        MultitrackIntent::SetAutomation { .. } => "draw a curve",
        MultitrackIntent::ShowAutomation { visible: true, .. } => "show a curve",
        MultitrackIntent::ShowAutomation { visible: false, .. } => "hide a curve",
        MultitrackIntent::SetComment { .. } => "comment on a track",
        MultitrackIntent::SetMarker { .. } => "place a marker",
        MultitrackIntent::RemoveMarker { .. } => "remove a marker",
        MultitrackIntent::SetRange { range, span } => match (range, span) {
            (SpanKind::Punch, None) => "take the punch away",
            (SpanKind::Punch, Some(_)) if multitrack.punch.is_some() => "move the punch",
            (SpanKind::Punch, Some(_)) => "set the punch",
            (SpanKind::Loop, _) => "set the range",
        },
        MultitrackIntent::SetTempoMap { .. } => "set the tempo",
        MultitrackIntent::SetMeterMap { .. } => "set the meter",
        MultitrackIntent::SetDefaults { .. } => "set the multitrack's defaults",
        MultitrackIntent::SetEffects { .. } => "edit the effects",
        MultitrackIntent::SetBuses { .. } => "edit the buses",
        MultitrackIntent::SetLinks { .. } => "edit the links",
        MultitrackIntent::SetSections { .. } => "edit a section",
        MultitrackIntent::SetSnapshots { .. } => "edit the snapshots",
        MultitrackIntent::SetMaster { .. } => "edit the master",
        MultitrackIntent::SetChannels { .. } => "set the channels",
    }
    .into()
}

/// **What an undo menu calls `intents` over `multitrack`**, one act of a hand:
/// the first one's [`label`], and for one that states a list whole -- a take
/// lane's regions, the tracks -- what was done to the list, read against what
/// it was: a history of them says which one deleted a box.
///
/// The edits that go with another do not name it: a box split is a trim and a
/// new box, and a fade is one whatever curve is said beside it.
pub fn named(multitrack: &Multitrack, intents: &[MultitrackIntent]) -> String {
    let Some(first) = intents.first() else {
        return "edit the multitrack".into();
    };
    if splits(multitrack, intents) {
        return "split a box".into();
    }
    let first = match first {
        MultitrackIntent::SetAutomation { .. } => intents
            .iter()
            .find(|i| matches!(i, MultitrackIntent::FadeRegion { .. }))
            .unwrap_or(first),
        _ => first,
    };
    let done = match first {
        MultitrackIntent::SetTakeLane { .. } => {
            let (mut was, mut now) = (Vec::new(), Vec::new());
            for intent in intents {
                if let MultitrackIntent::SetTakeLane { take_lane, regions } = intent {
                    let lanes = multitrack.tracks.iter().flat_map(|t| &t.take_lanes);
                    let held = lanes.filter(|l| l.id == *take_lane);
                    was.extend(held.flat_map(|l| l.regions.iter().map(|r| r.id)));
                    now.extend(regions.iter().map(|r| r.id));
                }
            }
            match Listed::of(&was, &now) {
                Listed::Added(1) => Some("add a box"),
                Listed::Added(_) => Some("add boxes"),
                Listed::Removed(1) => Some("delete a box"),
                Listed::Removed(_) => Some("delete boxes"),
                Listed::Moved => Some("move the boxes"),
                Listed::Other => None,
            }
        }
        MultitrackIntent::SetTracks { tracks } => {
            let was: Vec<NodeId> = multitrack.tracks.iter().map(|t| t.id).collect();
            let now: Vec<NodeId> = tracks.iter().map(|t| t.id).collect();
            match Listed::of(&was, &now) {
                Listed::Added(1) => Some("add a track"),
                Listed::Added(_) => Some("add tracks"),
                Listed::Removed(1) => Some("delete a track"),
                Listed::Removed(_) => Some("delete tracks"),
                Listed::Moved if moved_one(&was, &now) => Some("move a track"),
                Listed::Moved => Some("move the tracks"),
                Listed::Other => {
                    let names = |tracks: &[Track]| -> Vec<Option<String>> {
                        tracks.iter().map(|t| t.name.clone()).collect()
                    };
                    let shown = |tracks: &[Track]| -> Vec<bool> {
                        let curves = tracks.iter().flat_map(|t| &t.automation);
                        curves.map(|c| c.visible).collect()
                    };
                    let (was, now) = (shown(&multitrack.tracks), shown(tracks));
                    if names(tracks) != names(&multitrack.tracks) {
                        Some("rename a track")
                    } else if was == now {
                        None
                    } else if now.iter().filter(|on| **on).count()
                        > was.iter().filter(|on| **on).count()
                    {
                        Some("show a track's curves")
                    } else {
                        Some("hide a track's curves")
                    }
                }
            }
        }
        _ => None,
    };
    done.map_or_else(|| label(multitrack, first), str::to_string)
}

/// Whether `intents` cut a box of `multitrack` in pieces: a split said, or a
/// take lane with new boxes that read where one it holds did.
fn splits(multitrack: &Multitrack, intents: &[MultitrackIntent]) -> bool {
    if (intents.iter()).any(|i| matches!(i, MultitrackIntent::SplitRegion { .. })) {
        return true;
    }
    let lanes = || multitrack.tracks.iter().flat_map(|t| &t.take_lanes);
    let grows = intents.iter().any(|i| match i {
        MultitrackIntent::SetTakeLane { take_lane, regions } => {
            lanes().any(|l| l.id == *take_lane && l.regions.len() < regions.len())
        }
        _ => false,
    });
    if !grows {
        return false;
    }
    let mut after = multitrack.clone();
    let payloads: Vec<clausters_document::Opaque> = (intents.iter())
        .filter_map(|i| serde_json::to_value(i).ok().map(clausters_document::Opaque))
        .collect();
    clausters_document::domain::land_multitrack(&mut after, &payloads);
    let now = after.tracks.iter().flat_map(|t| &t.take_lanes);
    now.into_iter()
        .any(|lane| lanes().any(|was| was.id == lane.id && !lane.pieces_of(was).is_empty()))
}

/// Whether `now` is `was` with one thing somewhere else.
fn moved_one(was: &[NodeId], now: &[NodeId]) -> bool {
    was.iter().any(|one| {
        let others = |list: &[NodeId]| -> Vec<NodeId> {
            list.iter().copied().filter(|id| id != one).collect()
        };
        others(was) == others(now)
    })
}

/// What became of a list of things with an identity each.
enum Listed {
    /// These many more, and none fewer.
    Added(usize),
    /// These many fewer, and none more.
    Removed(usize),
    /// The same ones in another order.
    Moved,
    /// The same ones in place, or some more and some fewer.
    Other,
}

impl Listed {
    fn of(was: &[NodeId], now: &[NodeId]) -> Self {
        let more = now.iter().filter(|id| !was.contains(id)).count();
        let fewer = was.iter().filter(|id| !now.contains(id)).count();
        match (more, fewer) {
            (0, 0) if was != now => Self::Moved,
            (0, fewer) if fewer > 0 => Self::Removed(fewer),
            (more, 0) if more > 0 => Self::Added(more),
            _ => Self::Other,
        }
    }
}

/// **The words this domain answers for**, and the only place they are listed.
///
/// A tag is a domain's vocabulary, so *which* tags are the multitrack's is a fact
/// about the multitrack and not about whoever is routing a report to it. It was
/// written twice -- here, and in the GUI host's own dispatch, which knew about
/// `clips` and `tracks` and had never heard of the other two -- and the second
/// list was two tags short: a curve dragged in a host with no client attached
/// reached nobody, and so did a `join`. A caller asks; nobody restates.
pub fn answers(tag: &str) -> bool {
    matches!(
        tag,
        "clips"
            | "tracks"
            | "track_moved"
            | "points"
            | "join"
            | "shown"
            | "curve"
            | "stretch"
            | "markers"
            | "spans"
            | "punch"
    )
}

/// **What a report came to**: the edits, or the reason there are none.
///
/// The two are one answer because a caller has to tell them apart: no edits
/// because the hand changed nothing, and no edits because the multitrack **refused**,
/// are the same empty list and opposite things to say to the person who made the
/// gesture. Everything that reads a report goes through here, so neither door
/// can quietly drop the half the other keeps.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Reading {
    /// The edits, in the multitrack's own vocabulary.
    pub intents: Vec<MultitrackIntent>,
    /// Why there are none, when the multitrack refused the verb rather than finding
    /// nothing to do.
    pub refusal: Option<&'static str>,
}

impl Reading {
    /// A reading that came to these edits.
    fn of(intents: Vec<MultitrackIntent>) -> Self {
        Reading {
            intents,
            refusal: None,
        }
    }

    /// A verb the multitrack refused, and why.
    fn refused(why: &'static str) -> Self {
        Reading {
            intents: Vec::new(),
            refusal: Some(why),
        }
    }
}

/// **What a gesture over a multitrack means**, in the multitrack's own vocabulary.
///
/// Five tags, and three of them report the **whole** structure rather than the
/// gesture: every box, every row, every break-point. So a move, a block drag, a
/// trim, a split, a delete and a paste all arrive the same way and telling them
/// apart is one rule, [`clausters_document::multitrack::picture`]'s, written
/// once -- and what comes back is the *difference*, which is why a hand that
/// looked without editing produces nothing at all.
pub fn reading(multitrack: &Multitrack, tag: &str, values: &[Value], look: &Look<'_>) -> Reading {
    match tag {
        "clips" => Reading::of(picture::read(
            multitrack,
            &placed(values, look),
            picture::fresh_id(multitrack),
            &|source| {
                let rate = look.source_rate(Some(source));
                look.sources
                    .frames(source)
                    .filter(|_| rate > 0.0)
                    .map(|frames| frames as f64 / rate)
            },
            &look.policies,
        )),
        "tracks" => Reading::of(picture::read_rows(multitrack, &strips(values))),
        // **A track let go of among the rows** (`name before under`): the
        // folder it goes in is read from where it landed.
        "track_moved" => {
            let id = |at: usize| values.get(at).and_then(|v| text(v).parse::<u64>().ok());
            let Some(track) = id(0) else {
                return Reading::default();
            };
            let mut tracks = multitrack.tracks.clone();
            let before = id(1).map(NodeId);
            let under = values.get(2).is_some_and(|v| number(v) != 0.0);
            match routing::drop_row(&mut tracks, NodeId(track), before, under) {
                Ok(()) if tracks == multitrack.tracks => Reading::default(),
                Ok(()) => Reading::of(vec![MultitrackIntent::SetTracks { tracks }]),
                Err(_) => Reading::refused("no such track"),
            }
        }
        // **A box stretched by an edge** (`name offset dur`): stated, since a
        // box whose edge moved over the same window reads as a trim.
        "stretch" => {
            let Some(id) = values.first().and_then(|v| text(v).parse::<u64>().ok()) else {
                return Reading::default();
            };
            let (at, dur) = (
                values.get(1).map_or(0.0, number),
                values.get(2).map_or(0.0, number),
            );
            match clausters_document::multitrack::regions::stretch_to(
                multitrack,
                NodeId(id),
                Second(look.secs_at(at)),
                Second(look.secs_over(at, dur)),
                &look.policies,
            ) {
                Ok(intents) => Reading::of(intents),
                Err(_) => Reading::refused("this box cannot be stretched"),
            }
        }
        "points" => Reading::of(picture::read_points(multitrack, &curved(values, look))),
        "markers" => Reading::of(read_markers(multitrack, values, look)),
        "spans" => Reading::of(read_spans(multitrack, values, look)),
        "punch" => Reading::of(read_punch(multitrack, values, look)),
        "shown" => Reading::of(shown(multitrack, values)),
        // **A curve asked for by its owner and port** (`owner port
        // [facts]`), what the def says of an effect's control
        // (`ControlFacts`): the document's one door for it, which a script's
        // verb is too.
        "curve" => {
            let owner = values.first().map(text).and_then(|n| n.parse().ok());
            let port = values.get(1).map(text).unwrap_or_default();
            let control = values
                .get(2)
                .and_then(clausters_document::multitrack::target::ControlFacts::read);
            Reading::of(
                owner
                    .and_then(|owner| {
                        clausters_document::multitrack::target::add_curve(
                            multitrack,
                            NodeId(owner),
                            &port,
                            control.as_ref(),
                        )
                    })
                    .into_iter()
                    .collect(),
            )
        }
        // **The one verb that is stated rather than differenced**, and the one
        // that can be refused on the *material*: a join and a "delete one,
        // lengthen the other" leave a take lane holding the same thing, and a box in
        // a `clips` report names one source and one start -- so fragments
        // joined into one box have no report that describes them. A gap it
        // cannot state as silence and an overlap it cannot state as a mix are
        // refusals, and they are the reason this function answers with more
        // than a list.
        "join" => {
            match picture::read_join(
                multitrack,
                &held(values),
                look.rate,
                &look.sources.taken(),
                &picture::Takes {
                    parts: &|source| look.sources.parts(source),
                    frames: &|source| look.sources.frames(source),
                    sequence: &|source| look.sources.holds_sequence(source),
                },
                // **nothing renders here**: an application with an engine
                // renders what a join asks first (`picture::join_renders`)
                &|_| None,
            ) {
                Ok(intents) => Reading::of(intents),
                Err(why) => Reading::refused(why),
            }
        }
        _ => Reading::default(),
    }
}

/// **The flat `shown` report**: `name flag` pairs, a curve by the name the
/// picture gave it and whether it is now shown -- a menu's check, one curve at
/// a time. Stated rather than differenced, and only what moved becomes an edit:
/// a curve already as the report says, or one the multitrack does not hold,
/// says nothing.
fn shown(multitrack: &Multitrack, values: &[Value]) -> Vec<MultitrackIntent> {
    values
        .as_chunks::<2>()
        .0
        .iter()
        .filter_map(|pair| {
            let name = match &pair[0] {
                Value::String(s) => s.parse::<u64>().ok()?,
                other => other.as_u64()?,
            };
            let visible = pair[1]
                .as_f64()
                .or_else(|| pair[1].as_bool().map(f64::from))
                .is_some_and(|v| v != 0.0);
            let automation = NodeId(name);
            let held = multitrack.automation(automation)?;
            (held.visible != visible).then_some(MultitrackIntent::ShowAutomation {
                automation,
                visible,
            })
        })
        .collect()
}

/// [`reading`]'s edits alone, for a caller with nothing to say about a refusal.
pub fn read(
    multitrack: &Multitrack,
    tag: &str,
    values: &[Value],
    look: &Look<'_>,
) -> Vec<MultitrackIntent> {
    reading(multitrack, tag, values, look).intents
}

/// The flat `join` report: the boxes to join, by the names the picture gave
/// them.
fn held(values: &[Value]) -> Vec<String> {
    values.iter().map(text).collect()
}

/// [`read`] as the payloads and the label an endpoint carries.
///
/// The label is one ([`named`]), because the intents of one report are one
/// thing a hand did and go into the pile as one entry.
pub fn intake(multitrack: &Multitrack, tag: &str, values: &[Value], look: &Look<'_>) -> Intake {
    if !answers(tag) {
        return Intake::nothing();
    }
    let reading = reading(multitrack, tag, values, look);
    // **A refusal that reaches nobody is indistinguishable from a key that does
    // not work**, which is why the reading carries one and this passes it on.
    if let Some(why) = reading.refusal {
        return Intake::refused(why);
    }
    // A curve asked for is one edit of the tracks or of a take lane, and
    // what the hand did is add a curve.
    let named = if tag == "curve" {
        "add a curve".into()
    } else {
        named(multitrack, &reading.intents)
    };
    let payloads = reading
        .intents
        .iter()
        .map(|intent| serde_json::to_value(intent).unwrap_or(Value::Null))
        .collect();
    Intake::edits(payloads, named)
}

/// [`intake`] against a multitrack and a source table given as JSON values, which
/// is how the one door carries them.
///
/// An unreadable multitrack answers [`Intake::nothing`]: there is no multitrack to say
/// what the gesture meant, and inventing one would write an edit against a
/// structure nobody has.
pub fn intake_value(
    multitrack: &Value,
    tag: &str,
    values: &[Value],
    rate: f64,
    sources: &Value,
) -> Intake {
    let Ok(multitrack) = serde_json::from_value::<Multitrack>(multitrack.clone()) else {
        return Intake::nothing();
    };
    let held = Held::of(sources);
    let look = Look {
        rate,
        sources: &held,
        policies: Default::default(),
    };
    intake(&multitrack, tag, values, &look)
}

/// **What rate each source's samples were written at**, off the same table
/// [`table`] reads: an entry's `rate`, where it states a positive one. A source
/// that states none is read at the view's own rate, which is one frame per
/// sample.
pub fn source_rates(sources: &Value) -> HashMap<SourceId, f64> {
    let Some(entries) = sources.as_object() else {
        return HashMap::new();
    };
    entries
        .iter()
        .filter_map(|(id, entry)| {
            let id = id.parse::<u64>().ok()?;
            let rate = entry.get("rate")?.as_f64().filter(|r| *r > 0.0)?;
            Some((SourceId(id), rate))
        })
        .collect()
}

/// **How many frames each source holds**, off the same table [`table`] reads:
/// an entry's `frames`, where it states a positive one. A zero is what a
/// client writes for a length it does not know, so it is left out rather than
/// read as an empty take.
pub fn lengths(sources: &Value) -> HashMap<SourceId, u64> {
    let Some(entries) = sources.as_object() else {
        return HashMap::new();
    };
    entries
        .iter()
        .filter_map(|(id, entry)| {
            let id = id.parse::<u64>().ok()?;
            let frames = entry.get("frames")?.as_u64().filter(|f| *f > 0)?;
            Some((SourceId(id), frames))
        })
        .collect()
}

/// The instance plan's source table as the buffer question this crate asks.
///
/// Public because an application reads the same table off the same request: a
/// window over a multitrack is drawn from the buffers the multitrack is played from.
pub fn table(sources: &Value) -> HashMap<SourceId, i64> {
    serde_json::from_value::<HashMap<String, SourceInfo>>(sources.clone())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, info)| {
            id.parse::<u64>()
                .ok()
                .map(|id| (SourceId(id), i64::from(info.buffer)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::multitrack::effects::{Effect, INSTRUMENT};

    #[test]
    fn the_bars_are_the_meter_maps() {
        use clausters_document::Beat;
        use clausters_document::multitrack::Meter;
        let mut m = Multitrack::default();
        assert!(bars(&m).is_empty(), "no meter stated");
        m.set_meter(Meter::at(Beat(8.0), 3, 4));
        assert_eq!(bars(&m), [0.0, 4.0, 1.0, 8.0, 3.0, 3.0]);
        m.set_meter(Meter::at(Beat(0.0), 4, 4));
        assert_eq!(bars(&m), [0.0, 4.0, 1.0, 8.0, 3.0, 3.0]);
        assert_eq!(meter_map(&m), [0.0, 4.0, 4.0, 8.0, 3.0, 4.0]);
        // inside a bar, which it cuts short
        m.set_meter(Meter::at(Beat(12.0), 7, 8));
        assert_eq!(bars(&m)[6..], [12.0, 3.5, 5.0]);
    }

    use clausters_document::file::Location;
    use clausters_document::multitrack::Window;
    use clausters_document::multitrack::{Automation, Content, DEFAULT_FADE, Fade, Region, Track};
    use clausters_document::points::Point;
    use clausters_document::{Lifetime, NodeId, Opaque, Second, SourceRef};

    /// One track at half gain with one box on it, a track automation over the
    /// timeline and an envelope inside the box.
    fn multitrack() -> Multitrack {
        let mut region = Region::new(
            NodeId(3),
            Second(4.0),
            Second(4.0),
            Content::Unknown(Value::Null),
        );
        region.automation.push(curve(NodeId(5), 2.0));
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.name = Some("drums".into());
        track.level = 0.5;
        track.take_lanes[0].regions.push(region);
        track.automation.push(curve(NodeId(4), 1.0));
        let mut multitrack = Multitrack::default();
        multitrack.tracks.push(track);
        multitrack
    }

    /// **A box's matrix is drawn in its routing form**: a swap and a
    /// channel alone as the route its rows read, a matrix written as gains
    /// that is a routing as that routing, and one that mixes (a polarity
    /// turned) as `mix`; a box with no matrix is not named.
    #[test]
    fn a_box_s_matrix_is_stated_as_its_route() {
        use clausters_document::multitrack::Matrix;
        let mut multitrack = multitrack();
        let lane = &mut multitrack.tracks[0].take_lanes[0];
        let mut boxes = vec![lane.regions[0].clone(); 4];
        let matrices = [
            Some(Matrix::Routing(vec![1, 0])),
            Some(Matrix::Gains(vec![vec![0.0, 1.0]])),
            Some(Matrix::Gains(vec![vec![-1.0, 0.0], vec![0.0, 1.0]])),
            None,
        ];
        for (n, (region, matrix)) in boxes.iter_mut().zip(matrices).enumerate() {
            region.id = NodeId(10 + n as u64);
            region.matrix = matrix;
        }
        lane.regions = boxes;
        assert_eq!(
            routes(&multitrack),
            [
                json!("10"),
                json!("1 0"),
                json!("11"),
                json!("1"),
                json!("12"),
                json!("mix")
            ]
        );
    }

    /// **A folder's tracks are stated with the folder that holds them**, by
    /// id, at every depth; a multitrack with no folder states none.
    #[test]
    fn a_folder_states_the_tracks_it_holds() {
        let mut multitrack = multitrack();
        assert!(folders(&multitrack).is_empty());
        for (id, lane) in [(6, 7), (8, 9)] {
            multitrack.tracks.push(Track::new(NodeId(id), NodeId(lane)));
        }
        multitrack.tracks[0].children = vec![NodeId(6)];
        multitrack.tracks[1].children = vec![NodeId(8)];
        assert_eq!(
            folders(&multitrack),
            [json!("6"), json!("1"), json!("8"), json!("6")]
        );
        let table = HashMap::new();
        assert_eq!(
            props(&multitrack, &look(&table))["folders"],
            json!(["6", "1", "8", "6"])
        );
        // every folder with whether it sums, an empty one among them
        multitrack.tracks[2].folder = true;
        assert_eq!(
            folder_sums(&multitrack),
            [
                json!("1"),
                json!(0),
                json!("6"),
                json!(0),
                json!("8"),
                json!(0)
            ]
        );
        // and what reaches each: a track with a strip, past the folders that
        // have none
        assert!(reaching(&multitrack).is_empty(), "folders alone");
        multitrack.tracks[2].folder = false;
        let whole = |to: &str| [json!("8"), json!(to), json!(1.0), json!(1)];
        assert_eq!(reaching(&multitrack), [whole("1"), whole("6")].concat());
        multitrack.tracks[2].folder = true;
        // a folder plays no regions, nor a bus track
        assert_eq!(boxless(&multitrack), "1 6 8");
        let mut fed = Track::new(NodeId(10), NodeId(11));
        fed.feed = clausters_document::multitrack::routing::Feed::Bus(NodeId(50));
        multitrack.tracks.push(fed);
        multitrack.tracks.push(Track::new(NodeId(12), NodeId(13)));
        assert_eq!(boxless(&multitrack), "1 6 8 10");
    }

    /// **A curve region is stated on its curve**, by the curve's id and in
    /// the axis' samples, named or not.
    #[test]
    fn a_curve_region_is_stated_on_its_curve() {
        use clausters_document::multitrack::curve_regions::CurveRegion;
        use clausters_document::multitrack::{Automation, Span};
        let mut multitrack = multitrack();
        let mut curve = Automation::new(NodeId(70), Opaque(json!({"port": "gain"})));
        let mut region = CurveRegion::new(NodeId(71), Span::new(Second(1.0), Second(2.0)));
        region.name = Some("swell".into());
        curve.regions.push(region);
        multitrack.tracks[0].automation.push(curve);
        let look = Look {
            rate: 10.0,
            sources: &(),
            policies: Default::default(),
        };
        assert_eq!(
            curve_regions(&multitrack, &look),
            [json!("70"), json!(10.0), json!(20.0), json!("swell")]
        );
    }

    /// **The tracks that share their height are stated with their set**,
    /// only for an active set that shares it.
    #[test]
    fn a_set_sharing_height_states_its_members() {
        use clausters_document::multitrack::links::{EditLink, LinkSet};
        let mut multitrack = multitrack();
        multitrack.tracks.push(Track::new(NodeId(6), NodeId(7)));
        let mut set = LinkSet::new(NodeId(9), vec![NodeId(1), NodeId(6)]);
        assert!(heights(&multitrack).is_empty());
        set.edit = vec![EditLink::Height];
        multitrack.links = vec![set];
        assert_eq!(
            heights(&multitrack),
            [json!("1"), json!("9"), json!("6"), json!("9")]
        );
        multitrack.links[0].active = false;
        assert!(heights(&multitrack).is_empty());
    }

    /// **A box over a sequence is stated every note of it**, in the
    /// sequence's frames, named by the region they belong to: the box reads
    /// them through its window, as it reads a take, so its window's start
    /// changes nothing stated here.
    #[test]
    fn a_box_over_a_sequence_draws_its_notes() {
        struct One(SourceId, clausters_document::EventSequence);
        impl Buffers for One {
            fn bufnum(&self, _source: SourceId) -> i64 {
                -1
            }
            fn taken(&self) -> Vec<SourceId> {
                vec![self.0]
            }
            fn source(&self, _bufnum: i64) -> Option<SourceId> {
                None
            }
            fn placed(&self, source: SourceId) -> Option<crate::notes_playback::Placement> {
                (source == self.0).then(|| crate::notes_playback::placed(&self.1))
            }
        }
        let source = SourceId(9);
        let note = |at: f64, midinote: f64| {
            clausters_document::events::Event::new(
                at,
                json!({"midinote": midinote, "sustain": 0.5, "velocity": 90}),
            )
        };
        // One beat a second, since the sequence states no tempo map.
        let sequence = clausters_document::EventSequence::new(vec![
            note(0.0, 48.0),
            note(1.0, 60.0),
            note(2.5, 64.0),
            note(5.0, 72.0),
        ]);
        let mut multitrack = multitrack();
        let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        region.content = Content::Window {
            window: Window {
                source: SourceRef {
                    source,
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 1.0,
                duration: 4.0,
            },
            playrate: 1.0,
            args: Opaque::none(),
            looping: false,
        };
        let held = One(source, sequence);
        let look = Look {
            rate: 1000.0,
            sources: &held,
            policies: Default::default(),
        };
        // Every note, at its own frame of the sequence: which of them the box
        // holds is its window's, which the host reads them through.
        let drawn = notes(&multitrack, &look);
        let starts: Vec<f64> = drawn
            .chunks(6)
            .map(|note| note[1].as_f64().unwrap())
            .collect();
        assert_eq!(starts, [0.0, 1000.0, 2500.0, 5000.0]);
        assert_eq!(
            drawn[2],
            json!(500.0),
            "a note's length, in the same frames"
        );
        assert_eq!(drawn[3], json!(48.0));

        // A caller that holds no sequence draws the box empty.
        let empty = Held {
            buffers: HashMap::new(),
            lengths: HashMap::new(),
            rates: HashMap::new(),
        };
        let look = Look {
            rate: 1000.0,
            sources: &empty,
            policies: Default::default(),
        };
        assert!(notes(&multitrack, &look).is_empty());
    }

    /// **What a box over a sequence plays is placed on the timeline**: at the
    /// box's place plus the note's distance from the window's start, released
    /// where the box ends when the note runs past it -- and nothing at all from
    /// a muted track.
    #[test]
    fn a_box_over_a_sequence_places_what_it_plays() {
        struct One(SourceId, clausters_document::EventSequence);
        impl Buffers for One {
            fn bufnum(&self, _source: SourceId) -> i64 {
                -1
            }
            fn taken(&self) -> Vec<SourceId> {
                vec![self.0]
            }
            fn source(&self, _bufnum: i64) -> Option<SourceId> {
                None
            }
            fn placed(&self, source: SourceId) -> Option<crate::notes_playback::Placement> {
                (source == self.0).then(|| crate::notes_playback::placed(&self.1))
            }
        }
        let source = SourceId(9);
        let note = |at: f64| {
            clausters_document::events::Event::new(at, json!({"midinote": 60, "sustain": 1.0}))
        };
        // Before the window, inside it, and running past the box's end.
        // And a MIDI message inside the window.
        let message = clausters_document::events::Event::new(
            3.0,
            json!({"type": "midi", "midicmd": "control", "ctlNum": 1, "control": 64}),
        );
        let sequence =
            clausters_document::EventSequence::new(vec![note(0.0), note(2.0), message, note(4.5)]);
        let mut multitrack = multitrack();
        let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        region.content = Content::Window {
            window: Window {
                source: SourceRef {
                    source,
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 1.0,
                duration: 8.0,
            },
            playrate: 1.0,
            args: Opaque::none(),
            looping: false,
        };
        let held = One(source, sequence);
        let placed = placed_notes(&multitrack, &held);
        // The box sits at 4 s and lasts 4 s; its window starts 1 s in.
        let notes = |placement: &crate::notes_playback::Placement| -> Vec<(f64, f64)> {
            placement
                .events
                .iter()
                .filter(|p| p.keys.contains_key("midinote"))
                .map(|p| (p.start, p.end))
                .collect()
        };
        assert_eq!(notes(&placed), vec![(5.0, 6.0), (7.5, 8.0)]);

        // **A cut inside a note ends it**: the piece before plays it up to the
        // cut, and the piece after, which it does not start in, does not
        let mut cut = multitrack.clone();
        let whole = cut.tracks[0].take_lanes[0].regions[0].id;
        let at = [clausters_document::Second(5.5)];
        let edits = clausters_document::multitrack::regions::split_at(&cut, &[whole], &at);
        for intent in edits.unwrap() {
            let against = clausters_document::Against::unstated();
            let rules = clausters_document::Rules::none();
            clausters_document::multitrack::edit::apply(&mut cut, &intent, &against, &rules);
        }
        let mut pieces = notes(&placed_notes(&cut, &held));
        pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(pieces, vec![(5.0, 5.5), (7.5, 8.0)]);
        assert_eq!(placed.events.len(), 3, "and the message between them");

        // **The box lets its sequence's pedal go where it ends**, down from
        // the press inside its window
        let mut pedalled = held.1.clone();
        let curve = json!({"id": 9, "target": {"cc": 64}, "points": [
            {"at": 0.0, "value": 0.0, "data": {"shape": 8}},
            {"at": 2.5, "value": 127.0, "data": {"shape": 8}},
        ]});
        pedalled
            .automation
            .push(serde_json::from_value(curve).unwrap());
        let under = placed_notes(&multitrack, &One(source, pedalled));
        let up = under.curves[0].points.last().unwrap();
        assert_eq!((up.at.get(), up.value), (8.0, 0.0));
        // held to the key struck again, and to the end of the box
        let ends = crate::pedal::ends(&under);
        assert_eq!((ends[0], ends[2]), (7.5, 8.0));

        // **A muted track still places its notes**: they sound into the
        // track, whose strip is what silences them. A MIDI message goes where
        // it names, past every strip, so it is not placed.
        multitrack.tracks[0].muted = true;
        let muted = placed_notes(&multitrack, &held);
        assert_eq!(notes(&muted), vec![(5.0, 6.0), (7.5, 8.0)]);
        assert_eq!(muted.events.len(), 2, "the message is not placed");

        // **A frozen track plays its render and none of its notes**
        let mut frozen = multitrack.clone();
        frozen.tracks[0].frozen = Some(clausters_document::multitrack::render::Frozen {
            source: clausters_document::multitrack::render::session(SourceId(10)),
            duration: 8.0,
        });
        assert!(placed_notes(&frozen, &held).events.is_empty());

        // **The track's instrument plays them**, each note that names none
        multitrack.tracks[0].instrument = Some(Effect::new(INSTRUMENT, "lead"));
        let played = placed_notes(&multitrack, &held);
        assert!(
            played
                .events
                .iter()
                .all(|p| p.keys["instrument"] == json!("lead"))
        );
        // one that names the default names none, and another its own
        let named = |name: &str| {
            let keys = json!({"midinote": 60, "sustain": 1.0, "instrument": name});
            let note = clausters_document::events::Event::new(2.0, keys);
            let held = One(source, clausters_document::EventSequence::new(vec![note]));
            placed_notes(&multitrack, &held).events[0].keys["instrument"].clone()
        };
        assert_eq!(named("default"), json!("lead"));
        assert_eq!(named("pluck"), json!("pluck"));
        // its values are what a note does not say, but for what a note
        // always does
        let held_by = multitrack.tracks[0].instrument.as_mut().unwrap();
        held_by.values.insert("cutoff".into(), 800.0);
        held_by.values.insert("amp".into(), 0.9);
        let played = placed_notes(&multitrack, &held);
        let note = &played.events[0].keys;
        assert_eq!(note["cutoff"], json!(800.0));
        assert_ne!(note.get("amp"), Some(&json!(0.9)));

        // **With a MIDI output they go out of it**, whatever the instrument:
        // the box's own, or its track's; and a silenced one places none
        let port = |multitrack: &Multitrack| {
            let placed = placed_notes(multitrack, &held).events;
            let on = |e: &crate::notes_playback::Placed| {
                e.keys["instrument"]["midi_output"]
                    .as_str()
                    .map(str::to_string)
            };
            placed.iter().map(on).collect::<Vec<_>>()
        };
        let mut sent = multitrack.clone();
        sent.tracks[0].muted = false;
        sent.tracks[0].midi_output = Some("Rack".into());
        let out = |name: &str| vec![Some(name.to_string()); 3];
        assert_eq!(port(&sent), out("Rack"), "the message too");
        sent.tracks[0].take_lanes[0].regions[0].midi_output = Some("Drums".into());
        assert_eq!(port(&sent), out("Drums"));
        sent.tracks[0].midi_output = None;
        assert_eq!(port(&sent), out("Drums"));
        sent.tracks[0].muted = true;
        assert!(port(&sent).is_empty());

        // **A curve over one of its controls goes with the box**, over the
        // span the box is, and reaches the notes the instrument plays
        let mut driven = multitrack.clone();
        let target = Opaque(json!({"owner": "fx/0", "port": "cutoff"}));
        let mut curve = Automation::new(clausters_document::NodeId(90), target);
        curve.points = [(0.0, 0.0), (10.0, 1000.0)]
            .map(|(at, value)| Point {
                at: Second(at),
                value,
                data: Opaque::none(),
            })
            .into();
        driven.tracks[0].automation.push(curve);
        let under = placed_notes(&driven, &held);
        let over = &under.curves[0];
        assert_eq!(
            (over.points[0].at.get(), over.points[0].value),
            (4.0, 400.0)
        );
        let last = over.points.last().unwrap();
        assert_eq!((last.at.get(), last.value), (8.0, 800.0));
        assert_eq!(over.scope, under.events[0].scope);
        let reached = crate::note_curves::plan(&under, 48_000.0).notes;
        assert_eq!(reached.iter().flatten().count(), 2, "both notes");
        let mut other = under.clone();
        other.events[0]
            .keys
            .insert("instrument".into(), json!("pluck"));
        let reached = crate::note_curves::plan(&other, 48_000.0).notes;
        assert!(reached[0].is_none(), "another def is not the instrument");

        // **A hosted plugin is one node of the track's**, which the notes
        // name the track by; a muted box gives it none
        multitrack.tracks[0].instrument.as_mut().unwrap().plugin =
            serde_json::from_value(json!({"format": "clap", "path": "/p.clap", "id": "p",
                "inputs": [], "outputs": [{"id": 0, "channels": 2}]}))
            .ok();
        let track = multitrack.tracks[0].id.0;
        let given = placed_notes(&multitrack, &held);
        assert_eq!(notes(&given).len(), 2);
        assert!(
            given
                .events
                .iter()
                .all(|p| p.keys["instrument"] == json!({"track": track}))
        );
        multitrack.tracks[0].take_lanes[0].regions[0].muted = true;
        assert!(notes(&placed_notes(&multitrack, &held)).is_empty());
    }

    /// **A box over a source written at another rate says so, and its window
    /// is in that source's frames.** The multitrack's axis is the engine's
    /// samples and the samples behind a box are its source's frames, and the
    /// two are the same number only while the rates are: a 44.1 kHz take on a
    /// 48 kHz multitrack is `0.91875` frames of source per sample of box. The
    /// picture, the edge a hand pulls and the reader that sounds all cross by
    /// that one number.
    #[test]
    fn a_source_written_at_another_rate_states_its_own() {
        let source = SourceId(7);
        let mut multitrack = multitrack();
        let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        region.content = Content::Window {
            window: Window {
                source: SourceRef {
                    source,
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                // Half a second into the take, in the take's own seconds.
                start: 0.5,
                duration: 4.0,
            },
            playrate: 1.0,
            args: Opaque::none(),
            looping: false,
        };
        let held = Held {
            buffers: HashMap::from([(source, 0)]),
            lengths: HashMap::from([(source, 44_100)]),
            rates: HashMap::from([(source, 44_100.0)]),
        };
        let look = Look {
            rate: 48_000.0,
            sources: &held,
            policies: Default::default(),
        };

        let rates = rates(&multitrack, &look);
        assert_eq!(rates[0], json!("3"), "the box it is about");
        assert!(
            (rates[1].as_f64().expect("a number") - 0.91875).abs() < 1e-12,
            "44100 frames of source per 48000 samples of box: {:?}",
            rates[1]
        );

        // And its window's start is a frame of **that** take: half a second in
        // is 22050 frames, not the 24000 the multitrack's rate would have said.
        let clips = clips(&multitrack, &look);
        assert_eq!(clips[4], json!(22_050.0));

        // The way back is the same crossing, so what the hand did not move
        // comes back where it was.
        let read = placed(&clips, &look);
        assert!((read[0].start - 0.5).abs() < 1e-12, "{:?}", read[0].start);
    }

    /// A box over a source at the multitrack's own rate states nothing: one frame
    /// per sample is what `rates` leaving it out means, and every multitrack
    /// recorded at its own rate is that case.
    #[test]
    fn a_source_at_the_multitracks_own_rate_is_not_named() {
        let source = SourceId(7);
        let mut multitrack = multitrack();
        let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        region.content = Content::Window {
            window: Window {
                source: SourceRef {
                    source,
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.5,
                duration: 4.0,
            },
            playrate: 1.0,
            args: Opaque::none(),
            looping: false,
        };
        let held = Held {
            buffers: HashMap::from([(source, 0)]),
            lengths: HashMap::from([(source, 48_000)]),
            rates: HashMap::from([(source, 48_000.0)]),
        };
        let look = Look {
            rate: 48_000.0,
            sources: &held,
            policies: Default::default(),
        };
        assert!(rates(&multitrack, &look).is_empty());
        assert_eq!(clips(&multitrack, &look)[4], json!(24_000.0));
    }

    /// A curve with one point at the origin and one `at` seconds along.
    fn curve(id: NodeId, at: f64) -> Automation<Second> {
        let mut a = Automation::new(id, Opaque::none());
        a.name = Some(format!("curve {}", id.0));
        a.points = vec![
            Point {
                at: Second(0.0),
                value: 0.0,
                data: shape(),
            },
            Point {
                at: Second(at),
                value: 1.0,
                data: shape(),
            },
        ];
        a
    }

    /// What the wire says about a segment, which is what the widget reports
    /// back: linear, with no bend. A point that carries it round-trips exactly,
    /// which is the case a real multitrack is in after its first edit.
    fn shape() -> Opaque {
        Opaque(json!({ "shape": 1, "curve": 0.0 }))
    }

    fn look<'a>(sources: &'a HashMap<SourceId, i64>) -> Look<'a> {
        Look {
            rate: 48_000.0,
            sources,
            policies: Default::default(),
        }
    }

    /// The two flat payloads, in the shapes the widget takes: a row is seven
    /// values and a box seven, and they are not the same seven.
    #[test]
    fn a_row_is_seven_values_and_a_box_is_seven() {
        let multitrack = multitrack();
        let table = HashMap::new();
        let look = look(&table);

        let tracks = tracks(&multitrack);
        assert_eq!(tracks.len(), TRACK_FIELDS);
        assert_eq!(tracks[0], json!("1"), "a row is named by its track's id");
        assert_eq!(tracks[1], json!("drums"));
        assert_eq!(tracks[2], json!(ROW_H));
        assert_eq!(
            tracks[3],
            json!(false),
            "and says whether its automation is shown -- this curve is not"
        );

        let clips = clips(&multitrack, &look);
        assert_eq!(clips.len(), 7);
        assert_eq!(clips[0], json!("3"), "and a box by its region's");
        assert_eq!(clips[1], json!("1"), "on the row it is on");
        // Four seconds in, in frames.
        assert_eq!(clips[2], json!(4.0 * 48_000.0));
        assert_eq!(clips[3], json!(4.0 * 48_000.0));
        assert_eq!(clips[6], json!(-1), "over a source nobody read");
    }

    /// **A box over a source that was read draws from that buffer**, and one
    /// over a source nobody read is honest about it rather than empty.
    #[test]
    fn a_box_names_the_buffer_its_source_was_read_into() {
        let multitrack = multitrack();
        let mut table = HashMap::new();
        table.insert(SourceId(77), 12);
        assert_eq!(clips(&multitrack, &look(&table))[6], json!(-1));

        let mut multitrack = multitrack;
        multitrack.tracks[0].take_lanes[0].regions[0].content = Content::Window {
            window: Window {
                source: SourceRef {
                    source: SourceId(77),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: 4.0,
            },
            playrate: 1.0,
            args: Opaque::none(),
            looping: false,
        };
        assert_eq!(clips(&multitrack, &look(&table))[6], json!(12));
    }

    /// **A layer's break-points are its box's own time, and a row's are the
    /// timeline's.** The one thing that differs between the two on the wire,
    /// and getting it wrong puts a clip envelope where its box is rather than
    /// at its start -- silently, since both are valid positions.
    #[test]
    fn a_layer_is_measured_from_its_box_and_a_row_from_the_origin() {
        let multitrack = multitrack();
        let table = HashMap::new();
        let points = points(&multitrack, &look(&table));

        // Five values a point, the track's curve first, then the box's.
        let at = |i: usize| points[i * 5..i * 5 + 5].to_vec();
        assert_eq!(at(0)[0], json!("4"));
        assert_eq!(at(0)[1], json!(0.0), "the row's first point is the origin");
        assert_eq!(at(1)[1], json!(1.0 * 48_000.0), "and one second along it");
        assert_eq!(at(2)[0], json!("5"));
        assert_eq!(
            at(2)[1],
            json!(0.0),
            "the layer's first point is its box's start, not the timeline's"
        );
        assert_eq!(at(3)[1], json!(2.0 * 48_000.0));
    }

    /// A curve says what range it is drawn over through what it automates; a
    /// curve that says nothing is drawn over unity, which is what an
    /// unlabelled level means.
    #[test]
    fn a_curve_is_drawn_over_the_range_its_target_states() {
        let mut multitrack = multitrack();
        assert_eq!(curves(&multitrack)[3..5], [json!(0.0), json!(1.0)]);

        multitrack.tracks[0].automation[0].target = Opaque(json!({"min": -1.0, "max": 1.0}));
        let drawn = curves(&multitrack);
        assert_eq!(drawn[3..5], [json!(-1.0), json!(1.0)]);
        assert_eq!(drawn[5], json!(CURVE_H), "and it has a row of its own");
        assert!(warps(&multitrack).is_empty(), "drawn straight");
        assert!(stepped(&multitrack).is_empty(), "takes any value");
        multitrack.tracks[0].automation[0].target =
            Opaque(json!({"min": 100.0, "max": 1e4, "warp": "exp"}));
        assert_eq!(warps(&multitrack)[1], "exp");
        multitrack.tracks[0].automation[0].target =
            Opaque(json!({"min": 0.0, "max": 1.0, "step": 0.25}));
        assert_eq!(stepped(&multitrack)[1], 4);
        assert_eq!(layers(&multitrack).len(), 5, "a layer has no height");
    }

    /// The JSON door is the same answer, and an unreadable multitrack is an empty
    /// object rather than an error: a projection has nothing to refuse.
    #[test]
    fn the_door_answers_the_same_thing_and_refuses_nothing() {
        let multitrack = multitrack();
        let body = serde_json::to_string(&multitrack).expect("a multitrack");
        let answer: Map<String, Value> =
            serde_json::from_str(&props_json(&body, 48_000.0, "{}")).expect("JSON");
        let table = HashMap::new();
        assert_eq!(answer, props(&multitrack, &look(&table)));

        assert_eq!(props_json("not a multitrack", 48_000.0, "{}"), "{}");
    }

    /// **A list stated whole is named by what was done to it**, and one that
    /// is the same list by no more than what it is a list of.
    #[test]
    fn a_list_stated_whole_is_named_by_what_was_done_to_it() {
        let multitrack = multitrack();
        let held = multitrack.tracks[0].take_lanes[0].regions.clone();
        let lane = |regions| {
            [MultitrackIntent::SetTakeLane {
                take_lane: multitrack.tracks[0].take_lanes[0].id,
                regions,
            }]
        };
        let mut new = held[0].clone();
        new.id = NodeId(9_001);
        let more: Vec<_> = held.iter().cloned().chain([new.clone()]).collect();
        assert_eq!(named(&multitrack, &lane(more)), "add a box");
        assert_eq!(
            named(&multitrack, &lane(held[1..].to_vec())),
            "delete a box"
        );
        let mut swapped = held.clone();
        swapped[0] = new;
        assert_eq!(named(&multitrack, &lane(swapped)), "edit the boxes");
        // a box cut in two, as a hand's report says it: a trim and a new box
        let window = |start: f64| {
            let window = json!({"source": {"source": 1, "lifetime": "session", "generation": 0},
                "start": start, "duration": 2.0});
            Content::window(serde_json::from_value(window).unwrap())
        };
        let mut sampled = multitrack.clone();
        let whole = &mut sampled.tracks[0].take_lanes[0].regions[0];
        whole.content = window(0.0);
        let mut both = vec![whole.clone(), whole.clone()];
        both[0].length = Second(2.0);
        both[1].length = Second(2.0);
        both[1].id = NodeId(9_003);
        both[1].automation.clear();
        both[1].position = Second(6.0);
        both[1].content = window(2.0);
        assert_eq!(named(&sampled, &lane(both)), "split a box");

        let tracks = |tracks| [MultitrackIntent::SetTracks { tracks }];
        let mut renamed = multitrack.tracks.clone();
        renamed[0].name = Some("other".into());
        assert_eq!(named(&multitrack, &tracks(renamed)), "rename a track");
        let shown = |visible: bool| {
            let mut held = multitrack.clone();
            let mut curve = Automation::new(NodeId(9_100), Opaque::none());
            curve.visible = !visible;
            held.tracks[0].automation = vec![curve];
            let mut after = held.tracks.clone();
            after[0].automation[0].visible = visible;
            named(&held, &tracks(after))
        };
        assert_eq!(shown(true), "show a track's curves");
        assert_eq!(shown(false), "hide a track's curves");
        let mut more = multitrack.tracks.clone();
        let mut new = more[0].clone();
        new.id = NodeId(9_002);
        more.insert(0, new);
        assert_eq!(named(&multitrack, &tracks(more)), "add a track");
        let same = multitrack.tracks.clone();
        assert_eq!(named(&multitrack, &tracks(same)), "edit the tracks");
        let mute = |value| {
            let of = ChainOwner::Track(multitrack.tracks[0].id);
            let values = [(Parameter::strip(of, mixer::MUTE), Some(value))].into();
            named(&multitrack, &[MultitrackIntent::SetParameters { values }])
        };
        assert_eq!(mute(1.0), "mute a track");
        assert_eq!(mute(0.0), "unmute a track");
    }

    /// **A gesture goes out and comes back on the same axis.** The props are
    /// read, one box is moved four seconds along in the widget's own frames, and
    /// what comes back names the second it was moved to -- the round trip that was
    /// written once per client before this existed.
    #[test]
    fn a_box_dragged_in_frames_comes_back_in_seconds() {
        let multitrack = multitrack();
        let table = HashMap::new();
        let look = look(&table);
        let mut drawn = clips(&multitrack, &look);
        drawn[2] = json!(number(&drawn[2]) + 4.0 * 48_000.0);

        let taken = intake(&multitrack, "clips", &drawn, &look);
        assert_eq!(taken.payloads.len(), 1);
        assert_eq!(taken.label, "move a box");
        let moved = &taken.payloads[0];
        assert_eq!(moved["intent"], json!("placeregion"));
        assert_eq!(
            moved["position"],
            json!(8.0),
            "four seconds past the four it was at"
        );
    }

    /// **A layer's break-point goes back against the base it was drawn
    /// against.** It is the divergence the view projection surfaced, seen from
    /// the other direction: a curve read out and reported back unchanged is no
    /// edit at all, and it only is if both halves measure from the box.
    #[test]
    fn a_curve_reported_back_unchanged_is_not_an_edit() {
        let multitrack = multitrack();
        let table = HashMap::new();
        let look = look(&table);
        let drawn = points(&multitrack, &look);

        let taken = intake(&multitrack, "points", &drawn, &look);
        assert!(
            taken.payloads.is_empty(),
            "a hand that looked without editing moved nothing: {:?}",
            taken.payloads
        );

        // And one that did move a layer's point names that layer alone.
        let mut dragged = drawn.clone();
        dragged[3 * 5 + 2] = json!(0.75);
        let taken = intake(&multitrack, "points", &dragged, &look);
        assert_eq!(taken.payloads.len(), 1);
        assert_eq!(taken.payloads[0]["intent"], json!("setautomation"));
        assert_eq!(taken.payloads[0]["automation"], json!(5));
        assert_eq!(taken.label, "draw a curve");
    }

    /// A tag no hand over a multitrack makes is nothing, and a row named by
    /// something that is no track's id places no box.
    #[test]
    fn a_report_this_multitrack_cannot_place_is_dropped_and_not_guessed_at() {
        let multitrack = multitrack();
        let table = HashMap::new();
        let look = look(&table);
        assert_eq!(intake(&multitrack, "meters", &[], &look), Intake::nothing());

        let stray = vec![
            json!("n9"),
            json!("not-a-track"),
            json!(0.0),
            json!(48_000.0),
            json!(0.0),
            json!("stray"),
            json!(-1),
        ];
        let taken = intake(&multitrack, "clips", &stray, &look);
        assert_eq!(
            taken.payloads[0]["intent"],
            json!("settakelane"),
            "the multitrack lost the box it had and gained none"
        );
    }

    /// The names a view keeps to tell a minted word from the multitrack's own id.
    ///
    /// **The curves are in it** *(found 2026-09-12 by the user)*: an automation
    /// the owner made is one the host cannot have drawn, so a view that
    /// compared only the rows and the boxes never answered with the picture
    /// when a curve appeared -- and the toggle that asks a track for its gain
    /// automation changed nothing on screen until some later gesture added a
    /// row and carried the curve back with it.
    #[test]
    fn a_multitrack_says_what_it_calls_its_rows_boxes_and_curves() {
        let named = names(&multitrack());
        assert_eq!(named["rows"], json!(["1"]));
        assert_eq!(named["boxes"], json!(["3"]));
        assert_eq!(
            named["curves"],
            json!(["4", "5"]),
            "the track's row and the box's layer, which are one question"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&names_json("not a multitrack")).expect("JSON"),
            json!({ "rows": [], "boxes": [], "curves": [] })
        );
    }

    /// A multitrack with one take cut in two on one take lane: the head reads the take's
    /// first second, the tail its second, laid out in that order.
    fn halves() -> Multitrack {
        let mut multitrack = Multitrack::default();
        let mut track = Track::new(NodeId(1), NodeId(2));
        for (id, at, start) in [(NodeId(10), 0.0, 0.0), (NodeId(11), 1.0, 1.0)] {
            let mut region =
                Region::new(id, Second(at), Second(1.0), Content::Unknown(Value::Null));
            region.content = Content::window(Window {
                source: SourceRef {
                    source: SourceId(7),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start,
                duration: 1.0,
            });
            track.take_lanes[0].regions.push(region);
        }
        multitrack.tracks.push(track);
        multitrack
    }

    /// **The halves of a cut put back in order are the join they always were**:
    /// one window over one run, and nothing minted. A source made of one span of
    /// one take says nothing the take does not.
    #[test]
    fn halves_that_read_on_from_each_other_join_without_minting_anything() {
        let multitrack = halves();
        let sources = HashMap::new();
        let intents = read(
            &multitrack,
            "join",
            &[json!("10"), json!("11")],
            &look(&sources),
        );
        assert!(matches!(
            intents.as_slice(),
            [MultitrackIntent::JoinRegions {
                content: None,
                source: None,
                ..
            }]
        ));
    }

    /// **The halves of a cut of a box read backwards, or at another speed,
    /// are one run too**: the second reads on from where the first stops in
    /// the direction and at the speed both read, so the join is the window it
    /// was and renders nothing.
    #[test]
    fn halves_read_backwards_or_faster_join_without_minting_or_rendering() {
        use clausters_document::multitrack::picture::join_renders;
        let sources = HashMap::new();
        let names = ["10".to_string(), "11".to_string()];
        // backwards: the head reads the take's seconds 2..1, the tail 1..0
        let mut backwards = halves();
        // ...and faster: the head its seconds 0..2, the tail 2..4
        let mut faster = halves();
        for (i, start) in [(0, 2.0), (1, 1.0)] {
            let region = &mut backwards.tracks[0].take_lanes[0].regions[i];
            region.reverse = true;
            if let Content::Window { window, .. } = &mut region.content {
                window.start = start;
            }
        }
        for (i, start) in [(0, 0.0), (1, 2.0)] {
            let region = &mut faster.tracks[0].take_lanes[0].regions[i];
            if let Content::Window {
                window, playrate, ..
            } = &mut region.content
            {
                window.start = start;
                *playrate = 2.0;
            }
        }
        for multitrack in [backwards, faster] {
            let intents = read(
                &multitrack,
                "join",
                &[json!("10"), json!("11")],
                &look(&sources),
            );
            assert!(
                matches!(
                    intents.as_slice(),
                    [MultitrackIntent::JoinRegions {
                        content: None,
                        source: None,
                        ..
                    }]
                ),
                "{intents:?}"
            );
            let renders =
                join_renders(&multitrack, &names, 48_000.0, &[], &picture::Takes::UNKNOWN);
            assert_eq!(renders, Ok(Vec::new()));
        }
    }

    /// **A box read backwards is joined from its render** *(2026-12-11, the
    /// user: the engine renders it)*. No part of a join reads backwards, so
    /// the box is asked a render; the part it becomes is that render from its
    /// zero, as long as the box shows, and the joined box reads its source
    /// forwards. Where nothing renders it, the join is refused and says why.
    #[test]
    fn a_box_read_backwards_is_joined_from_its_render() {
        use clausters_document::multitrack::edit::apply;
        use clausters_document::multitrack::picture::{join_renders, read_join};
        use clausters_document::{Against, Rules};
        let mut multitrack = swapped();
        // the head, behind the tail, read backwards
        multitrack.tracks[0].take_lanes[0].regions[0].reverse = true;
        let sources = HashMap::new();
        let refused = reading(
            &multitrack,
            "join",
            &[json!("10"), json!("11")],
            &look(&sources),
        );
        assert!(
            refused.refusal.is_some_and(|why| why.contains("rendering")),
            "{refused:?}"
        );
        let names = ["10".to_string(), "11".to_string()];
        let renders = join_renders(&multitrack, &names, 48_000.0, &[], &picture::Takes::UNKNOWN);
        assert_eq!(renders, Ok(vec![NodeId(10)]), "the head alone");
        let intents = read_join(
            &multitrack,
            &names,
            48_000.0,
            &[SourceId(9)],
            &picture::Takes::UNKNOWN,
            &|id| (id == NodeId(10)).then_some(SourceId(9)),
        )
        .expect("joined");
        let [
            MultitrackIntent::JoinRegions {
                source: Some(minted),
                ..
            },
        ] = intents.as_slice()
        else {
            panic!("a join that mints its source: {intents:?}");
        };
        let Location::Segments { parts } = &minted.source.location else {
            panic!("a join is segments: {:?}", minted.source.location);
        };
        let spans: Vec<_> = parts
            .iter()
            .map(|p| (p.source.source, p.source.range.map(|r| (r.start, r.end))))
            .collect();
        assert_eq!(
            spans,
            [
                (SourceId(7), Some((48_000, 96_000))),
                (SourceId(9), Some((0, 48_000)))
            ],
            "the tail's span of the take, then the head's render"
        );
        assert_ne!(minted.id, SourceId(9), "minted clear of the render");
        apply(
            &mut multitrack,
            &intents[0],
            &Against::default(),
            &Rules::none(),
        );
        let joined = &multitrack.tracks[0].take_lanes[0].regions[0];
        assert!(!joined.reverse, "a join's source is read forwards");
    }

    /// **Nothing is rendered for a join that would be refused**: boxes with
    /// a gap between them are refused before any box is asked a render.
    #[test]
    fn a_join_refused_asks_no_render() {
        use clausters_document::multitrack::picture::join_renders;
        let mut multitrack = swapped();
        let regions = &mut multitrack.tracks[0].take_lanes[0].regions;
        regions[0].reverse = true;
        regions[0].position = Second(1.5);
        let names = ["10".to_string(), "11".to_string()];
        let renders = join_renders(&multitrack, &names, 48_000.0, &[], &picture::Takes::UNKNOWN);
        assert!(renders.is_err(), "{renders:?}");
    }

    /// **Boxes that meet on a sample still meet after the round trip, and
    /// join** *(found 2026-09-17 by the user: a snap that sometimes missed and a
    /// join refused)*. The host reports samples; a length crossed on its own
    /// (`dur / rate`) and its end crossed as `(at + dur) / rate` differ in their
    /// last bit for most sample counts, which the join read as a gap. Over many
    /// arbitrary cuts, the halves a report places must end and begin on one
    /// sample, draw back to the samples they were reported at, and join.
    #[test]
    fn halves_placed_at_any_sample_draw_back_there_and_join() {
        use clausters_document::multitrack::edit::apply;
        use clausters_document::{Against, Rules};
        let sources = HashMap::new();
        let look = look(&sources);
        for step in 0..200u32 {
            let at = 7_919.0 * f64::from(step) + 3.0;
            let cut = 13_331.0 + 97.0 * f64::from(step);
            let tail = 48_000.0 - cut;
            let mut multitrack = halves();
            let report = [
                json!("10"),
                json!("1"),
                json!(at),
                json!(cut),
                json!(0.0),
                json!(""),
                json!(-1),
                json!("11"),
                json!("1"),
                json!(at + cut),
                json!(tail),
                json!(cut),
                json!(""),
                json!(-1),
            ];
            for intent in read(&multitrack, "clips", &report, &look) {
                apply(
                    &mut multitrack,
                    &intent,
                    &Against::default(),
                    &Rules::none(),
                );
            }
            let drawn = clips(&multitrack, &look);
            assert_eq!(
                (number(&drawn[2]), number(&drawn[3]), number(&drawn[9])),
                (at, cut, at + cut),
                "drawn back at the samples it was reported at (step {step})"
            );
            let joined = reading(&multitrack, "join", &[json!("10"), json!("11")], &look);
            assert_eq!(joined.refusal, None, "step {step}: {joined:?}");
            assert_eq!(joined.intents.len(), 1);
        }
    }

    /// The two halves with the tail moved in front of the head: the gesture
    /// the user reported, and the shape every join test below is over.
    fn swapped() -> Multitrack {
        let mut multitrack = halves();
        let regions = &mut multitrack.tracks[0].take_lanes[0].regions;
        regions[0].position = Second(1.0);
        regions[1].position = Second(0.0);
        multitrack
    }

    /// **The gesture the user reported twice** *(2026-09-11 and 2026-09-12)*:
    /// the same two halves with the tail moved in front of the head.
    ///
    /// They touch exactly and they read one take, and there is still no region
    /// that describes them -- a region is one window onto one source, and these
    /// are its seconds in an order the take does not have. So the join makes the
    /// source: two spans, in the order the boxes show them, with a seam where
    /// the material is cut and none where it is not.
    #[test]
    fn halves_put_back_in_the_other_order_mint_the_source_they_are_a_window_onto() {
        // The tail at the front, the head behind it: what a hand does with a
        // drag and the proximity snap.
        let multitrack = swapped();
        let sources = HashMap::new();
        let intents = read(
            &multitrack,
            "join",
            &[json!("10"), json!("11")],
            &look(&sources),
        );
        let [
            MultitrackIntent::JoinRegions {
                regions,
                into,
                content: Some(content),
                source: Some(minted),
            },
        ] = intents.as_slice()
        else {
            panic!("a join that mints its source: {intents:?}");
        };
        // **In the order they are shown**, which is the whole of what the join
        // says: the tail first.
        assert_eq!(regions, &[NodeId(11), NodeId(10)]);
        assert_eq!(*into, NodeId(11), "the box in front keeps its identity");

        // The box is a plain window onto the new source, from its zero.
        let window = content.as_window().expect("a window");
        assert_eq!(
            window.source.source, minted.id,
            "onto the source the join made"
        );
        assert_eq!((window.start, window.duration), (0.0, 2.0));
        assert_eq!(
            minted.id,
            SourceId(8),
            "minted clear of the take it is over"
        );

        // And the source is the two spans, in frames, with one seam.
        let Location::Segments { parts } = &minted.source.location else {
            panic!("a join is segments: {:?}", minted.source.location);
        };
        assert_eq!(parts.len(), 2);
        assert_eq!(
            parts[0].source.range,
            Some(clausters_document::Range {
                start: 48_000,
                end: 96_000
            }),
            "the take's second second is read first"
        );
        assert_eq!(
            parts[1].source.range,
            Some(clausters_document::Range {
                start: 0,
                end: 48_000
            })
        );
        // Neither box states a fade, so each edge is the multitrack's default
        // (15 ms, 720 frames): the two that meet at the seam are carried into
        // it, and the join adds none of its own.
        let default = (DEFAULT_FADE * 48_000.0) as u64;
        assert_eq!((parts[0].fade_in, parts[0].fade_out), (0, default));
        assert_eq!((parts[1].fade_in, parts[1].fade_out), (default, 0));
        assert_eq!(minted.source.frames, Some(96_000));
    }

    /// **A join carries the fades its boxes have at the seam, and invents
    /// none.** The tail, now in front, fades out over 10 ms and the head
    /// behind it fades in over 20 ms: those two are the seam's, and the
    /// join's outer edges -- the tail's fade in, the head's fade out -- stay
    /// the joined box's own and are not repeated in the parts.
    #[test]
    fn a_join_carries_its_boxes_fades_into_the_seam() {
        let mut multitrack = swapped();
        let regions = &mut multitrack.tracks[0].take_lanes[0].regions;
        // regions[1] is the tail, at 0; regions[0] the head, at 1 s.
        regions[1].fade_in = Some(Fade::of(Second(0.005)));
        regions[1].fade_out = Some(Fade::of(Second(0.010)));
        regions[0].fade_in = Some(Fade::of(Second(0.020)));
        regions[0].fade_out = Some(Fade::of(Second(0.005)));
        let sources = HashMap::new();
        let intents = read(
            &multitrack,
            "join",
            &[json!("10"), json!("11")],
            &look(&sources),
        );
        let [
            MultitrackIntent::JoinRegions {
                source: Some(minted),
                ..
            },
        ] = intents.as_slice()
        else {
            panic!("a join that mints its source: {intents:?}");
        };
        let Location::Segments { parts } = &minted.source.location else {
            panic!("a join is segments: {:?}", minted.source.location);
        };
        assert_eq!((parts[0].fade_in, parts[0].fade_out), (0, 480));
        assert_eq!((parts[1].fade_in, parts[1].fade_out), (960, 0));
    }

    /// **A join reads what each box shows, not what its window claims**
    /// *(found 2026-09-13, in a standalone host's log: `part 0: buffer 1 has
    /// 96000 frames and the part asks for 134434`, and a joined box that was
    /// neither seen nor heard)*. A left-hand trim slides a window's start and
    /// leaves its duration, so a trimmed box's window claims more of its take
    /// than the box plays; built from that claim a part ran past the end of the
    /// take, and the whole join was refused.
    #[test]
    fn a_trimmed_box_joins_as_what_it_shows() {
        let mut multitrack = swapped();
        // The box in front, its left edge pulled in by half a second: it plays
        // from 1.5 s to the end of the take, while its window still says one
        // second from 1.5 s -- up to 2.5 s of a take that is two.
        let front = multitrack.tracks[0].take_lanes[0]
            .regions
            .iter_mut()
            .find(|r| r.id == NodeId(11))
            .expect("the tail, in front");
        front.position = Second(0.5);
        front.length = Second(0.5);
        if let Content::Window { window, .. } = &mut front.content {
            window.start = 1.5;
        }
        let sources = HashMap::new();
        let intents = read(
            &multitrack,
            "join",
            &[json!("10"), json!("11")],
            &look(&sources),
        );
        let [
            MultitrackIntent::JoinRegions {
                content: Some(content),
                source: Some(minted),
                ..
            },
        ] = intents.as_slice()
        else {
            panic!("a join that mints its source: {intents:?}");
        };
        let Location::Segments { parts } = &minted.source.location else {
            panic!("a join is segments: {:?}", minted.source.location);
        };
        assert_eq!(
            parts[0].source.range,
            Some(clausters_document::Range {
                start: 72_000,
                end: 96_000
            }),
            "the half second the trimmed box plays, and nothing past the take"
        );
        assert_eq!(
            parts[1].source.range,
            Some(clausters_document::Range {
                start: 0,
                end: 48_000
            })
        );
        assert_eq!(
            minted.source.frames,
            Some(72_000),
            "as long as what the boxes show"
        );
        assert_eq!(content.as_window().map(|w| w.duration), Some(1.5));
    }

    /// **A join over a box that reads past its take is refused as an edit**
    /// (found 2026-09-13). A trim is not bounded by its take, so a box can
    /// play past the end of the samples; minted, that join was a source
    /// nothing could read, and the multitrack held a joined box over nothing.
    /// A caller that knows the take's length refuses it with its reason; one
    /// that does not checks nothing, as before.
    #[test]
    fn a_join_past_the_end_of_a_take_is_refused() {
        let mut multitrack = swapped();
        // The box in front plays from 1.5 s for three quarters of a second,
        // up to 2.25 s of a take that is two.
        let front = multitrack.tracks[0].take_lanes[0]
            .regions
            .iter_mut()
            .find(|r| r.id == NodeId(11))
            .expect("the tail, in front");
        let mut back = front.position;
        front.length = Second(0.75);
        back.0 += 0.75;
        let source = match &mut front.content {
            Content::Window { window, .. } => {
                window.start = 1.5;
                Some(window.source.source)
            }
            _ => None,
        }
        .expect("a window onto a take");
        multitrack.tracks[0].take_lanes[0]
            .regions
            .iter_mut()
            .find(|r| r.id == NodeId(10))
            .expect("the head, behind")
            .position = back;
        let held = Held {
            buffers: HashMap::new(),
            lengths: HashMap::from([(source, 96_000)]),
            rates: HashMap::new(),
        };
        let known = Look {
            rate: 48_000.0,
            sources: &held,
            policies: Default::default(),
        };
        let refused = reading(&multitrack, "join", &[json!("10"), json!("11")], &known);
        assert!(refused.intents.is_empty(), "{:?}", refused.intents);
        assert_eq!(
            refused.refusal,
            Some("one of these boxes reads past the end of its take")
        );

        // Not knowing the length checks nothing.
        let sources = HashMap::new();
        let joined = read(
            &multitrack,
            "join",
            &[json!("10"), json!("11")],
            &look(&sources),
        );
        assert_eq!(joined.len(), 1, "joined as before: {joined:?}");
    }

    /// **Lengths are read off the table a request carries**, and a zero -- a
    /// client's word for a length it does not know -- is left out.
    #[test]
    fn a_table_states_the_lengths_it_knows() {
        let sources = json!({
            "1": {"buffer": 4, "channels": 1, "frames": 96000},
            "2": {"buffer": 5, "channels": 2, "frames": 0},
            "3": {"buffer": 6, "channels": 2},
        });
        assert_eq!(lengths(&sources), HashMap::from([(SourceId(1), 96_000)]));
        assert_eq!(table(&sources).len(), 3);
    }

    /// **A join over a joined box is flat** *(asked for by the user
    /// 2026-09-13, after a join of joins was refused as nested more than four
    /// deep: segments are not to be nested as a data structure, being
    /// two-dimensional pointers into a buffer or a file, and a join of segments
    /// makes one new segments object)*. A box over a join reads through to
    /// the takes it is made of, so every part the new join states names a take.
    #[test]
    fn a_join_over_a_joined_box_names_only_takes() {
        use clausters_document::file::Part;

        // Source 8 is the swapped halves joined: the take's second second, then
        // its first, with a seam between.
        let part = |start: u64, end: u64, fade_in: u64, fade_out: u64| Part {
            source: SourceRef {
                source: SourceId(7),
                lifetime: Lifetime::Session,
                generation: 0,
                range: Some(clausters_document::Range { start, end }),
            },
            fade_in,
            fade_out,
            fade_in_shape: Default::default(),
            fade_out_shape: Default::default(),
            channels: None,
        };
        struct Table(HashMap<SourceId, i64>, Vec<Part>);
        impl Buffers for Table {
            fn bufnum(&self, source: SourceId) -> i64 {
                self.0.bufnum(source)
            }
            fn source(&self, bufnum: i64) -> Option<SourceId> {
                self.0.source(bufnum)
            }
            fn parts(&self, source: SourceId) -> Option<Vec<Part>> {
                (source == SourceId(8)).then(|| self.1.clone())
            }
        }
        let table = Table(
            HashMap::new(),
            vec![part(48_000, 96_000, 0, 480), part(0, 48_000, 480, 0)],
        );
        // A box over the join reading across its seam (0.5 s to 1.5 s of it),
        // and beside it a box over the take.
        let window = |source: u64, start: f64| {
            Content::window(Window {
                source: SourceRef {
                    source: SourceId(source),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start,
                duration: 1.0,
            })
        };
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut over_join = Region::new(
            NodeId(20),
            Second(0.0),
            Second(1.0),
            Content::Unknown(Value::Null),
        );
        over_join.content = window(8, 0.5);
        let mut over_take = Region::new(
            NodeId(21),
            Second(1.0),
            Second(1.0),
            Content::Unknown(Value::Null),
        );
        over_take.content = window(7, 0.0);
        track.take_lanes[0].regions = vec![over_join, over_take];
        let multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let look = Look {
            rate: 48_000.0,
            sources: &table,
            policies: Default::default(),
        };
        let intents = read(&multitrack, "join", &[json!("20"), json!("21")], &look);
        let [
            MultitrackIntent::JoinRegions {
                source: Some(minted),
                ..
            },
        ] = intents.as_slice()
        else {
            panic!("a join that mints its source: {intents:?}");
        };
        let Location::Segments { parts } = &minted.source.location else {
            panic!("a join is segments: {:?}", minted.source.location);
        };
        assert!(
            parts.iter().all(|p| p.source.source == SourceId(7)),
            "every part names the take, none the join: {parts:?}"
        );
        let equal_power = clausters_document::file::SeamShape::new(
            clausters_core::math::envshape::SHAPE_WELCH,
            0.0,
        );
        let default = (DEFAULT_FADE * 48_000.0) as u64;
        assert_eq!(
            parts,
            &vec![
                // The half second of the join's first part the box shows.
                part(72_000, 96_000, 0, 480),
                // The half second of its second, its own seam kept, and cut
                // where the next box starts -- faded there as that box's edge
                // is, by the multitrack's default, in its equal-power shape.
                Part {
                    fade_out_shape: equal_power,
                    ..part(0, 24_000, 480, default)
                },
                // The box over the take, its own edge's default fade at the
                // seam.
                Part {
                    fade_in_shape: equal_power,
                    ..part(0, 48_000, default, 0)
                },
            ]
        );
    }

    /// **The header's toggle makes the automation it is asked to show** *(asked
    /// for by the user 2026-09-12: "lo que te estoy pidiendo es que agregue/cree
    /// una automatizacion de gain para cualquier pista y que se pueda ocultar
    /// con toggle")*.
    ///
    /// The same shape a double click under the last header has: the verb makes the thing
    /// rather than opening a question about it. A track with no curve reports
    /// its automation as not shown, so asking to see it is asking for one --
    /// and the second press hides what the first made rather than making a
    /// second.
    /// **A curve asked for by its owner and port** is the document's one
    /// door, and the props say which port each curve drives.
    #[test]
    fn a_curve_report_adds_a_port_s_curve_and_the_props_name_its_port() {
        let mut multitrack = Multitrack::default();
        multitrack.tracks.push(Track::new(NodeId(1), NodeId(2)));
        let sources = HashMap::new();
        let look = look(&sources);
        let edits = read(&multitrack, "curve", &[json!("1"), json!("pan")], &look);
        let [MultitrackIntent::SetTracks { tracks }] = &edits[..] else {
            panic!("one edit of the tracks: {edits:?}")
        };
        multitrack.tracks = tracks.clone();
        let id = multitrack.tracks[0].automation[0].id.0.to_string();
        assert_eq!(targets(&multitrack), vec![json!(id), json!("pan")]);
        assert!(read(&multitrack, "curve", &[json!("1"), json!("pan")], &look).is_empty());
    }

    /// **Only a curve over the track's own strip is a header control's**: a
    /// send's gain is no track's volume.
    #[test]
    fn a_send_s_curve_automates_no_header_control() {
        let mut multitrack = Multitrack::default();
        let mut track = Track::new(NodeId(1), NodeId(2));
        let point = |at: f64| clausters_document::Point {
            at: Second(at),
            value: 0.5,
            data: clausters_document::Opaque::none(),
        };
        for (id, target) in [
            (5, json!({"owner": "send/0", "port": "gain"})),
            (6, json!({"port": "pan"})),
        ] {
            let mut curve = clausters_document::multitrack::Automation::new(
                NodeId(id),
                clausters_document::Opaque(target),
            );
            curve.points = vec![point(0.0), point(1.0)];
            track.automation.push(curve);
        }
        multitrack.tracks.push(track);
        assert_eq!(automated(&multitrack), vec![json!("6"), json!("pan")]);
    }

    /// **A track whose curves are off still says it has them**, and one with
    /// no point has none.
    #[test]
    fn a_track_says_it_has_automation_heard_or_not() {
        let mut multitrack = Multitrack::default();
        let mut track = Track::new(NodeId(1), NodeId(2));
        track
            .automation
            .push(clausters_document::multitrack::Automation::new(
                NodeId(5),
                clausters_document::Opaque(json!({"port": "pan"})),
            ));
        multitrack.tracks.push(track);
        assert!(automating(&multitrack).is_empty(), "an empty curve");
        multitrack.tracks[0].automation[0].points = vec![clausters_document::Point {
            at: Second(0.0),
            value: 0.5,
            data: clausters_document::Opaque::none(),
        }];
        assert_eq!(automating(&multitrack), [json!("1"), json!(1)]);
        multitrack.tracks[0].automation[0].enabled = false;
        assert_eq!(automating(&multitrack), [json!("1"), json!(0)]);
        multitrack.tracks[0].automation[0].enabled = true;
        multitrack.tracks[0].automation_mode =
            Some(clausters_document::multitrack::AutomationMode::Off);
        assert_eq!(automating(&multitrack), [json!("1"), json!(0)]);
    }

    /// **One curve at a time**: a menu's check shows or hides the curve it
    /// names and leaves the track's others as they were, and only what moved
    /// is an edit.
    #[test]
    fn a_shown_report_shows_one_curve_and_leaves_the_others() {
        use clausters_document::Opaque;
        use clausters_document::multitrack::Automation;
        let mut multitrack = Multitrack::default();
        let mut track = Track::new(NodeId(1), NodeId(2));
        for id in [10, 11] {
            track
                .automation
                .push(Automation::new(NodeId(id), Opaque(json!({"port": "gain"}))));
        }
        multitrack.tracks.push(track);
        let sources = HashMap::new();
        let look = look(&sources);
        assert_eq!(hidden(&multitrack), "10 11");

        let edits = read(&multitrack, "shown", &[json!("11"), json!(1)], &look);
        assert_eq!(
            edits,
            vec![MultitrackIntent::ShowAutomation {
                automation: NodeId(11),
                visible: true
            }]
        );
        assert!(
            read(&multitrack, "shown", &[json!("10"), json!(0)], &look).is_empty(),
            "a curve already hidden is not an edit"
        );
        assert!(
            read(&multitrack, "shown", &[json!("99"), json!(1)], &look).is_empty(),
            "nor is one the multitrack does not hold"
        );
        let rules = clausters_document::Rules::default();
        clausters_document::multitrack::edit::apply(
            &mut multitrack,
            &edits[0],
            &clausters_document::Against::default(),
            &rules,
        );
        assert_eq!(hidden(&multitrack), "10", "the other curve stays hidden");
    }

    #[test]
    fn asking_a_bare_track_to_show_its_automation_opens_a_resting_lane() {
        let mut multitrack = Multitrack::default();
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0].regions.push(Region::new(
            NodeId(3),
            Second(0.0),
            Second(4.0),
            Content::Unknown(Value::Null),
        ));
        multitrack.tracks.push(track);
        let sources = HashMap::new();
        let look = look(&sources);

        // As drawn: no automation, so the toggle reads as off.
        let drawn = super::tracks(&multitrack);
        assert_eq!(drawn[3], json!(false));
        assert!(
            read(&multitrack, "tracks", &drawn, &look).is_empty(),
            "the rows as they were drawn are not an edit"
        );

        // The toggle goes on, and the multitrack gains the curve.
        let mut asked = drawn.clone();
        asked[3] = json!(true);
        let edits = read(&multitrack, "tracks", &asked, &look);
        let [MultitrackIntent::SetTracks { tracks }] = edits.as_slice() else {
            panic!("one settracks");
        };
        let made = &tracks[0].automation;
        assert_eq!(made.len(), 1, "one curve, made here");
        assert_eq!(made[0].name.as_deref(), Some("gain"));
        assert_eq!(made[0].target.0["port"], json!("gain"));
        assert!(made[0].visible && made[0].enabled);
        // **No points: a lane, not automation.** It is drawn as a resting
        // line at the track's level, named in `resting`, and nothing is heard
        // differently for having asked.
        assert!(made[0].points.is_empty());
        assert_ne!(made[0].id, NodeId(3), "and an id nothing else is using");
        let mut multitrack = multitrack.clone();
        multitrack.tracks = tracks.clone();
        assert_eq!(resting(&multitrack), made[0].id.0.to_string());
        let plan =
            clausters_document::multitrack::nodes::plan(&multitrack, 48_000.0, &HashMap::new());
        assert!(plan.tracks[0].curves.is_empty(), "the server gets no curve");
        assert!(automated(&multitrack).is_empty(), "no control is taken");

        // And the second press hides it rather than making a second.
        let drawn = super::tracks(&multitrack);
        assert_eq!(drawn[3], json!(true), "shown now");
        let mut asked = drawn.clone();
        asked[3] = json!(false);
        let edits = read(&multitrack, "tracks", &asked, &look);
        let [MultitrackIntent::SetTracks { tracks }] = edits.as_slice() else {
            panic!("one settracks");
        };
        assert_eq!(tracks[0].automation.len(), 1, "the same one");
        assert!(!tracks[0].automation[0].visible);
        assert!(read(&multitrack, "tracks", &drawn, &look).is_empty());
    }

    /// **A source the multitrack stopped naming is still a source** *(found
    /// 2026-09-12 by the user: a second join left an empty box)*.
    ///
    /// A join's id was minted off the multitrack alone, and the multitrack stops naming a
    /// source the moment nothing windows it -- an undo, a box deleted, a joined
    /// box cut back up. The client still holds the buffer it made, so the next
    /// join was handed an id that already had samples behind it: the client saw
    /// an id it knew, made nothing, and the box became a window onto **the
    /// previous join**. So the table says what it holds, and the mint clears
    /// both.
    #[test]
    fn a_join_never_mints_a_source_whoever_holds_the_samples_is_already_using() {
        let multitrack = swapped();
        let held = [json!("10"), json!("11")];

        // Nobody holding anything: clear of the multitrack, which names 7.
        let none: HashMap<SourceId, i64> = HashMap::new();
        assert_eq!(minted(&multitrack, &held, &look(&none)), SourceId(8));

        // The client holds 8 already -- the join it made a moment ago, which
        // this multitrack no longer names because the box was undone.
        let mut sources: HashMap<SourceId, i64> = HashMap::new();
        sources.insert(SourceId(8), 1);
        assert_eq!(minted(&multitrack, &held, &look(&sources)), SourceId(9));
    }

    /// The source one `join` report mints.
    fn minted(multitrack: &Multitrack, values: &[Value], look: &Look<'_>) -> SourceId {
        let intents = read(multitrack, "join", values, look);
        match intents.as_slice() {
            [
                MultitrackIntent::JoinRegions {
                    source: Some(minted),
                    ..
                },
            ] => minted.id,
            other => panic!("a join that mints its source: {other:?}"),
        }
    }

    /// **A box the hand holds and the multitrack does not have is refused.**
    ///
    /// Joining the rest would leave that one where it is, under the box that
    /// now spans over it. Every bug this seam has produced has had this shape:
    /// a verb quietly acting on less than it was given.
    #[test]
    fn a_join_over_a_box_the_multitrack_does_not_have_is_refused_rather_than_partial() {
        let multitrack = swapped();
        let sources = HashMap::new();
        assert_eq!(
            intake(
                &multitrack,
                "join",
                &[json!("10"), json!("11"), json!("a 2")],
                &look(&sources)
            )
            .to_json()["refusal"],
            json!("one of these boxes is not one the multitrack has")
        );
    }

    /// **What a join is not, said out loud.** A gap and an overlap are the two
    /// cases a list of parts cannot state, so they are refused rather than
    /// joined into something that plays material nobody placed -- and the
    /// refusal travels, which is the difference between a verb that is right
    /// and a key that looks dead.
    #[test]
    fn a_join_that_cannot_be_stated_says_which_of_the_cases_it_is() {
        let sources = HashMap::new();
        let held = [json!("10"), json!("11")];

        let mut multitrack = halves();
        multitrack.tracks[0].take_lanes[0].regions[1].position = Second(2.0);
        assert_eq!(
            intake(&multitrack, "join", &held, &look(&sources)).to_json()["refusal"],
            json!("there is a gap between these boxes, and a join cannot state silence yet")
        );

        let mut multitrack = halves();
        multitrack.tracks[0].take_lanes[0].regions[1].position = Second(0.5);
        assert_eq!(
            intake(&multitrack, "join", &held, &look(&sources)).to_json()["refusal"],
            json!("these boxes overlap, and a join cannot state a mix yet")
        );

        let multitrack = halves();
        assert_eq!(
            intake(&multitrack, "join", &[json!("10")], &look(&sources)).to_json()["refusal"],
            json!("a join needs two boxes or more in hand")
        );
    }

    /// **Boxes of notes join where they read on from each other**, as the
    /// halves of a cut do, **and are refused where they do not**: a source of
    /// segments is samples, and a box over one would hold none of the notes.
    #[test]
    fn boxes_of_notes_that_do_not_read_on_are_not_joined() {
        struct Sequences;
        impl Buffers for Sequences {
            fn bufnum(&self, _source: SourceId) -> i64 {
                -1
            }
            fn source(&self, _bufnum: i64) -> Option<SourceId> {
                None
            }
            fn holds_sequence(&self, _source: SourceId) -> bool {
                true
            }
        }
        let held = [json!("10"), json!("11")];
        let look = Look {
            rate: 48_000.0,
            sources: &Sequences,
            policies: Default::default(),
        };
        let mut multitrack = halves();
        let joined = intake(&multitrack, "join", &held, &look).to_json();
        assert_eq!(joined["refusal"], Value::Null, "{joined}");

        // a copy of the first, beside it
        multitrack.tracks[0].take_lanes[0].regions[1].content = multitrack.tracks[0].take_lanes[0]
            .regions[0]
            .content
            .clone();
        assert_eq!(
            intake(&multitrack, "join", &held, &look).to_json()["refusal"],
            json!("boxes of notes join only where each reads on from the one before")
        );
    }

    /// **What an edit of a box is told by is of its track**: what is read to
    /// find what moved names no box of another, and what moved is then the
    /// whole prop, as the window is told it.
    #[test]
    fn what_tells_an_edit_is_read_of_the_tracks_it_reaches() {
        let mut multitrack = halves();
        let mut other = multitrack.tracks[0].clone();
        other.id = NodeId(500);
        other.take_lanes[0].id = NodeId(501);
        for (k, region) in other.take_lanes[0].regions.iter_mut().enumerate() {
            region.id = NodeId(510 + k as u64);
        }
        multitrack.tracks.push(other);
        let sources = HashMap::new();
        let look = look(&sources);
        let reach = Reach {
            boxes: true,
            ..Reach::NONE
        };
        let names = reached(reach);
        let tracks = BTreeSet::from([multitrack.tracks[0].id]);
        let before = traces(&multitrack, &look, &[], &names, &tracks);
        let read = json!(before.iter().map(|(_, trace)| trace).collect::<Vec<_>>());
        assert!(!read.to_string().contains("51"), "{read}");
        multitrack.tracks[0].take_lanes[0].regions[1].position = Second(2.0);
        let after = traces(&multitrack, &look, &[], &names, &tracks);
        let moved = moved(&multitrack, &look, &[], &before, &after);
        let whole = props_with_lanes(&multitrack, &look, &[]);
        assert_eq!(moved.keys().collect::<Vec<_>>(), ["clips"]);
        assert_eq!(moved["clips"], whole["clips"]);
        assert_eq!(moved["clips"].as_array().unwrap().len(), 4 * SEPTUPLE);
    }
}
