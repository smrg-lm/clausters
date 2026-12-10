//! **Curve regions**: spans of a curve that are objects.
//!
//! A curve region ([`CurveRegion`]) names a span of a track's curve, so
//! automation is placed, copied, moved and linked as deliberately as a
//! region of samples. **The points stay the curve's**: a curve region says
//! which of them are its own (those in its span), and what plays and what is
//! drawn is the curve's points, as before any region was made. So making
//! one changes nothing heard, and dissolving one changes nothing either.
//!
//! - **A copy is independent** ([`copy`]): its span's points written at the
//!   destination over what was there, the curve outside it keeping every
//!   value it had, and a new region over them.
//! - **Linking copies is an edit** ([`link`]): linked regions share a link
//!   id, and the hand's edit of the points inside one is written into every
//!   other of its link ([`linked_points`]), as a linked copy of a region
//!   shares what its content verbs write. A curve's points stated directly
//!   (a script's `SetAutomation`) are that curve's alone.
//!
//! Every verb here answers the tracks stated whole (`SetTracks`), since a
//! region and its points are a curve's and a link reaches other tracks.

use serde::{Deserialize, Serialize};
use serde_json::Map;

use super::edit::MultitrackIntent;
use super::nodes::{span_points, splice_points};
use super::{Automation, Extra, Multitrack, Span};
use crate::NodeId;
use crate::timebase::{Axis, Second};

/// **A curve region**: a span of the curve that holds it, with its
/// identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound = "T: Axis")]
pub struct CurveRegion<T = f64> {
    /// Its identity.
    pub id: NodeId,
    /// What it is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where its span starts, on its curve's axis.
    pub start: T,
    /// Where it ends, exclusive.
    pub end: T,
    /// **The link it is in**: regions with the same link share the hand's
    /// edits of their points. `None` is independent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<u64>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

impl CurveRegion<Second> {
    /// A region over `span`.
    pub fn new(id: NodeId, span: Span) -> Self {
        Self {
            id,
            name: None,
            start: span.start,
            end: span.end,
            link: None,
            extra: Extra::new(),
        }
    }

    /// How long it is.
    pub fn length(&self) -> Second {
        (self.end - self.start).clamp_positive()
    }
}

/// **The regions of a curve as time is spliced** from `start` to `end` and
/// `length` put in its place (an insert, a delete, an overwrite of time):
/// one after the span moved by what it changed, one inside a span that
/// closes gone, one across an edge held to it.
pub(super) fn spliced(regions: &mut Vec<CurveRegion<Second>>, start: f64, end: f64, length: f64) {
    let by = length - (end - start);
    regions.retain(|r| !(length == 0.0 && r.start.0 >= start && r.end.0 <= end && end > start));
    for region in regions.iter_mut() {
        let shift = |t: f64| {
            if t >= end {
                t + by
            } else if t > start {
                (start + length).min(t)
            } else {
                t
            }
        };
        region.start = Second(shift(region.start.0));
        region.end = Second(shift(region.end.0));
    }
}

/// The curve holding region `id`, by track and curve index.
fn holder(multitrack: &Multitrack, id: NodeId) -> Option<(usize, usize)> {
    multitrack.tracks.iter().enumerate().find_map(|(t, track)| {
        track
            .automation
            .iter()
            .position(|c| c.regions.iter().any(|r| r.id == id))
            .map(|c| (t, c))
    })
}

fn region_of(curve: &Automation<Second>, id: NodeId) -> Option<&CurveRegion<Second>> {
    curve.regions.iter().find(|r| r.id == id)
}

fn stated(before: &Multitrack, after: Multitrack) -> Vec<MultitrackIntent> {
    if after.tracks == before.tracks {
        Vec::new()
    } else {
        vec![MultitrackIntent::SetTracks {
            tracks: after.tracks,
        }]
    }
}

/// **A curve region made over `span` of curve `curve`**, with id `id`.
///
/// # Errors
/// For a curve that is not a track's, an empty span, or one that overlaps a
/// region the curve has.
pub fn make(
    multitrack: &Multitrack,
    curve: NodeId,
    span: Span,
    id: NodeId,
) -> Result<Vec<MultitrackIntent>, String> {
    if span.is_empty() {
        return Err("a curve region covers some time".into());
    }
    let mut after = multitrack.clone();
    let held = after
        .tracks
        .iter_mut()
        .flat_map(|t| t.automation.iter_mut())
        .find(|c| c.id == curve)
        .ok_or_else(|| format!("no curve {} on a track", curve.0))?;
    if held
        .regions
        .iter()
        .any(|r| r.start < span.end && span.start < r.end)
    {
        return Err("a curve region does not overlap another".into());
    }
    held.regions.push(CurveRegion::new(id, span));
    held.regions.sort_by(|a, b| a.start.0.total_cmp(&b.start.0));
    Ok(stated(multitrack, after))
}

/// **Region `id` copied to `to`**, on its curve or on `into` (another
/// curve, of a track): its points written over the span it lands on, the
/// curve outside it keeping every value it had, and a new region `copy`
/// over them, independent. A region already where it lands is replaced.
///
/// # Errors
/// For a region or a curve that is not here.
pub fn copy(
    multitrack: &Multitrack,
    id: NodeId,
    to: Second,
    into: Option<NodeId>,
    copy: NodeId,
) -> Result<Vec<MultitrackIntent>, String> {
    let (t, c) = holder(multitrack, id).ok_or_else(|| format!("no curve region {}", id.0))?;
    let from = &multitrack.tracks[t].automation[c];
    let region = region_of(from, id).expect("held").clone();
    let inside = span_points(&from.points, region.start.0, region.end.0);
    let length = region.length().0;
    let mut after = multitrack.clone();
    let target = into.unwrap_or(from.id);
    let curve = after
        .tracks
        .iter_mut()
        .flat_map(|t| t.automation.iter_mut())
        .find(|c| c.id == target)
        .ok_or_else(|| format!("no curve {} on a track", target.0))?;
    curve.points = splice_points(&curve.points, to.0, to.0 + length, &inside, length);
    curve
        .regions
        .retain(|r| !(r.start.0 < to.0 + length && to.0 < r.end.0));
    let mut made = region.clone();
    made.id = copy;
    made.start = to;
    made.end = to + region.length();
    made.link = None;
    curve.regions.push(made);
    curve
        .regions
        .sort_by(|a, b| a.start.0.total_cmp(&b.start.0));
    Ok(stated(multitrack, after))
}

/// **Regions linked**: each given one link id, new, so the hand's edit of
/// the points in one reaches the others ([`linked_points`]). Linking does
/// not change their points: what they hold differs until an edit writes one
/// into the others.
///
/// # Errors
/// For fewer than two regions, or one that is not here.
pub fn link(multitrack: &Multitrack, regions: &[NodeId]) -> Result<Vec<MultitrackIntent>, String> {
    if regions.len() < 2 {
        return Err("a link is of two curve regions or more".into());
    }
    let next = multitrack
        .tracks
        .iter()
        .flat_map(|t| t.automation.iter())
        .flat_map(|c| c.regions.iter())
        .filter_map(|r| r.link)
        .max()
        .unwrap_or(0)
        + 1;
    with_each(multitrack, regions, |r| r.link = Some(next))
}

/// **Regions made independent**: out of their links.
///
/// # Errors
/// For a region that is not here.
pub fn unlink(
    multitrack: &Multitrack,
    regions: &[NodeId],
) -> Result<Vec<MultitrackIntent>, String> {
    with_each(multitrack, regions, |r| r.link = None)
}

/// **Regions dissolved**: the regions go and their points stay the
/// curve's, so nothing heard changes.
///
/// # Errors
/// For a region that is not here.
pub fn dissolve(
    multitrack: &Multitrack,
    regions: &[NodeId],
) -> Result<Vec<MultitrackIntent>, String> {
    for id in regions {
        holder(multitrack, *id).ok_or_else(|| format!("no curve region {}", id.0))?;
    }
    let mut after = multitrack.clone();
    for curve in after
        .tracks
        .iter_mut()
        .flat_map(|t| t.automation.iter_mut())
    {
        curve.regions.retain(|r| !regions.contains(&r.id));
    }
    Ok(stated(multitrack, after))
}

fn with_each(
    multitrack: &Multitrack,
    regions: &[NodeId],
    edit: impl Fn(&mut CurveRegion<Second>),
) -> Result<Vec<MultitrackIntent>, String> {
    for id in regions {
        holder(multitrack, *id).ok_or_else(|| format!("no curve region {}", id.0))?;
    }
    let mut after = multitrack.clone();
    for region in after
        .tracks
        .iter_mut()
        .flat_map(|t| t.automation.iter_mut())
        .flat_map(|c| c.regions.iter_mut())
        .filter(|r| regions.contains(&r.id))
    {
        edit(region);
    }
    Ok(stated(multitrack, after))
}

/// **Curve `curve` given `points` by the hand**, and each region of it
/// whose points that changed written into every other region of its link,
/// on whichever curve it is. With no linked region touched it is the one
/// curve's edit.
///
/// # Errors
/// For a curve that is not a track's.
pub fn linked_points(
    multitrack: &Multitrack,
    curve: NodeId,
    points: &[crate::Point<Second>],
) -> Result<Vec<MultitrackIntent>, String> {
    let held = multitrack
        .tracks
        .iter()
        .flat_map(|t| t.automation.iter())
        .find(|c| c.id == curve)
        .ok_or_else(|| format!("no curve {} on a track", curve.0))?;
    let touched: Vec<CurveRegion<Second>> = held
        .regions
        .iter()
        .filter(|r| r.link.is_some())
        .filter(|r| {
            span_points(&held.points, r.start.0, r.end.0) != span_points(points, r.start.0, r.end.0)
        })
        .cloned()
        .collect();
    let mut after = multitrack.clone();
    if let Some(c) = after
        .tracks
        .iter_mut()
        .flat_map(|t| t.automation.iter_mut())
        .find(|c| c.id == curve)
    {
        c.points = points.to_vec();
    }
    for region in &touched {
        let inside = span_points(points, region.start.0, region.end.0);
        let length = region.length().0;
        for other in after
            .tracks
            .iter_mut()
            .flat_map(|t| t.automation.iter_mut())
        {
            let spans: Vec<(f64, f64)> = other
                .regions
                .iter()
                .filter(|r| r.link == region.link && r.id != region.id)
                .map(|r| (r.start.0, r.end.0))
                .collect();
            for (start, end) in spans {
                // a linked region as long as this one takes its points; one
                // of another length takes them scaled to it
                let scaled: Vec<_> = if (end - start - length).abs() < 1e-9 || length <= 0.0 {
                    inside.clone()
                } else {
                    let k = (end - start) / length;
                    inside
                        .iter()
                        .map(|p| crate::Point {
                            at: Second(p.at.0 * k),
                            ..p.clone()
                        })
                        .collect()
                };
                other.points = splice_points(&other.points, start, end, &scaled, end - start);
            }
        }
    }
    if touched.is_empty() {
        return Ok(vec![MultitrackIntent::SetAutomation {
            automation: curve,
            points: points.to_vec(),
        }]);
    }
    Ok(stated(multitrack, after))
}

#[cfg(test)]
mod tests;
