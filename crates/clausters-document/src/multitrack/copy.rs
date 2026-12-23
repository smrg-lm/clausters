//! **A copy of regions is the regions whole**: copy, cut and paste, asked of
//! the multitrack that holds them.
//!
//! A copy that carried what a picture shows of a region (where it is, what it
//! reads) lost everything else it is: its fades, its level, its pan, its
//! curves, its mute, its layer, and whatever a newer writer added. So the
//! clipboard holds the regions as the multitrack holds them
//! ([`crate::clipboard::Content::Regions`]), and a paste gives each a new
//! identity and keeps the rest. What a region gains later travels with a
//! copy of it with nothing here changed; what each property does under each
//! verb is [`super::behaviour`].
//!
//! **Into another multitrack** a region reads the same file there: a copy
//! carries where each source it reads is, and a paste finds each in the
//! table of the multitrack it lands in, refusing, with the file named, one
//! that table does not hold.
//!
//! **What stays with the caller** is what is not the multitrack's: where a
//! block lands (the instant, the track a hand chose) and the refusal of a
//! block that does not fit, which the window decides from what it shows;
//! and where a source is, which the multitrack names only by its id.

use crate::clipboard::{CarriedSource, Content, CurveRow, RegionRow};
use crate::{NodeId, Point, SourceId};

use super::area::{self, Area, Mint, Policies};
use super::edit::MultitrackIntent;
use super::target::CurveTarget;
use super::{Multitrack, Region, Second};

/// A curve span a copy takes: its track's index, what it drives, where it
/// is on the timeline and its points measured from its start.
type Span = (usize, CurveTarget, Second, Second, Vec<Point<Second>>);

/// **A copy of `regions`**: each whole, grouped by the track it is on, their
/// positions measured from the earliest one's start, and the tracks counted
/// from the topmost. Regions the multitrack does not hold are left out;
/// `None` when none is held. **While automation follows** (`follows`) it
/// takes too the span of each curve of a region's track under the region,
/// with a point at each end, as a curve row.
///
/// `origin` names the multitrack the copy is of (see
/// [`Content::Regions::origin`]), and `located` says where a source of it is,
/// for a paste into another one.
pub fn copy(
    multitrack: &Multitrack,
    regions: &[NodeId],
    origin: &str,
    located: &dyn Fn(SourceId) -> Option<String>,
    follows: bool,
) -> Option<Content> {
    let mut held: Vec<(usize, Region)> = Vec::new();
    for id in regions {
        if held.iter().any(|(_, r)| r.id == *id) {
            continue;
        }
        let Some((track, _, region)) = multitrack.locate(*id) else {
            continue;
        };
        let row = multitrack.tracks.iter().position(|t| t.id == track.id)?;
        held.push((row, region.clone()));
    }
    let start = held
        .iter()
        .map(|(_, r)| r.position)
        .fold(None, |min: Option<Second>, p| {
            Some(min.map_or(p, |m| m.min(p)))
        })?;
    let mut curves: Vec<Span> = Vec::new();
    if follows {
        for (row, region) in &held {
            for curve in &multitrack.tracks[*row].automation {
                let Some(target) = CurveTarget::read(&curve.target) else {
                    continue;
                };
                let (s, e) = (region.position, region.end());
                let points = super::nodes::span_points(&curve.points, s.0, e.0);
                if !points.is_empty() {
                    curves.push((*row, target, s, e, points));
                }
            }
        }
    }
    Some(block(held, curves, start, None, origin, located))
}

/// **A copy of an area**: the regions of each content rectangle, cut at its
/// edges into regions whole, and the span of each curve rectangle as a curve
/// row named by its port; measured from the area's start, its tracks from
/// the topmost, and as long as the area is. Refused, with the reason, for an
/// area that covers nothing or names what is not here.
pub fn copy_area(
    multitrack: &Multitrack,
    area: &Area,
    origin: &str,
    located: &dyn Fn(SourceId) -> Option<String>,
) -> Result<Content, String> {
    let (regions, curves) = area::taken(multitrack, area)?;
    let extent = area.extent().ok_or("the area covers no time")?;
    let curves = curves
        .into_iter()
        .map(|(t, target, rect, points)| (t, target, rect.start, rect.end, points))
        .collect();
    Ok(block(
        regions,
        curves,
        extent.start,
        Some(extent.length()),
        origin,
        located,
    ))
}

/// **What a copy holds**, from what it took: the regions and the curve
/// spans by track index, measured from `start`, and the tracks counted from
/// the topmost either names.
fn block(
    held: Vec<(usize, Region)>,
    curves: Vec<Span>,
    start: Second,
    span: Option<Second>,
    origin: &str,
    located: &dyn Fn(SourceId) -> Option<String>,
) -> Content {
    let from = held
        .iter()
        .map(|(row, _)| *row)
        .chain(curves.iter().map(|c| c.0))
        .min()
        .unwrap_or(0);
    let mut sources: Vec<CarriedSource> = Vec::new();
    for source in held.iter().filter_map(|(_, r)| r.content.source()) {
        if sources.iter().any(|s| s.source == source) {
            continue;
        }
        if let Some(path) = located(source) {
            sources.push(CarriedSource { source, path });
        }
    }
    let mut rows: Vec<RegionRow> = Vec::new();
    for (row, mut region) in held {
        region.position -= start;
        let track = row - from;
        match rows.iter_mut().find(|r| r.track == track) {
            Some(found) => found.regions.push(region),
            None => rows.push(RegionRow {
                track,
                regions: vec![region],
            }),
        }
    }
    rows.sort_by_key(|row| row.track);
    let curves = curves
        .into_iter()
        .map(|(t, target, s, e, points)| CurveRow {
            track: t - from,
            owner: target.owner,
            port: target.port,
            start: s - start,
            end: e - start,
            points,
        })
        .collect();
    Content::Regions {
        rows,
        from,
        origin: origin.to_string(),
        sources,
        curves,
        span,
    }
}

/// **What a cut of `regions` takes out**: each take lane that held one,
/// stated whole without it. The copy is [`copy`]'s; a cut is the two. A cut
/// of an area is the area's delete ([`area::delete`]), under the ripple the
/// caller says.
pub fn cut(multitrack: &Multitrack, regions: &[NodeId]) -> Vec<MultitrackIntent> {
    multitrack
        .tracks
        .iter()
        .flat_map(|track| track.take_lanes.iter())
        .filter(|lane| lane.regions.iter().any(|r| regions.contains(&r.id)))
        .map(|lane| MultitrackIntent::SetTakeLane {
            take_lane: lane.id,
            regions: lane
                .regions
                .iter()
                .filter(|r| !regions.contains(&r.id))
                .cloned()
                .collect(),
        })
        .collect()
}

/// **Where a paste lands**: the instant the block's start goes to, and the
/// track its topmost row goes to (`None`: the track it came from).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    /// Where the block's earliest region starts, in seconds.
    pub at: Second,
    /// The index of the track the block's topmost row lands on; `None` is the
    /// one it was copied from.
    pub onto: Option<usize>,
}

/// **What a paste made**: its edits, in one transaction, and the curve rows
/// that found no curve of their port where they landed, said in words.
#[derive(Debug, Clone, PartialEq)]
pub struct Pasted {
    /// The edits.
    pub intents: Vec<MultitrackIntent>,
    /// The regions pasted, by the identities they were given.
    pub regions: Vec<NodeId>,
    /// Each curve row that landed nowhere: a curve row is written onto the
    /// curve of the same port and never onto another.
    pub dropped: Vec<String>,
}

/// **A paste of `content`**, landed where `landing` says: each region whole
/// with a new identity, and its curves with new ones, since an id names one
/// thing; each placed on the active take lane of its track. Each curve row
/// is written over the span it covers on the curve of the same port of its
/// track, the curve outside the span unchanged; a row with no such curve is
/// reported in [`Pasted::dropped`]. What is under the paste is the paste
/// mode's ([`area::PasteMode`]: merged, overwritten, or moved on by time
/// opened for it) and the overlaps it makes the overlap policy's
/// ([`area::settle`]).
///
/// **Into another multitrack** (`origin` is not the copy's) each source the
/// regions read is the one of this multitrack that is the same file
/// (`holding`, from a file to its source here).
///
/// **Refused, with the reason**, when the content is not regions, when a
/// source the regions read is not held here, or when the block does not fit
/// on the tracks there are: a paste does not make tracks, and a block
/// flattened onto the last one would be the one thing a paste promises not
/// to do.
pub fn paste(
    multitrack: &Multitrack,
    content: &Content,
    landing: Landing,
    origin: &str,
    holding: &dyn Fn(&str) -> Option<SourceId>,
    policies: &Policies,
) -> Result<Pasted, String> {
    let Content::Regions {
        rows,
        from,
        origin: copied_from,
        sources,
        curves,
        span,
    } = content
    else {
        return Err(format!(
            "the clipboard holds {}, not boxes of a multitrack",
            content.kind()
        ));
    };
    // what each source read is here: itself in the same multitrack, the
    // same file in another
    let here = |source: SourceId| -> Result<SourceId, String> {
        if copied_from == origin {
            return Ok(source);
        }
        let carried = sources.iter().find(|s| s.source == source);
        carried
            .and_then(|s| holding(&s.path))
            .ok_or_else(|| match carried {
                Some(s) => format!(
                    "these boxes read {}, which this multitrack does not hold",
                    s.path
                ),
                None => "these boxes read a source of another multitrack that no file names".into(),
            })
    };
    let depth = rows
        .iter()
        .map(|row| row.track)
        .chain(curves.iter().map(|c| c.track))
        .max()
        .unwrap_or(0);
    let onto = landing.onto.unwrap_or(*from);
    if onto + depth >= multitrack.tracks.len() {
        return Err(format!(
            "this block is {} track(s) tall and needs {} here; the multitrack has {}",
            depth + 1,
            onto + depth + 1,
            multitrack.tracks.len()
        ));
    }
    // how long it is: the area it was, or as far as what it holds reaches
    let length = span.unwrap_or_else(|| {
        let reach = rows
            .iter()
            .flat_map(|row| row.regions.iter().map(|r| r.end().0))
            .chain(curves.iter().map(|c| c.end.0))
            .fold(0.0, f64::max);
        Second(reach)
    });
    let mut matched: Vec<(&CurveRow, usize, Option<usize>)> = Vec::new();
    let mut dropped = Vec::new();
    for row in curves {
        let t = onto + row.track;
        let target = CurveTarget {
            owner: row.owner.clone(),
            port: row.port.clone(),
        };
        let found = area::curve_for(multitrack, t, &target);
        if found.is_none() {
            let track = &multitrack.tracks[t];
            let name = track
                .name
                .clone()
                .unwrap_or_else(|| format!("{}", track.id.0));
            dropped.push(format!(
                "track {name} has no {} curve to paste onto",
                row.port
            ));
        }
        matched.push((row, t, found));
    }
    let mut lanes: Vec<(usize, Option<usize>)> =
        rows.iter().map(|row| (onto + row.track, None)).collect();
    lanes.extend(
        matched
            .iter()
            .filter_map(|(_, t, c)| c.map(|c| (*t, Some(c)))),
    );
    let mut after = multitrack.clone();
    let mut mint = Mint::new(multitrack);
    area::make_room(&mut after, &lanes, landing.at, length, policies, &mut mint);
    // **the copies of a group are a group of their own**, and a copy is
    // independent of what it copies: linking is asked for (`regions::link`)
    let mut groups = super::regions::Groups::new(multitrack);
    let mut regions = Vec::new();
    for row in rows {
        let Some(lane) = after.tracks[onto + row.track].active_take_lane_mut() else {
            return Err("a track to paste on has no take lane".into());
        };
        for region in &row.regions {
            let mut pasted = region.clone();
            if let Some(source) = region.content.source() {
                let read = here(source)?;
                if let super::Content::Window { window, .. } = &mut pasted.content {
                    window.source.source = read;
                }
            }
            pasted.id = mint.next();
            regions.push(pasted.id);
            for curve in &mut pasted.automation {
                curve.id = mint.next();
            }
            pasted.group = pasted.group.map(|g| groups.instead_of(g));
            pasted.link = None;
            pasted.position = landing.at + region.position;
            lane.regions.push(pasted);
        }
        area::ordered(&mut lane.regions);
    }
    for (row, t, curve) in matched {
        if let Some(c) = curve {
            let held = &mut after.tracks[t].automation[c];
            area::overwrite(
                held,
                (landing.at + row.start).0,
                (row.end - row.start).0,
                &row.points,
            );
        }
    }
    let placed = area::stated(multitrack, &after);
    let settled = Policies {
        follows: false,
        ..*policies
    };
    Ok(Pasted {
        intents: area::settle(multitrack, placed, &settled),
        regions,
        dropped,
    })
}

#[cfg(test)]
mod tests;
