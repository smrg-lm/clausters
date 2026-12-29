//! **The standard verbs over regions**, each the edits it makes.
//!
//! What a hand does to the boxes it holds and a script to the regions it
//! names is one verb here, answered as the edits that make it, in one
//! transaction ([`super::area::stated`], then [`super::area::settle`] for
//! what moves): nudge, spot, duplicate, repeat, fill, mute, lock, trim to a
//! range, slip, quantize, align, split at instants, strip what is silent,
//! reverse, a stretch and a transposition, the pitch and the formants
//! kept, the channel matrix and the polarity, normalize, paste
//! attributes, propagate, replace the source, region groups and linked
//! copies, the snap point and the timebase. None of them reads samples: a
//! verb that needs them (normalize, a split at transients, a strip of
//! silence) is handed what was measured, and the measuring is whoever holds
//! the samples'.
//!
//! Three relations reach further than the regions named, each by one rule:
//!
//! - **a region group is acted on whole** ([`grouped`]): a verb over one of
//!   its members is a verb over all of them;
//! - **a linked copy shares what it reads** ([`linked`]): a verb that changes
//!   what a region reads (its content, its reverse, its matrix, its pitch)
//!   changes it in
//!   every copy linked to it, and only there;
//! - **a lock is respected** ([`super::lock::editable`]): a region whose lock
//!   holds what a verb changes is left as it is, the others acted on.

use clausters_core::graphs::mixer;

use super::area::{self, Mint, Policies};
use super::behaviour::Facet;
use super::edit::MultitrackIntent;
use super::effects::ChainOwner;
use super::lock::{self, Held};
use super::parameters::{Parameter, Values};
use super::{Content, Fade, Lock, Matrix, Multitrack, Region, Timebase};
use crate::timebase::Second;
use crate::{NodeId, SourceId, SourceRef};

/// What a verb answers: the edits that make it, or why it cannot be done.
pub type Edits = Result<Vec<MultitrackIntent>, String>;

/// **What a verb that copies regions answers**: the edits, and the copies
/// they make, by their new identities.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Copies {
    /// The edits.
    pub intents: Vec<MultitrackIntent>,
    /// The copies, in the order they were made.
    pub regions: Vec<NodeId>,
}

/// **Numbers past every one a multitrack's regions use** for a relation, a
/// region group or a set of linked copies, handed out in order.
pub struct Groups {
    next: u64,
    taken: Vec<(u64, u64)>,
}

impl Groups {
    /// Numbers for region groups.
    pub fn new(multitrack: &Multitrack) -> Self {
        Self::past(multitrack.regions().filter_map(|r| r.group))
    }

    /// Numbers for linked copies.
    pub fn links(multitrack: &Multitrack) -> Self {
        Self::past(multitrack.regions().filter_map(|r| r.link))
    }

    fn past(used: impl Iterator<Item = u64>) -> Self {
        Self {
            next: used.max().map_or(1, |n| n + 1),
            taken: Vec::new(),
        }
    }

    /// A number nothing uses.
    pub fn fresh(&mut self) -> u64 {
        let n = self.next;
        self.next += 1;
        n
    }

    /// **The number a copy of what used `old` uses**: the same one for every
    /// copy of it made together, so the copies of a group are a group.
    pub fn instead_of(&mut self, old: u64) -> u64 {
        if let Some((_, new)) = self.taken.iter().find(|(o, _)| *o == old) {
            return *new;
        }
        let new = self.fresh();
        self.taken.push((old, new));
        new
    }
}

/// **The regions of `ids` with every member of their groups**, in the
/// multitrack's order, each once.
pub fn grouped(multitrack: &Multitrack, ids: &[NodeId]) -> Vec<NodeId> {
    let groups: Vec<u64> = ids
        .iter()
        .filter_map(|id| multitrack.locate(*id).and_then(|(_, _, r)| r.group))
        .collect();
    multitrack
        .regions()
        .filter(|r| ids.contains(&r.id) || r.group.is_some_and(|g| groups.contains(&g)))
        .map(|r| r.id)
        .collect()
}

/// **The regions of `ids` with every copy linked to them**, in the
/// multitrack's order, each once.
pub fn linked(multitrack: &Multitrack, ids: &[NodeId]) -> Vec<NodeId> {
    let links: Vec<u64> = ids
        .iter()
        .filter_map(|id| multitrack.locate(*id).and_then(|(_, _, r)| r.link))
        .collect();
    multitrack
        .regions()
        .filter(|r| ids.contains(&r.id) || r.link.is_some_and(|l| links.contains(&l)))
        .map(|r| r.id)
        .collect()
}

/// The region with this id, to be edited.
pub(super) fn region_mut(multitrack: &mut Multitrack, id: NodeId) -> Option<&mut Region> {
    multitrack
        .tracks
        .iter_mut()
        .flat_map(|t| t.take_lanes.iter_mut())
        .flat_map(|l| l.regions.iter_mut())
        .find(|r| r.id == id)
}

fn region(multitrack: &Multitrack, id: NodeId) -> Option<&Region> {
    multitrack.locate(id).map(|(_, _, r)| r)
}

/// **The regions a verb reaches**: `ids` with their groups (and their linked
/// copies, for a verb that changes what they read), less the ones whose lock
/// holds what it changes. Refused when none is left.
fn reach(
    multitrack: &Multitrack,
    ids: &[NodeId],
    held: Held,
    content: bool,
) -> Result<Vec<NodeId>, String> {
    if ids.is_empty() {
        return Err("no region is given".into());
    }
    let mut all = grouped(multitrack, ids);
    if content {
        all = linked(multitrack, &all);
    }
    if all.is_empty() {
        return Err("none of these is a region of the multitrack".into());
    }
    let open = lock::editable(multitrack, &all, held);
    if open.is_empty() {
        return Err("every region given is locked".into());
    }
    Ok(open)
}

/// The edits from `before` to `after`, the lanes kept in order: what a verb
/// that only rewrites regions answers.
fn edits(before: &Multitrack, mut after: Multitrack) -> Vec<MultitrackIntent> {
    for lane in after
        .tracks
        .iter_mut()
        .flat_map(|t| t.take_lanes.iter_mut())
    {
        area::ordered(&mut lane.regions);
    }
    area::stated(before, &after)
}

/// [`edits`], with what a move makes follow ([`area::settle`]).
fn moves(before: &Multitrack, after: Multitrack, policies: &Policies) -> Vec<MultitrackIntent> {
    area::settle(before, edits(before, after), policies)
}

/// Each region of `ids` changed by `change`, answered as the edits.
fn each(
    multitrack: &Multitrack,
    ids: &[NodeId],
    mut change: impl FnMut(&mut Region),
) -> Vec<MultitrackIntent> {
    let mut after = multitrack.clone();
    for id in ids {
        if let Some(r) = region_mut(&mut after, *id) {
            change(r);
        }
    }
    edits(multitrack, after)
}

// ---- placement ----

/// **The regions moved by `by` seconds**, each group whole, the earliest
/// stopping at the multitrack's start. The track's curves under them follow
/// as the policies say.
pub fn nudge(multitrack: &Multitrack, ids: &[NodeId], by: f64, policies: &Policies) -> Edits {
    let ids = reach(multitrack, ids, Held::Position, false)?;
    let earliest = ids
        .iter()
        .filter_map(|id| region(multitrack, *id))
        .map(|r| r.position.get())
        .fold(f64::INFINITY, f64::min);
    let by = by.max(-earliest);
    if by == 0.0 {
        return Ok(Vec::new());
    }
    let mut after = multitrack.clone();
    for id in &ids {
        if let Some(r) = region_mut(&mut after, *id) {
            r.position = Second(r.position.get() + by);
        }
    }
    Ok(moves(multitrack, after, policies))
}

/// **The regions spotted at `at`**: the earliest one's snap point lands
/// there, the others keeping where they are from it.
pub fn spot(multitrack: &Multitrack, ids: &[NodeId], at: Second, policies: &Policies) -> Edits {
    let all = reach(multitrack, ids, Held::Position, false)?;
    let first = all
        .iter()
        .filter_map(|id| region(multitrack, *id))
        .map(|r| r.position.get() + r.snap.get())
        .fold(f64::INFINITY, f64::min);
    nudge(multitrack, &all, at.get() - first, policies)
}

/// **Each region at the instant its material was recorded at**: its
/// source's time stamp (the second of the timeline it was recorded at,
/// `stamp`) plus the second of the source its own zero reads. A region read
/// backwards, or over a source with no time stamp, stays where it is;
/// refused when none of them has one.
pub fn spot_stamped(
    multitrack: &Multitrack,
    ids: &[NodeId],
    stamp: &dyn Fn(SourceId) -> Option<f64>,
    policies: &Policies,
) -> Edits {
    let all = reach(multitrack, ids, Held::Position, false)?;
    let mut after = multitrack.clone();
    let mut any = false;
    for id in &all {
        let Some(r) = region_mut(&mut after, *id) else {
            continue;
        };
        let Content::Window { window, .. } = &r.content else {
            continue;
        };
        if r.reverse {
            continue;
        }
        if let Some(at) = stamp(window.source.source) {
            r.position = Second((at + window.start).max(0.0));
            any = true;
        }
    }
    if !any {
        return Err("none of these regions reads a source with a time stamp".into());
    }
    Ok(moves(multitrack, after, policies))
}

/// The span the regions of `ids` cover, from the earliest start to the
/// latest end.
fn span(multitrack: &Multitrack, ids: &[NodeId]) -> Option<(f64, f64)> {
    let regions: Vec<&Region> = ids
        .iter()
        .filter_map(|id| region(multitrack, *id))
        .collect();
    if regions.is_empty() {
        return None;
    }
    let start = regions
        .iter()
        .map(|r| r.position.get())
        .fold(f64::INFINITY, f64::min);
    let end = regions.iter().map(|r| r.end().get()).fold(0.0, f64::max);
    Some((start, end))
}

/// **The regions copied `times` times one after the other**, each copy
/// starting where the one before ends (the span the regions cover), on the
/// tracks they are on: a paste of their copy ([`super::copy`]), with the
/// track's curves under them while automation follows. `linked` makes each
/// region and its copies linked copies of one another.
pub fn repeat(
    multitrack: &Multitrack,
    ids: &[NodeId],
    times: usize,
    linked_copies: bool,
    policies: &Policies,
) -> Result<Copies, String> {
    let all = reach(multitrack, ids, Held::Rest, false)?;
    repeated(multitrack, &all, times, linked_copies, policies).map(|(copies, _)| copies)
}

/// [`repeat`], answering too what it made of the multitrack.
fn repeated(
    multitrack: &Multitrack,
    ids: &[NodeId],
    times: usize,
    linked_copies: bool,
    policies: &Policies,
) -> Result<(Copies, Multitrack), String> {
    let (start, end) =
        span(multitrack, ids).ok_or("none of these is a region of the multitrack")?;
    let length = end - start;
    if length <= 0.0 {
        return Err("these regions cover no time".into());
    }
    let copied = super::copy::copy(multitrack, ids, "", &|_| None, policies.follows)
        .ok_or("none of these is a region of the multitrack")?;
    let mut out = Copies::default();
    let mut work = multitrack.clone();
    for k in 1..=times {
        let landing = super::copy::Landing {
            at: Second(start + k as f64 * length),
            onto: None,
        };
        let pasted = super::copy::paste(&work, &copied, landing, "", &|_| None, policies)?;
        for intent in &pasted.intents {
            super::edit::apply(
                &mut work,
                intent,
                &crate::intent::Against::unstated(),
                &crate::intent::Rules::none(),
            );
        }
        out.intents.extend(pasted.intents);
        out.regions.extend(pasted.regions);
    }
    if linked_copies {
        let before = work.clone();
        let mut links = Groups::links(&work);
        for id in ids {
            let Some((track, _, original)) = multitrack.locate(*id) else {
                continue;
            };
            let (track, original) = (track.id, original.clone());
            let link = original.link.unwrap_or_else(|| links.fresh());
            let copies: Vec<NodeId> = work
                .tracks
                .iter()
                .filter(|t| t.id == track)
                .flat_map(|t| t.take_lanes.iter())
                .flat_map(|l| l.regions.iter())
                .filter(|r| {
                    multitrack.locate(r.id).is_none() && r.content == original.content && {
                        let k = (r.position.get() - original.position.get()) / length;
                        k >= 0.5 && (k - k.round()).abs() < 1e-9
                    }
                })
                .map(|r| r.id)
                .chain(std::iter::once(original.id))
                .collect();
            for copy in copies {
                if let Some(r) = region_mut(&mut work, copy) {
                    r.link = Some(link);
                }
            }
        }
        out.intents.extend(area::stated(&before, &work));
    }
    Ok((out, work))
}

/// **The regions copied one after the other until `until`**, the last copy
/// cut where the range ends.
pub fn fill(
    multitrack: &Multitrack,
    ids: &[NodeId],
    until: Second,
    policies: &Policies,
) -> Result<Copies, String> {
    let all = reach(multitrack, ids, Held::Rest, false)?;
    let (start, end) =
        span(multitrack, &all).ok_or("none of these is a region of the multitrack")?;
    let length = end - start;
    if length <= 0.0 {
        return Err("these regions cover no time".into());
    }
    if until.get() <= end {
        return Err("the range ends before these regions do".into());
    }
    let times = ((until.get() - start) / length).ceil() as usize - 1;
    let (mut out, work) = repeated(multitrack, &all, times, false, policies)?;
    // what passes the range's end is cut there
    let mut cut = work.clone();
    for r in cut
        .tracks
        .iter_mut()
        .flat_map(|t| t.take_lanes.iter_mut())
        .flat_map(|l| l.regions.iter_mut())
        .filter(|r| multitrack.locate(r.id).is_none())
    {
        if r.end() > until && r.position < until {
            r.length = until - r.position;
        }
    }
    out.intents.extend(area::stated(&work, &cut));
    Ok(out)
}

/// **The regions muted** (or unmuted), each group whole: `None` mutes them
/// all unless every one is muted, which unmutes them.
pub fn mute(multitrack: &Multitrack, ids: &[NodeId], muted: Option<bool>) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, false)?;
    let muted = muted.unwrap_or_else(|| {
        !all.iter()
            .filter_map(|id| region(multitrack, *id))
            .all(|r| r.muted)
    });
    Ok(each(multitrack, &all, |r| r.muted = muted))
}

/// **The fade in (`rise`) or the fade out of each region given its shape**,
/// each group whole: an `envshape` number, and the curvature the bent shape
/// reads. The length stays, and with it whether it is a crossfade's; a region
/// on the multitrack's default takes a fade of its own.
pub fn shape_fade(
    multitrack: &Multitrack,
    ids: &[NodeId],
    rise: bool,
    shape: i32,
    curve: f64,
) -> Edits {
    if ids.is_empty() {
        return Err("no region is given".into());
    }
    let mut out = Vec::new();
    for id in grouped(multitrack, ids) {
        let Some((_, lane, held)) = multitrack.locate(id) else {
            continue;
        };
        let (fade_in, fade_out) = lane.edges(held, &multitrack.defaults);
        let shaped = |own: &Option<Fade>, edge: &super::Edge| Some(edge.shaped(own, shape, curve));
        let (own_in, own_out) = (held.fade_in.clone(), held.fade_out.clone());
        let (edge, fades) = if rise {
            (fade_in, (shaped(&own_in, &fade_in), own_out))
        } else {
            (fade_out, (own_in, shaped(&own_out, &fade_out)))
        };
        // an edge that sounds so already is left as the region states it
        if edge.shape != shape || (edge.curve - curve).abs() > 1e-9 {
            out.push(MultitrackIntent::FadeRegion {
                region: id,
                fade_in: fades.0,
                fade_out: fades.1,
            });
        }
    }
    Ok(out)
}

/// **Two regions of one take lane that cross**: one fades out while the other
/// fades in, over `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// The region that ends in it.
    pub out: NodeId,
    /// The region that begins in it.
    pub into: NodeId,
    pub start: Second,
    pub end: Second,
}

/// **The crossing the regions `ids` name**: the one between two of them, or
/// the one at the end of the first that has a neighbour over it, or else at
/// its start. A region inside another crosses it nowhere, as the automatic
/// crossfade has it ([`TakeLane::crossfaded`](super::TakeLane::crossfaded)),
/// and so does a muted one.
pub fn crossing(multitrack: &Multitrack, ids: &[NodeId]) -> Option<Crossing> {
    let mut found: Vec<Crossing> = Vec::new();
    for id in ids {
        let Some((_, lane, held)) = multitrack.locate(*id) else {
            continue;
        };
        let across = |out: &Region, into: &Region| {
            (!out.muted
                && !into.muted
                && out.position < into.position
                && into.position < out.end()
                && out.end() < into.end())
            .then(|| Crossing {
                out: out.id,
                into: into.id,
                start: into.position,
                end: out.end(),
            })
        };
        let others = || lane.regions.iter().filter(|r| r.id != *id);
        found.extend(others().filter_map(|r| across(held, r)));
        found.extend(others().filter_map(|r| across(r, held)));
    }
    let both = |c: &&Crossing| ids.contains(&c.out) && ids.contains(&c.into);
    found.iter().find(both).or(found.first()).copied()
}

/// **The regions locked** as `lock` says, each group whole: [`Lock::OPEN`]
/// unlocks them.
pub fn lock(multitrack: &Multitrack, ids: &[NodeId], lock: Lock) -> Edits {
    if ids.is_empty() {
        return Err("no region is given".into());
    }
    let all = grouped(multitrack, ids);
    Ok(each(multitrack, &all, |r| r.lock = lock))
}

/// **Each region trimmed to `[start, end)`**: its left edge pulled to
/// `start` and its right edge to `end` where it reaches past them, either
/// left out; a region outside the range is left as it is.
pub fn trim_to(
    multitrack: &Multitrack,
    ids: &[NodeId],
    start: Option<Second>,
    end: Option<Second>,
    policies: &Policies,
) -> Edits {
    let all = reach(multitrack, ids, Held::Length, false)?;
    let mut out = Vec::new();
    for id in &all {
        let Some(held) = region(multitrack, *id) else {
            continue;
        };
        let from = start.map_or(held.position, |s| held.position.max(s));
        let to = end.map_or(held.end(), |e| held.end().min(e));
        if to <= from || (from == held.position && to == held.end()) {
            continue;
        }
        if from != held.position && held.lock.holds_position() {
            continue;
        }
        let mut moved = held.clone();
        area::advanced(&mut moved, (from - held.position).get());
        out.push(MultitrackIntent::TrimRegion {
            region: *id,
            position: from,
            length: to - from,
            content: (from != held.position).then_some(moved.content),
        });
    }
    Ok(area::settle(multitrack, out, policies))
}

/// **The content slid under the regions by `by` seconds of the timeline**:
/// what plays moves later by `by` (earlier, for a negative one) while the
/// region stays where it is. Linked copies slide with them.
pub fn slip(multitrack: &Multitrack, ids: &[NodeId], by: f64) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, true)?;
    Ok(each(multitrack, &all, |r| area::advanced(r, -by)))
}

/// **What a group moves by when one of its members is aligned**: the
/// regions of `ids` in units (each group whole, each other region alone),
/// each unit's earliest member first.
fn units(multitrack: &Multitrack, ids: &[NodeId]) -> Vec<Vec<NodeId>> {
    let mut out: Vec<(Option<u64>, Vec<NodeId>)> = Vec::new();
    for id in ids {
        let Some(r) = region(multitrack, *id) else {
            continue;
        };
        match r
            .group
            .and_then(|g| out.iter_mut().find(|(k, _)| *k == Some(g)))
        {
            Some((_, members)) => members.push(*id),
            None => out.push((r.group, vec![*id])),
        }
    }
    for (_, members) in &mut out {
        members.sort_by(|a, b| {
            let at = |id: &NodeId| region(multitrack, *id).map_or(0.0, |r| r.position.get());
            at(a).total_cmp(&at(b))
        });
    }
    out.into_iter().map(|(_, members)| members).collect()
}

/// Each unit moved so `place` of its earliest member lands where `to` says.
fn aligned(
    multitrack: &Multitrack,
    ids: &[NodeId],
    place: impl Fn(&Region) -> f64,
    to: impl Fn(f64) -> f64,
    policies: &Policies,
) -> Edits {
    let all = reach(multitrack, ids, Held::Position, false)?;
    let mut after = multitrack.clone();
    for unit in units(multitrack, &all) {
        let Some(first) = region(multitrack, unit[0]) else {
            continue;
        };
        let was = place(first);
        let by = (to(was) - was).max(-first.position.get());
        for id in &unit {
            if let Some(r) = region_mut(&mut after, *id) {
                r.position = Second(r.position.get() + by);
            }
        }
    }
    Ok(moves(multitrack, after, policies))
}

/// **Each region's snap point onto the grid** (`grid` the line nearest an
/// instant), each group moved whole by its earliest member's.
pub fn quantize(
    multitrack: &Multitrack,
    ids: &[NodeId],
    grid: &dyn Fn(f64) -> f64,
    policies: &Policies,
) -> Edits {
    aligned(
        multitrack,
        ids,
        |r| r.position.get() + r.snap.get(),
        grid,
        policies,
    )
}

/// Which instant of a region [`align`] puts in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Its start.
    Start,
    /// Its end.
    End,
    /// Its snap point.
    Snap,
}

impl Edge {
    /// The edge a word names: `"start"`, `"end"` or `"snap"`.
    pub fn named(name: &str) -> Result<Edge, String> {
        match name {
            "start" => Ok(Edge::Start),
            "end" => Ok(Edge::End),
            "snap" => Ok(Edge::Snap),
            other => Err(format!("a region has no edge called {other:?}")),
        }
    }

    fn of(self, r: &Region) -> f64 {
        match self {
            Edge::Start => r.position.get(),
            Edge::End => r.end().get(),
            Edge::Snap => r.position.get() + r.snap.get(),
        }
    }
}

/// **Each region's `edge` at `to`**, each group moved whole by its earliest
/// member's.
pub fn align(
    multitrack: &Multitrack,
    ids: &[NodeId],
    edge: Edge,
    to: Second,
    policies: &Policies,
) -> Edits {
    aligned(multitrack, ids, |r| edge.of(r), |_| to.get(), policies)
}

// ---- cuts ----

/// **Each region split at every one of `instants` inside it**: the pieces
/// regions whole, reading on from each other, the first keeping its id.
pub fn split_at(multitrack: &Multitrack, ids: &[NodeId], instants: &[Second]) -> Edits {
    let all = reach(multitrack, ids, Held::Length, false)?;
    let mut sorted = instants.to_vec();
    sorted.sort_by(|a, b| a.get().total_cmp(&b.get()));
    let mut after = multitrack.clone();
    let mut mint = Mint::new(multitrack);
    for id in &all {
        let Some(lane) = after
            .tracks
            .iter_mut()
            .flat_map(|t| t.take_lanes.iter_mut())
            .find(|l| l.region(*id).is_some())
        else {
            continue;
        };
        let at = lane
            .regions
            .iter()
            .position(|r| r.id == *id)
            .expect("found");
        let mut rest = lane.regions.remove(at);
        for t in &sorted {
            if *t > rest.position && *t < rest.end() {
                let (first, second) = area::cut(&rest, *t, &mut mint);
                lane.regions.push(first);
                rest = second;
            }
        }
        lane.regions.push(rest);
    }
    Ok(edits(multitrack, after))
}

/// How far from a region's edge, in seconds, a silence still reaches it.
const EDGE: f64 = 1e-3;

/// **Each region with the spans `silent` names taken out of it**, `silent`
/// giving for a region the spans of the timeline where it is silent, each
/// kept for `pad` seconds beside what sounds: a span that reaches the
/// region's own edge has nothing there to keep, and goes to it. What is left
/// is regions whole, reading what
/// they read, an edge that faces a span taken out fading as the
/// multitrack's default says.
pub fn strip(
    multitrack: &Multitrack,
    ids: &[NodeId],
    silent: &dyn Fn(NodeId) -> Vec<(Second, Second)>,
    pad: f64,
) -> Edits {
    let all = reach(multitrack, ids, Held::Length, false)?;
    let mut after = multitrack.clone();
    let mut mint = Mint::new(multitrack);
    for id in &all {
        let spans = silent(*id);
        if spans.is_empty() {
            continue;
        }
        let Some(lane) = after
            .tracks
            .iter_mut()
            .flat_map(|t| t.take_lanes.iter_mut())
            .find(|l| l.region(*id).is_some())
        else {
            continue;
        };
        let at = lane
            .regions
            .iter()
            .position(|r| r.id == *id)
            .expect("found");
        let whole = lane.regions.remove(at);
        // an edge as a measure of buckets finds it, near enough to be it
        let (from, to) = (whole.position.0 + EDGE, whole.end().0 - EDGE);
        let mut pieces = vec![whole];
        for (start, end) in spans {
            let start = if start.0 <= from {
                start
            } else {
                Second(start.0 + pad)
            };
            let end = if end.0 >= to {
                end
            } else {
                Second(end.0 - pad)
            };
            if end <= start {
                continue;
            }
            let (outside, _) = area::split_lane(&pieces, start, end, &mut mint, false);
            pieces = outside;
        }
        lane.regions.extend(pieces);
    }
    Ok(edits(multitrack, after))
}

// ---- what a region reads ----

/// **The regions read the other way**: a region read forwards is read
/// backwards from the end of what it shows, and the other way round, so it
/// shows the same span of its source; its fades change ends, unless one is a
/// crossfade, which is its edge's; and its curves and its snap point are
/// mirrored. Linked copies are reversed with it.
pub fn reverse(multitrack: &Multitrack, ids: &[NodeId]) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, true)?;
    Ok(each(multitrack, &all, reversed))
}

/// One region read the other way ([`reverse`]).
pub fn reversed(r: &mut Region) {
    let length = r.length.get();
    let rate = r.rate();
    if let Content::Window { window, .. } = &mut r.content {
        window.start += length * rate;
    }
    r.reverse = !r.reverse;
    if !r.crossfades() {
        std::mem::swap(&mut r.fade_in, &mut r.fade_out);
    }
    r.snap = Second(length - r.snap.get());
    for curve in &mut r.automation {
        curve.points.reverse();
        for point in &mut curve.points {
            point.at = Second(length - point.at.get());
        }
    }
}

/// **The regions stretched in time by `k`**: `k` times as long, each
/// reading the same span of its source at a playrate `k` times slower and
/// kept at its pitch, so what changes is how long it lasts and not how high
/// it sounds; its fades, its curves and its snap point scale with it
/// ([`super::beats::stretch`]). A stretch is this copy's alone, as a trim
/// is: its linked copies keep their length.
pub fn stretch(multitrack: &Multitrack, ids: &[NodeId], k: f64, policies: &Policies) -> Edits {
    if !(k.is_finite() && k > 0.0) {
        return Err(format!("a stretch by {k} is not one"));
    }
    let all = reach(multitrack, ids, Held::Length, false)?;
    let done = each(multitrack, &all, |r| stretched(r, k));
    Ok(area::settle(multitrack, done, policies))
}

/// **Region `id` stretched to fill `position..position + length`**: what a
/// hand does pulling an edge with the contents stretched under it, the
/// other edge held. Refused where a lock holds its length, or its position
/// when the edge pulled was the left one.
pub fn stretch_to(
    multitrack: &Multitrack,
    id: NodeId,
    position: Second,
    length: Second,
    policies: &Policies,
) -> Edits {
    let r = region(multitrack, id).ok_or("there is no such region")?;
    if !(length.get() > 0.0 && r.length.get() > 0.0) {
        return Err("a stretch leaves the region some length".into());
    }
    let k = length.get() / r.length.get();
    let moved = (position.get() - r.position.get()).abs() > 1e-12;
    if lock::editable(multitrack, &[id], Held::Length).is_empty()
        || (moved && lock::editable(multitrack, &[id], Held::Position).is_empty())
    {
        return Err("the region's lock holds it".into());
    }
    let done = each(multitrack, &[id], |r| {
        stretched(r, k);
        r.position = position;
    });
    Ok(area::settle(multitrack, done, policies))
}

/// One region stretched by `k` ([`stretch`]).
pub fn stretched(r: &mut Region, k: f64) {
    super::beats::stretch(r, k);
    r.keep_pitch = true;
}

/// **The regions transposed to `semitones`**, apart from what their
/// playrate does to their pitch. Linked copies take it with them.
pub fn transpose(multitrack: &Multitrack, ids: &[NodeId], semitones: f64) -> Edits {
    if !semitones.is_finite() {
        return Err("a transposition is a number of semitones".into());
    }
    let all = reach(multitrack, ids, Held::Rest, true)?;
    Ok(each(multitrack, &all, |r| r.pitch = semitones))
}

/// **The regions kept at their pitch, or read as a tape again**: `None`
/// turns it on unless every one has it. Linked copies take it with them.
pub fn keep_pitch(multitrack: &Multitrack, ids: &[NodeId], on: Option<bool>) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, true)?;
    let on = on.unwrap_or_else(|| {
        !all.iter()
            .filter_map(|id| region(multitrack, *id))
            .all(|r| r.keep_pitch)
    });
    Ok(each(multitrack, &all, |r| r.keep_pitch = on))
}

/// **The regions' formants kept when they are transposed, or moved with
/// the pitch**: `None` turns it on unless every one has it. Linked copies
/// take it with them.
pub fn keep_formants(multitrack: &Multitrack, ids: &[NodeId], on: Option<bool>) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, true)?;
    let on = on.unwrap_or_else(|| {
        !all.iter()
            .filter_map(|id| region(multitrack, *id))
            .all(|r| r.formants)
    });
    Ok(each(multitrack, &all, |r| r.formants = on))
}

/// **The regions' channels as `mode` says** ([`Matrix::mode`]), each over
/// its source's width (`width`). Linked copies take it with them.
pub fn channels(
    multitrack: &Multitrack,
    ids: &[NodeId],
    mode: &str,
    width: &dyn Fn(SourceId) -> Option<usize>,
) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, true)?;
    let mut matrices = Vec::new();
    for id in &all {
        let Some(r) = region(multitrack, *id) else {
            continue;
        };
        let channels = r.content.source().and_then(width).unwrap_or(1);
        matrices.push((*id, Matrix::mode(mode, channels)?));
    }
    let mut after = multitrack.clone();
    for (id, matrix) in matrices {
        if let Some(r) = region_mut(&mut after, id) {
            r.matrix = matrix;
        }
    }
    Ok(edits(multitrack, after))
}

/// **The polarity of the regions' channel `channel` inverted** (of every
/// channel, for `None`): a row of each one's matrix times -1. Inverted
/// twice it is as it was. Linked copies take it with them.
pub fn polarity(
    multitrack: &Multitrack,
    ids: &[NodeId],
    channel: Option<usize>,
    width: &dyn Fn(SourceId) -> Option<usize>,
) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, true)?;
    let mut after = multitrack.clone();
    for id in &all {
        let Some(r) = region_mut(&mut after, *id) else {
            continue;
        };
        let channels = r.content.source().and_then(width).unwrap_or(1);
        let inverted = Matrix::inverted(r.matrix.as_ref(), channels, channel);
        let plain = Matrix::of(
            &clausters_core::dsp::channel_matrix::ChannelMatrix::implicit(channels, channels),
        );
        r.matrix = (inverted != plain).then_some(inverted);
    }
    Ok(edits(multitrack, after))
}

/// **Each region's level written so its peak reaches `target`** (a linear
/// gain), `peak` the highest sample of what it shows at a level of one. A
/// region silent or not measured is left as it is.
pub fn normalize(
    multitrack: &Multitrack,
    ids: &[NodeId],
    peak: &dyn Fn(NodeId) -> Option<f64>,
    target: f64,
) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, false)?;
    let values: Values = all
        .iter()
        .filter_map(|id| {
            let p = peak(*id).filter(|p| *p > 0.0)?;
            let level = target / p;
            (region(multitrack, *id)?.level != level).then(|| {
                let gain = Parameter::strip(ChainOwner::Region(*id), mixer::GAIN);
                (gain, Some(level))
            })
        })
        .collect();
    Ok(if values.is_empty() {
        Vec::new()
    } else {
        vec![MultitrackIntent::SetParameters { values }]
    })
}

/// **Each region reading `source`** (whose window reaches `duration` of
/// it) in place of what it read, from where it read; with `every`, every
/// region reading what these do too. Linked copies take it with them.
pub fn replace_source(
    multitrack: &Multitrack,
    ids: &[NodeId],
    source: &SourceRef,
    duration: f64,
    every: bool,
) -> Edits {
    let mut named = ids.to_vec();
    if every {
        let read: Vec<SourceId> = ids
            .iter()
            .filter_map(|id| region(multitrack, *id)?.content.source())
            .collect();
        named = multitrack
            .regions()
            .filter(|r| r.content.source().is_some_and(|s| read.contains(&s)))
            .map(|r| r.id)
            .collect();
    }
    let all = reach(multitrack, &named, Held::Rest, true)?;
    Ok(each(multitrack, &all, |r| {
        if let Content::Window { window, .. } = &mut r.content {
            window.source = source.clone();
            window.duration = duration;
            window.start = window.start.clamp(0.0, duration.max(0.0));
        }
    }))
}

// ---- attributes ----

/// **`from`'s facet `facet` written onto `to`**: identity (its name and
/// color), placement (its snap point and timebase, never where it is),
/// content (what it reads, its reverse and its matrix), level (level and
/// pan), edges (its fades), curves (each with a new id from `mint`),
/// effects (the chain, whole) and state (mute and lock). What names a region (its id, its group, its
/// links) and what a newer writer added are not attributes.
fn take(to: &mut Region, from: &Region, facet: Facet, mint: &mut Mint) {
    match facet {
        Facet::Identity => {
            to.name.clone_from(&from.name);
            to.color.clone_from(&from.color);
        }
        Facet::Placement => {
            to.snap = from.snap;
            to.timebase = from.timebase;
        }
        Facet::Content => {
            to.content = from.content.clone();
            to.reverse = from.reverse;
            to.matrix.clone_from(&from.matrix);
        }
        Facet::Level => {
            to.level = from.level;
            to.pan = from.pan;
        }
        Facet::Edges => {
            to.fade_in.clone_from(&from.fade_in);
            to.fade_out.clone_from(&from.fade_out);
        }
        Facet::Curves => {
            to.automation.clone_from(&from.automation);
            for curve in &mut to.automation {
                curve.id = mint.next();
            }
        }
        Facet::State => {
            to.muted = from.muted;
            to.lock = from.lock;
        }
        Facet::Effects => to.effects.clone_from(&from.effects),
        Facet::Relations => {}
    }
}

/// **`from`'s `facets` written onto each region of `ids`** (paste
/// attributes): the facets chosen, each whole (`take`).
pub fn paste_attributes(
    multitrack: &Multitrack,
    ids: &[NodeId],
    from: &Region,
    facets: &[Facet],
) -> Edits {
    let all = reach(
        multitrack,
        ids,
        Held::Rest,
        facets.contains(&Facet::Content),
    )?;
    let mut mint = Mint::new(multitrack);
    Ok(each(multitrack, &all, |r| {
        for facet in facets {
            take(r, from, *facet, &mut mint);
        }
    }))
}

/// Which regions [`propagate`] reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kin {
    /// Every region reading the same source.
    Source,
    /// Every region of the same name.
    Name,
}

/// **Region `id`'s `facets` written onto every region of its kin**: those
/// reading its source, or those of its name.
pub fn propagate(multitrack: &Multitrack, id: NodeId, facets: &[Facet], kin: Kin) -> Edits {
    let from = region(multitrack, id).ok_or("no such region")?.clone();
    let others: Vec<NodeId> = multitrack
        .regions()
        .filter(|r| r.id != id)
        .filter(|r| match kin {
            Kin::Source => {
                r.content.source().is_some() && r.content.source() == from.content.source()
            }
            Kin::Name => r.name.is_some() && r.name == from.name,
        })
        .map(|r| r.id)
        .collect();
    if others.is_empty() {
        return Ok(Vec::new());
    }
    paste_attributes(multitrack, &others, &from, facets)
}

// ---- relations ----

/// **The regions made one region group**, a new one, leaving any they were
/// in. Answers the edits and the group's number.
pub fn group(
    multitrack: &Multitrack,
    ids: &[NodeId],
) -> Result<(Vec<MultitrackIntent>, u64), String> {
    let all = reach_plain(multitrack, ids)?;
    if all.len() < 2 {
        return Err("a group is two regions or more".into());
    }
    let number = Groups::new(multitrack).fresh();
    Ok((each(multitrack, &all, |r| r.group = Some(number)), number))
}

/// **The groups of the regions undone**: every member of each is a region
/// on its own again.
pub fn ungroup(multitrack: &Multitrack, ids: &[NodeId]) -> Edits {
    let all = grouped(multitrack, ids);
    let all = lock::editable(multitrack, &all, Held::Rest);
    Ok(each(multitrack, &all, |r| r.group = None))
}

/// **The regions made linked copies of one another**: each reads what the
/// earliest of them reads (its content, its reverse, its matrix) from then
/// on, and an edit of that in one is made in all.
pub fn link(multitrack: &Multitrack, ids: &[NodeId]) -> Edits {
    let all = reach_plain(multitrack, ids)?;
    if all.len() < 2 {
        return Err("linked copies are two regions or more".into());
    }
    let first = all
        .iter()
        .filter_map(|id| region(multitrack, *id))
        .min_by(|a, b| a.position.get().total_cmp(&b.position.get()))
        .expect("two at least")
        .clone();
    let number = Groups::links(multitrack).fresh();
    Ok(each(multitrack, &all, |r| {
        r.content = first.content.clone();
        r.reverse = first.reverse;
        r.matrix.clone_from(&first.matrix);
        r.link = Some(number);
    }))
}

/// **The regions made unique**: each reads what it reads on its own from
/// then on.
pub fn unique(multitrack: &Multitrack, ids: &[NodeId]) -> Edits {
    let all = lock::editable(multitrack, ids, Held::Rest);
    Ok(each(multitrack, &all, |r| r.link = None))
}

fn reach_plain(multitrack: &Multitrack, ids: &[NodeId]) -> Result<Vec<NodeId>, String> {
    if ids.is_empty() {
        return Err("no region is given".into());
    }
    let open = lock::editable(multitrack, ids, Held::Rest);
    if open.is_empty() {
        return Err("every region given is locked".into());
    }
    Ok(open)
}

/// **Region `id`'s snap point at instant `at`** of the timeline, inside it.
pub fn snap_point(multitrack: &Multitrack, id: NodeId, at: Second) -> Edits {
    let all = reach_plain(multitrack, &[id])?;
    Ok(each(multitrack, &all, |r| {
        r.snap = Second((at - r.position).get().clamp(0.0, r.length.get()));
    }))
}

/// **The regions fixed on `timebase`** (`None`: in time), each group whole.
pub fn timebase(multitrack: &Multitrack, ids: &[NodeId], timebase: Option<Timebase>) -> Edits {
    let all = reach(multitrack, ids, Held::Rest, false)?;
    // time is what a region is fixed in with nothing said, but on a track
    // that is not
    let on_beats: Vec<NodeId> = (multitrack.tracks.iter())
        .filter(|t| t.timebase.is_some_and(|t| t != Timebase::Time))
        .flat_map(|t| t.take_lanes.iter().flat_map(|l| &l.regions))
        .map(|r| r.id)
        .collect();
    Ok(each(multitrack, &all, |r| {
        r.timebase = timebase.filter(|t| *t != Timebase::Time || on_beats.contains(&r.id));
    }))
}

#[cfg(test)]
mod tests;
