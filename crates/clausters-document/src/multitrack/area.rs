//! **The area, and the policies a verb over it is told**: what a hand or a
//! script points at when it is not a region, and what changes what a verb
//! does to it.
//!
//! An **area** is a set of rectangles, each a span of time on one lane: a
//! track's content (the take lane that plays) or one of its curves. The
//! field's other selections are ways of making one: a **time range** is an
//! area over every lane of the tracks it covers ([`Area::range`]), and a
//! set of regions converts to the area their spans make on their lanes
//! ([`Area::of_regions`]) when a verb needs a span. So the verbs are written
//! over areas, once: [`delete`], [`insert`], [`crop`], and the area's copy and
//! paste (`super::copy`).
//!
//! **The policies are arguments**, never a gesture's hidden state
//! ([`Policies`]): a script passes them, and a window keeps the user's
//! current choice and passes it. Ripple says what closes up behind a delete
//! and moves for an insert; overlap what a region placed over another does
//! to it; automation follows whether the track's curves under a region go
//! where it goes; the paste mode what a paste does to what is under it.
//! Snap is resolved before a verb is told anything, since it is the
//! window's arithmetic on where a hand let go.
//!
//! **Every verb states its result as the edits that make it**: it works on a
//! copy of the multitrack, and what it answers is each take lane, each curve
//! and each marker it changed, stated whole ([`stated`]). One transaction,
//! so one undo puts the multitrack back; a region it cuts is cut as a split
//! cuts it (`edit::halves`), and a curve it cuts keeps every value outside
//! the cut ([`super::nodes::splice_points`]).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::edit::{self, MultitrackIntent};
use super::target::{self, CurveTarget};
use super::{Automation, Content, Defaults, Multitrack, Region, Span};
use crate::NodeId;
use crate::intent::{Against, Rules};
use crate::timebase::Second;

/// **One rectangle of an area**: a span of one lane of one track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// The track.
    pub track: NodeId,
    /// The curve of that track the rectangle is over; `None` for its
    /// content, the take lane that plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<NodeId>,
    /// Where it starts, in seconds.
    pub start: Second,
    /// Where it ends, exclusive.
    pub end: Second,
}

/// **An area**: rectangles over content lanes and curve lanes, independently
/// and possibly apart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    /// Its rectangles.
    #[serde(default)]
    pub rects: Vec<Rect>,
}

impl Area {
    /// **A time range as an area**: `span` over every lane of each of
    /// `tracks` (every track, when none is named), the content and each
    /// curve, shown or not, since a range's curves stay with its content.
    pub fn range(multitrack: &Multitrack, span: Span, tracks: &[NodeId]) -> Self {
        let mut rects = Vec::new();
        for track in &multitrack.tracks {
            if !tracks.is_empty() && !tracks.contains(&track.id) {
                continue;
            }
            let rect = |curve| Rect {
                track: track.id,
                curve,
                start: span.start,
                end: span.end,
            };
            rects.push(rect(None));
            rects.extend(track.automation.iter().map(|c| rect(Some(c.id))));
        }
        Self { rects }
    }

    /// **Regions as an area**: each one's span on its track's content.
    pub fn of_regions(multitrack: &Multitrack, regions: &[NodeId]) -> Self {
        let rects = regions
            .iter()
            .filter_map(|id| multitrack.locate(*id))
            .map(|(track, _, region)| Rect {
                track: track.id,
                curve: None,
                start: region.position,
                end: region.end(),
            })
            .collect();
        Self { rects }
    }

    /// The span from the earliest rectangle's start to the latest one's end.
    pub fn extent(&self) -> Option<Span> {
        let start = self.rects.iter().map(|r| r.start.0).reduce(f64::min)?;
        let end = self.rects.iter().map(|r| r.end.0).reduce(f64::max)?;
        Some(Span::new(Second(start), Second(end)))
    }

    /// Whether it covers no time on any lane.
    pub fn is_empty(&self) -> bool {
        self.rects.iter().all(|r| r.end <= r.start)
    }
}

/// **An area as a caller names it**: its rectangles, a time range over
/// tracks (every track when none is named), or regions: the three ways
/// [`Area`] is made, as a script's door reads them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Named {
    /// Rectangles, each over a lane.
    Rects {
        /// The rectangles.
        rects: Vec<Rect>,
    },
    /// A time range over tracks ([`Area::range`]).
    Range {
        /// `[start, end]`, in seconds.
        span: [Second; 2],
        /// The tracks; every one when empty.
        #[serde(default)]
        tracks: Vec<NodeId>,
    },
    /// Regions, by id ([`Area::of_regions`]).
    Regions {
        /// The regions.
        regions: Vec<NodeId>,
    },
}

impl Named {
    /// The area it names in `multitrack`.
    pub fn area(&self, multitrack: &Multitrack) -> Area {
        match self {
            Self::Rects { rects } => Area {
                rects: rects.clone(),
            },
            Self::Range { span, tracks } => {
                Area::range(multitrack, Span::new(span[0], span[1]), tracks)
            }
            Self::Regions { regions } => Area::of_regions(multitrack, regions),
        }
    }
}

/// **What closes up behind a delete, and moves for an insert.**
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ripple {
    /// Nothing moves: a delete leaves the gap it made. An insert always
    /// moves what is after it, on the area's lanes.
    #[default]
    Off,
    /// Each lane of the area closes its own gap; with automation following,
    /// the curves of a track whose content is in the area close with it.
    Track,
    /// Every lane of every track, and the markers, close the gap of the
    /// area's whole span.
    All,
}

/// **What a region placed over another does to it.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Overlap {
    /// Both stay, the newer on top, each with the fades it states.
    Layer,
    /// What is behind is cut away where the new one covers it.
    Replace,
    /// The two crossfade over the overlap ([`super::TakeLane::crossfaded`]).
    Crossfade,
}

/// **What a paste does to what is under it.**
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PasteMode {
    /// The pasted regions go over what is there, as the overlap policy says.
    #[default]
    Merge,
    /// The span it lands on is cleared first, on each lane it lands on.
    Overwrite,
    /// Time as long as the copy is opened where it lands, as an insert
    /// does, and the copy goes into it.
    Insert,
}

/// **The policies a verb is told**, each with the default that changes
/// nothing a verb did before it had them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policies {
    /// What closes up behind a delete, and moves for an insert.
    #[serde(default)]
    pub ripple: Ripple,
    /// What a region placed over another does to it; `None` is the
    /// multitrack's own default ([`Policies::overlap`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap: Option<Overlap>,
    /// Whether the curves of a region's track under it go where it goes: a
    /// move carries them, a copy takes them and a paste writes them.
    #[serde(default)]
    pub follows: bool,
    /// What a paste does to what is under it.
    #[serde(default)]
    pub paste: PasteMode,
}

impl Policies {
    /// **The overlap a verb applies**: the one stated, else the
    /// multitrack's [`Defaults::crossfade`](super::Defaults::crossfade):
    /// a crossfade while it is on, layers while it is off.
    pub fn overlap(&self, multitrack: &Multitrack) -> Overlap {
        self.overlap.unwrap_or(if multitrack.defaults.crossfade {
            Overlap::Crossfade
        } else {
            Overlap::Layer
        })
    }
}

/// **Ids past everything a multitrack names**, handed out in order, for the
/// regions a cut of it makes.
pub(super) struct Mint {
    next: u64,
    /// What the regions it numbers take where they state nothing.
    defaults: Defaults,
}

impl Mint {
    pub(super) fn new(multitrack: &Multitrack) -> Self {
        Self {
            next: super::ids::fresh(multitrack),
            defaults: multitrack.defaults.clone(),
        }
    }

    pub(super) fn next(&mut self) -> NodeId {
        let id = NodeId(self.next);
        self.next += 1;
        id
    }

    fn reserve(&mut self, count: usize) -> u64 {
        let first = self.next;
        self.next += count as u64;
        first
    }
}

/// **A region's window moved on by `by` seconds of the timeline**: what the
/// second half of a cut reads from. The region's signed rate scales the
/// timeline against the source's own seconds ([`Region::rate`]), so a
/// region read backwards moves its window back.
pub(super) fn advanced(region: &mut Region, by: f64) {
    let rate = region.rate();
    if let Content::Window { window, .. } = &mut region.content {
        window.start += by * rate;
    }
}

/// A region cut at `at`, inside it: the half before keeps its id, the half
/// after is a region of its own, reading on from where the first stops.
pub(super) fn cut(region: &Region, at: Second, mint: &mut Mint) -> (Region, Region) {
    let right = mint.next();
    let next = mint.reserve(region.automation.len());
    let (first, mut second) = edit::halves(region, at, region.id, right, next, &mint.defaults);
    advanced(&mut second, (at - region.position).0);
    (first, second)
}

/// **A lane's regions split at `[start, end)`**: what is outside the span
/// and what is inside, each piece a region whole ([`cut`]). A piece's edge
/// at the span faces what is no longer beside it, so it takes the
/// multitrack's default fade. **One piece of a region keeps its id**: the
/// inside one when `inside_keeps` (a crop keeps what it keeps), else the
/// first outside one (a delete keeps what it leaves).
pub(super) fn split_lane(
    regions: &[Region],
    start: Second,
    end: Second,
    mint: &mut Mint,
    inside_keeps: bool,
) -> (Vec<Region>, Vec<Region>) {
    let (mut outside, mut inside) = (Vec::new(), Vec::new());
    for region in regions {
        let (p, q) = (region.position, region.end());
        if q <= start || p >= end {
            outside.push(region.clone());
            continue;
        }
        if p >= start && q <= end {
            inside.push(region.clone());
            continue;
        }
        let mut pieces: Vec<(Region, bool)> = Vec::new();
        let mut rest = region.clone();
        if p < start {
            let (mut before, mut after) = cut(&rest, start, mint);
            before.fade_out = None;
            after.fade_in = None;
            pieces.push((before, false));
            rest = after;
        }
        if rest.end() > end {
            let (mut middle, mut after) = cut(&rest, end, mint);
            middle.fade_out = None;
            after.fade_in = None;
            pieces.push((middle, true));
            pieces.push((after, false));
        } else {
            pieces.push((rest, true));
        }
        // the first piece holds the region's id; give it to the one that keeps it
        let keeper = pieces
            .iter()
            .position(|(_, is_inside)| *is_inside == inside_keeps)
            .unwrap_or(0);
        if keeper != 0 {
            let taken = pieces[keeper].0.id;
            pieces[keeper].0.id = pieces[0].0.id;
            pieces[0].0.id = taken;
        }
        for (piece, is_inside) in pieces {
            if is_inside {
                inside.push(piece);
            } else {
                outside.push(piece);
            }
        }
    }
    (outside, inside)
}

/// The regions in the order a take lane keeps them.
pub(super) fn ordered(regions: &mut [Region]) {
    regions.sort_by(|a, b| {
        a.position
            .0
            .total_cmp(&b.position.0)
            .then(a.layer.cmp(&b.layer))
    });
}

/// **A span taken out of a lane**, the gap left (`close` false) or closed by
/// moving what is after it back (`close` true).
fn delete_lane(
    regions: &mut Vec<Region>,
    start: Second,
    end: Second,
    close: bool,
    mint: &mut Mint,
) {
    let (mut outside, _) = split_lane(regions, start, end, mint, false);
    if close {
        let by = end - start;
        for region in outside.iter_mut().filter(|r| r.position >= end) {
            region.position -= by;
        }
    }
    ordered(&mut outside);
    *regions = outside;
}

/// **Time opened in a lane** at `at`, `length` long: a region across it is
/// cut there, and what is after it moves on.
fn insert_lane(regions: &mut Vec<Region>, at: Second, length: Second, mint: &mut Mint) {
    let mut out = Vec::new();
    for region in regions.iter() {
        if region.position < at && region.end() > at {
            let (mut before, mut after) = cut(region, at, mint);
            before.fade_out = None;
            after.fade_in = None;
            out.push(before);
            out.push(after);
        } else {
            out.push(region.clone());
        }
    }
    for region in out.iter_mut().filter(|r| r.position >= at) {
        region.position += length;
    }
    ordered(&mut out);
    *regions = out;
}

/// **A curve's points spliced** ([`super::nodes::splice_points`]), and kept
/// in the shapes its port takes ([`target::conformed`]).
fn splice(
    curve: &mut Automation<Second>,
    start: f64,
    end: f64,
    inside: &[crate::Point<Second>],
    length: f64,
) {
    curve.points = super::nodes::splice_points(&curve.points, start, end, inside, length);
    super::curve_regions::spliced(&mut curve.regions, start, end, length);
    if let Some(takes) = target::takes(curve) {
        target::conformed(&takes, &mut curve.points);
    }
}

/// The track `id`'s index, or why there is none.
fn track_index(multitrack: &Multitrack, id: NodeId) -> Result<usize, String> {
    multitrack
        .tracks
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| format!("the area names track {}, which is not here", id.0))
}

/// **A lane of the area**, by track index: its content (`None`), or its curve.
fn lane_of(multitrack: &Multitrack, rect: &Rect) -> Result<(usize, Option<usize>), String> {
    let t = track_index(multitrack, rect.track)?;
    let curve = match rect.curve {
        None => None,
        Some(id) => Some(
            multitrack.tracks[t]
                .automation
                .iter()
                .position(|c| c.id == id)
                .ok_or_else(|| {
                    format!("the area names curve {}, which is not on its track", id.0)
                })?,
        ),
    };
    Ok((t, curve))
}

/// The take lane that plays on track `t`, as a list a verb rewrites.
fn content(multitrack: &mut Multitrack, t: usize) -> Option<&mut Vec<Region>> {
    multitrack.tracks[t]
        .active_take_lane_mut()
        .map(|lane| &mut lane.regions)
}

/// **Every take lane of track `t`**, the ones it does not play among them:
/// what a verb that opens, closes or crops *time* acts on, so a take stays
/// under the comp it was recorded for. A verb that takes regions out and
/// leaves their time is the comp's alone ([`content`]).
fn contents(multitrack: &mut Multitrack, t: usize) -> impl Iterator<Item = &mut Vec<Region>> {
    multitrack.tracks[t]
        .take_lanes
        .iter_mut()
        .map(|lane| &mut lane.regions)
}

/// **What a verb over the area found wrong with it**, before it acts.
fn checked(
    multitrack: &Multitrack,
    area: &Area,
) -> Result<Vec<(Rect, usize, Option<usize>)>, String> {
    if area.is_empty() {
        return Err("the area covers no time".into());
    }
    area.rects
        .iter()
        .filter(|r| r.end > r.start)
        .map(|r| lane_of(multitrack, r).map(|(t, c)| (*r, t, c)))
        .collect()
}

/// **Every lane closes or opens one span**: the whole of each track and the
/// markers, for a ripple over all tracks.
fn everything(
    multitrack: &mut Multitrack,
    mint: &mut Mint,
    act: &mut dyn FnMut(Lane<'_>, &mut Mint),
) {
    for track in &mut multitrack.tracks {
        for lane in &mut track.take_lanes {
            act(Lane::Content(&mut lane.regions), mint);
        }
        for curve in &mut track.automation {
            act(Lane::Curve(curve), mint);
        }
    }
}

/// One lane a verb acts on.
enum Lane<'a> {
    Content(&'a mut Vec<Region>),
    Curve(&'a mut Automation<Second>),
}

/// The curves of the tracks whose content is in the area and which the
/// area does not name: what follows a content lane's ripple.
fn followers(
    multitrack: &Multitrack,
    lanes: &[(Rect, usize, Option<usize>)],
) -> Vec<(Rect, usize, usize)> {
    let mut out = Vec::new();
    for (rect, t, curve) in lanes {
        if curve.is_some() {
            continue;
        }
        for (c, _) in multitrack.tracks[*t].automation.iter().enumerate() {
            let named = lanes.iter().any(|(_, t2, c2)| t2 == t && *c2 == Some(c));
            if !named {
                out.push((*rect, *t, c));
            }
        }
    }
    out
}

/// **Delete the area**: what is in it goes. With [`Ripple::Off`] the gap
/// stays; with [`Ripple::Track`] each lane of the area closes its own gap,
/// a track's content in every take lane it holds,
/// and while automation follows the curves of its tracks close with their
/// content; with [`Ripple::All`] every lane of every track and the markers
/// close the gap of the area's whole span, a marker inside it going.
pub fn delete(
    multitrack: &Multitrack,
    area: &Area,
    policies: &Policies,
) -> Result<Vec<MultitrackIntent>, String> {
    let lanes = checked(multitrack, area)?;
    let mut after = multitrack.clone();
    let mut mint = Mint::new(multitrack);
    match policies.ripple {
        Ripple::All => {
            let span = area.extent().expect("not empty");
            let (s, e) = (span.start, span.end);
            everything(&mut after, &mut mint, &mut |lane, mint| match lane {
                Lane::Content(regions) => delete_lane(regions, s, e, true, mint),
                Lane::Curve(curve) => splice(curve, s.0, e.0, &[], 0.0),
            });
            crate::marker::close(&mut after.markers, s, e);
            super::sections::closed(&mut after, s, e);
        }
        ripple => {
            let close = ripple == Ripple::Track;
            for (rect, t, curve) in &lanes {
                let (s, e) = (rect.start, rect.end);
                match curve {
                    None if close => {
                        for regions in contents(&mut after, *t) {
                            delete_lane(regions, s, e, true, &mut mint);
                        }
                    }
                    None => {
                        if let Some(regions) = content(&mut after, *t) {
                            delete_lane(regions, s, e, false, &mut mint);
                        }
                    }
                    Some(c) => {
                        let length = if close { 0.0 } else { (e - s).0 };
                        splice(&mut after.tracks[*t].automation[*c], s.0, e.0, &[], length);
                    }
                }
            }
            if close && policies.follows {
                for (rect, t, c) in followers(multitrack, &lanes) {
                    splice(
                        &mut after.tracks[t].automation[c],
                        rect.start.0,
                        rect.end.0,
                        &[],
                        0.0,
                    );
                }
            }
        }
    }
    Ok(stated(multitrack, &after))
}

/// **Regions taken out**, what a delete and a cut of them do: they go
/// whole, wherever they are, and the ripple closes the time they leave
/// empty. With [`Ripple::Off`] nothing moves; with [`Ripple::Track`] each
/// track closes what its playing lane no longer covers, its curves with it
/// while automation follows; with [`Ripple::All`] every lane, every curve,
/// the markers and the sections close what any of the tracks left.
///
/// **No other region goes or is cut**, which is where it is not [`delete`]
/// over their spans: time another region of the lane still covers stays, and
/// a region of another track over time that closes keeps its length.
pub fn remove(
    multitrack: &Multitrack,
    regions: &[NodeId],
    policies: &Policies,
) -> Vec<MultitrackIntent> {
    let mut after = multitrack.clone();
    for lane in after.tracks.iter_mut().flat_map(|t| &mut t.take_lanes) {
        lane.regions.retain(|r| !regions.contains(&r.id));
    }
    let left: Vec<Vec<(Second, Second)>> = multitrack
        .tracks
        .iter()
        .map(|track| {
            let lane = track.active_take_lane();
            emptied(lane.map_or(&[], |lane| &lane.regions), regions)
        })
        .collect();
    match policies.ripple {
        Ripple::Off => {}
        Ripple::Track => {
            for (track, gaps) in after.tracks.iter_mut().zip(&left) {
                for (s, e) in gaps.iter().rev() {
                    for lane in &mut track.take_lanes {
                        close_up(&mut lane.regions, *s, *e);
                    }
                    if policies.follows {
                        for curve in &mut track.automation {
                            splice(curve, s.0, e.0, &[], 0.0);
                        }
                    }
                }
            }
        }
        Ripple::All => {
            let mut mint = Mint::new(multitrack);
            for (s, e) in joined(left.concat()).into_iter().rev() {
                everything(&mut after, &mut mint, &mut |lane, _| match lane {
                    Lane::Content(regions) => close_up(regions, s, e),
                    Lane::Curve(curve) => splice(curve, s.0, e.0, &[], 0.0),
                });
                crate::marker::close(&mut after.markers, s, e);
                super::sections::closed(&mut after, s, e);
            }
        }
    }
    stated(multitrack, &after)
}

/// Spans in order, those that touch or overlap joined into one.
fn joined(mut spans: Vec<(Second, Second)>) -> Vec<(Second, Second)> {
    spans.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
    let mut out: Vec<(Second, Second)> = Vec::new();
    for (s, e) in spans {
        match out.last_mut() {
            Some(last) if s <= last.1 => {
                if e > last.1 {
                    last.1 = e;
                }
            }
            _ => out.push((s, e)),
        }
    }
    out
}

/// **The time a lane no longer covers once `gone` are out of it**: where
/// they were and none of those that stay is.
fn emptied(lane: &[Region], gone: &[NodeId]) -> Vec<(Second, Second)> {
    let spans = |held: bool| {
        joined(
            lane.iter()
                .filter(|r| gone.contains(&r.id) == held)
                .map(|r| (r.position, r.end()))
                .collect(),
        )
    };
    let stay = spans(false);
    let mut out = Vec::new();
    for (mut s, e) in spans(true) {
        for (p, q) in &stay {
            if *q <= s || *p >= e {
                continue;
            }
            if *p > s {
                out.push((s, *p));
            }
            s = *q;
        }
        if e > s {
            out.push((s, e));
        }
    }
    out
}

/// **A lane's regions moved by time closed from `start` to `end`**, whole:
/// one after it goes back by its length, and one that starts inside it to
/// where it starts.
fn close_up(regions: &mut [Region], start: Second, end: Second) {
    for region in regions.iter_mut() {
        if region.position >= end {
            region.position -= end - start;
        } else if region.position > start {
            region.position = start;
        }
    }
    ordered(regions);
}

/// **Insert time over the area**: on each lane of it, as much time as its
/// rectangle is long opens at its start, a region across that instant cut
/// there and what is after it moved on; a track's content, in every take
/// lane it holds. While automation follows, the
/// curves of a track whose content is in the area open with it; with
/// [`Ripple::All`] every lane and the markers open the area's whole span.
pub fn insert(
    multitrack: &Multitrack,
    area: &Area,
    policies: &Policies,
) -> Result<Vec<MultitrackIntent>, String> {
    let lanes = checked(multitrack, area)?;
    let mut after = multitrack.clone();
    let mut mint = Mint::new(multitrack);
    if policies.ripple == Ripple::All {
        let span = area.extent().expect("not empty");
        let (at, by) = (span.start, span.length());
        everything(&mut after, &mut mint, &mut |lane, mint| match lane {
            Lane::Content(regions) => insert_lane(regions, at, by, mint),
            Lane::Curve(curve) => splice(curve, at.0, at.0, &[], by.0),
        });
        crate::marker::open(&mut after.markers, at, by.0);
        super::sections::opened(&mut after, at, by);
        return Ok(stated(multitrack, &after));
    }
    for (rect, t, curve) in &lanes {
        let (at, by) = (rect.start, rect.end - rect.start);
        match curve {
            None => {
                for regions in contents(&mut after, *t) {
                    insert_lane(regions, at, by, &mut mint);
                }
            }
            Some(c) => splice(&mut after.tracks[*t].automation[*c], at.0, at.0, &[], by.0),
        }
    }
    if policies.follows {
        for (rect, t, c) in followers(multitrack, &lanes) {
            let by = (rect.end - rect.start).0;
            splice(
                &mut after.tracks[t].automation[c],
                rect.start.0,
                rect.start.0,
                &[],
                by,
            );
        }
    }
    Ok(stated(multitrack, &after))
}

/// **Crop to the area**: on each lane of it, what is outside its rectangle
/// goes, a region across an edge cut there, in every take lane of a track;
/// nothing moves. A curve keeps its
/// span, with a point at each edge on the value it had there, and holds
/// those values past them.
pub fn crop(multitrack: &Multitrack, area: &Area) -> Result<Vec<MultitrackIntent>, String> {
    let lanes = checked(multitrack, area)?;
    let mut after = multitrack.clone();
    let mut mint = Mint::new(multitrack);
    for (rect, t, curve) in &lanes {
        let (s, e) = (rect.start, rect.end);
        match curve {
            None => {
                for regions in contents(&mut after, *t) {
                    let (_, mut inside) = split_lane(regions, s, e, &mut mint, true);
                    ordered(&mut inside);
                    *regions = inside;
                }
            }
            Some(c) => {
                let held = &mut after.tracks[*t].automation[*c];
                let span = super::nodes::span_points(&held.points, s.0, e.0);
                held.points = span
                    .into_iter()
                    .map(|p| crate::Point {
                        at: Second(p.at.0 + s.0),
                        ..p
                    })
                    .collect();
            }
        }
    }
    Ok(stated(multitrack, &after))
}

/// A curve's span taken out of an area: its track, its target, the
/// rectangle and the points inside it.
pub(super) type TakenCurve = (usize, CurveTarget, Rect, Vec<crate::Point<Second>>);

/// The regions an area holds, each with its track's index.
pub(super) type TakenRegions = Vec<(usize, Region)>;

/// Where a region is: its track's index and its span.
type Placement = (usize, Second, Second);

/// **What lies in the area, taken out of a copy of the multitrack**: the
/// regions of each content rectangle, cut at its edges, and the span of each
/// curve rectangle. What an area's copy is made of (`super::copy`).
pub(super) fn taken(
    multitrack: &Multitrack,
    area: &Area,
) -> Result<(TakenRegions, Vec<TakenCurve>), String> {
    let lanes = checked(multitrack, area)?;
    let mut mint = Mint::new(multitrack);
    let (mut regions, mut curves) = (Vec::new(), Vec::new());
    for (rect, t, curve) in &lanes {
        let track = &multitrack.tracks[*t];
        match curve {
            None => {
                let Some(lane) = track.active_take_lane() else {
                    continue;
                };
                let (_, inside) = split_lane(&lane.regions, rect.start, rect.end, &mut mint, true);
                regions.extend(inside.into_iter().map(|r| (*t, r)));
            }
            Some(c) => {
                let held = &track.automation[*c];
                let Some(target) = CurveTarget::read(&held.target) else {
                    continue;
                };
                let span = super::nodes::span_points(&held.points, rect.start.0, rect.end.0);
                curves.push((*t, target, *rect, span));
            }
        }
    }
    Ok((regions, curves))
}

/// **The curve of track `t` that drives `target`**, by index, if it has one.
pub(super) fn curve_for(multitrack: &Multitrack, t: usize, target: &CurveTarget) -> Option<usize> {
    multitrack.tracks[t]
        .automation
        .iter()
        .position(|c| CurveTarget::read(&c.target).as_ref() == Some(target))
}

/// **A span of `points` written over a curve**: `inside`, measured from
/// `start`, replacing `[start, start + length]`, the curve outside unchanged.
pub(super) fn overwrite(
    curve: &mut Automation<Second>,
    start: f64,
    length: f64,
    inside: &[crate::Point<Second>],
) {
    splice(curve, start, start + length, inside, length);
}

/// **The span a paste lands on cleared or opened first**, as its mode says:
/// an overwrite clears `[at, at + length)` on each of `lanes`, an insert
/// opens it there (on every lane, and the markers, under a ripple over all
/// tracks). A merge does nothing first.
pub(super) fn make_room(
    multitrack: &mut Multitrack,
    lanes: &[(usize, Option<usize>)],
    at: Second,
    length: Second,
    policies: &Policies,
    mint: &mut Mint,
) {
    if length <= Second(0.0) {
        return;
    }
    match policies.paste {
        PasteMode::Merge => {}
        PasteMode::Overwrite => {
            for (t, curve) in lanes {
                match curve {
                    None => {
                        if let Some(regions) = content(multitrack, *t) {
                            delete_lane(regions, at, at + length, false, mint);
                        }
                    }
                    Some(c) => splice(
                        &mut multitrack.tracks[*t].automation[*c],
                        at.0,
                        (at + length).0,
                        &[],
                        length.0,
                    ),
                }
            }
        }
        PasteMode::Insert if policies.ripple == Ripple::All => {
            everything(multitrack, mint, &mut |lane, mint| match lane {
                Lane::Content(regions) => insert_lane(regions, at, length, mint),
                Lane::Curve(curve) => splice(curve, at.0, at.0, &[], length.0),
            });
            crate::marker::open(&mut multitrack.markers, at, length.0);
            super::sections::opened(multitrack, at, length);
        }
        PasteMode::Insert => {
            let mut done: Vec<usize> = Vec::new();
            for (t, _) in lanes {
                if done.contains(t) {
                    continue;
                }
                done.push(*t);
                for regions in contents(multitrack, *t) {
                    insert_lane(regions, at, length, mint);
                }
                for curve in &mut multitrack.tracks[*t].automation {
                    splice(curve, at.0, at.0, &[], length.0);
                }
            }
        }
    }
}

/// **An edit of regions settled by the policies**: what a move, a paste or
/// any edit a hand or a script made of regions does beyond itself. While
/// automation follows, a region that went elsewhere takes the span of each
/// curve of its track under it, written over the curve of the same port
/// where it went, and the span it left keeps the values around it; the
/// overlap policy then cuts away what is behind a region that moved
/// ([`Overlap::Replace`]) or crossfades the two ([`Overlap::Crossfade`]).
/// Whatever the policy, a crossfade already there follows its overlap and
/// goes with it.
/// Answers `intents` with what they made follow, in one transaction.
pub fn settle(
    before: &Multitrack,
    mut intents: Vec<MultitrackIntent>,
    policies: &Policies,
) -> Vec<MultitrackIntent> {
    if intents.is_empty() {
        return intents;
    }
    let overlap = policies.overlap(before);
    if policies.follows || overlap == Overlap::Replace {
        let mut middle = before.clone();
        for intent in &intents {
            edit::apply(&mut middle, intent, &Against::unstated(), &Rules::none());
        }
        let mut after = middle.clone();
        if policies.follows {
            follow(before, &mut after, |_| true);
        }
        if overlap == Overlap::Replace {
            replace_behind(before, &mut after);
        }
        intents.extend(stated(&middle, &after));
    }
    let crossed = super::picture::crossfaded(before, &intents, overlap == Overlap::Crossfade);
    intents.extend(crossed);
    intents
}

/// Where each region is: its track's index and its span.
fn placements(multitrack: &Multitrack) -> HashMap<NodeId, Placement> {
    let mut out = HashMap::new();
    for (t, track) in multitrack.tracks.iter().enumerate() {
        for region in track.take_lanes.iter().flat_map(|lane| &lane.regions) {
            out.entry(region.id)
                .or_insert((t, region.position, region.length));
        }
    }
    out
}

/// The regions `after` holds whose place differs from `before`'s, each with
/// where it was (`None` for one that is new) and where it is.
fn moved(before: &Multitrack, after: &Multitrack) -> Vec<(NodeId, Option<Placement>, Placement)> {
    let (was, now) = (placements(before), placements(after));
    after
        .regions()
        .filter_map(|region| {
            let (was, now) = (was.get(&region.id).copied(), *now.get(&region.id)?);
            (was != Some(now)).then_some((region.id, was, now))
        })
        .collect()
}

/// **Automation follows**: each region that moved (and kept its length)
/// carries the span of its old track's curves under it to the curves of
/// the same port on its new track. Every span is taken before any is put
/// down, so regions that move together, one to where another was, keep each
/// its own. The curves of a track that is none of `carried`'s went with
/// their boxes already.
pub(super) fn follow(
    before: &Multitrack,
    after: &mut Multitrack,
    carried: impl Fn(&super::Track) -> bool,
) {
    let mut taken = Vec::new();
    for (_, was, (to, position, now)) in moved(before, after) {
        let Some((from, start, length)) = was else {
            continue;
        };
        if now != length || !carried(&before.tracks[from]) {
            continue;
        }
        let (s, e) = (start.0, (start + length).0);
        for curve in &before.tracks[from].automation {
            let Some(target) = CurveTarget::read(&curve.target) else {
                continue;
            };
            let span = super::nodes::span_points(&curve.points, s, e);
            if span.is_empty() {
                continue;
            }
            // the span it left keeps the values around it
            if let Some(c) = curve_for(after, from, &target) {
                let held = &mut after.tracks[from].automation[c];
                splice(held, s, e, &[], e - s);
            }
            taken.push((to, target, position.0, length.0, span));
        }
    }
    for (to, target, position, length, span) in taken {
        if let Some(c) = curve_for(after, to, &target) {
            let curve = &mut after.tracks[to].automation[c];
            overwrite(curve, position, length, &span);
        }
    }
}

/// **What is behind a region that moved is cut away** where it covers it,
/// on its take lane; regions that moved together stay layered over each
/// other.
fn replace_behind(before: &Multitrack, after: &mut Multitrack) {
    let moved: HashSet<NodeId> = moved(before, after)
        .into_iter()
        .map(|(id, ..)| id)
        .collect();
    if moved.is_empty() {
        return;
    }
    let mut mint = Mint::new(after);
    for track in &mut after.tracks {
        for lane in &mut track.take_lanes {
            let over: Vec<(Second, Second)> = lane
                .regions
                .iter()
                .filter(|r| moved.contains(&r.id))
                .map(|r| (r.position, r.end()))
                .collect();
            if over.is_empty() {
                continue;
            }
            let (mut kept, mut behind): (Vec<Region>, Vec<Region>) =
                lane.regions.drain(..).partition(|r| moved.contains(&r.id));
            for (s, e) in over {
                behind = split_lane(&behind, s, e, &mut mint, false).0;
            }
            kept.extend(behind);
            ordered(&mut kept);
            lane.regions = kept;
        }
    }
}

/// Where each of `regions` is, in the order of their ids.
fn placed_and_read(regions: &[Region]) -> Vec<(NodeId, Second, Second, bool, &Content)> {
    let mut out: Vec<_> = regions
        .iter()
        .map(|r| (r.id, r.position, r.length, r.reverse, &r.content))
        .collect();
    out.sort_by_key(|(id, ..)| *id);
    out
}

/// **What changed from `before` to `after`, stated whole**: each take lane
/// whose regions differ, each track curve whose points differ, each marker
/// that moved and each that went, the sections when they moved, and the
/// tracks whole when a curve's regions moved. The one way a verb here
/// answers, so what it did is the edits that undo it.
///
/// **A lane whose regions changed place is stated with its crossfades
/// following** (`TakeLane::follow_overlaps`): each as long as the overlap
/// left, and none where there is no overlap, so no verb leaves a crossfade
/// behind, nor the butt edge of a cut whose other half is gone.
pub fn stated(before: &Multitrack, after: &Multitrack) -> Vec<MultitrackIntent> {
    let mut out = Vec::new();
    for lane in after.tracks.iter().flat_map(|t| t.take_lanes.iter()) {
        let was = before.take_lane(lane.id).map(|(_, l)| &l.regions);
        if was == Some(&lane.regions) {
            continue;
        }
        let mut lane = lane.clone();
        if let Some((_, was)) = before.take_lane(lane.id) {
            let pieces = lane.pieces_of(was);
            lane.keep_stack(was, &pieces);
        }
        if was.is_none_or(|was| placed_and_read(was) != placed_and_read(&lane.regions)) {
            lane.follow_overlaps(&after.defaults);
        }
        out.push(MultitrackIntent::SetTakeLane {
            take_lane: lane.id,
            regions: lane.regions,
        });
    }
    for curve in after.tracks.iter().flat_map(|t| t.automation.iter()) {
        let was = before.automation(curve.id).map(|c| &c.points);
        if was != Some(&curve.points) {
            out.push(MultitrackIntent::SetAutomation {
                automation: curve.id,
                points: curve.points.clone(),
            });
        }
    }
    for marker in &after.markers {
        let was = before.markers.iter().find(|m| m.id == marker.id);
        if was.map(|m| (m.at, &m.name)) != Some((marker.at, &marker.name)) {
            out.push(MultitrackIntent::SetMarker {
                marker: marker.id,
                at: marker.at,
                name: marker.name.clone(),
                color: marker.color.clone(),
            });
        }
    }
    for marker in &before.markers {
        if !after.markers.iter().any(|m| m.id == marker.id) {
            out.push(MultitrackIntent::RemoveMarker { marker: marker.id });
        }
    }
    if after.sections != before.sections || after.chain != before.chain {
        out.push(MultitrackIntent::SetSections {
            sections: after.sections.clone(),
            chain: after.chain.clone(),
        });
    }
    // a curve region is its curve's, and a curve is stated whole with its
    // track
    let regions = |m: &Multitrack| -> Vec<Vec<super::curve_regions::CurveRegion<Second>>> {
        m.tracks
            .iter()
            .flat_map(|t| t.automation.iter())
            .map(|c| c.regions.clone())
            .collect()
    };
    if regions(after) != regions(before) {
        out.push(MultitrackIntent::SetTracks {
            tracks: after.tracks.clone(),
        });
    }
    out
}

#[cfg(test)]
mod tests;
