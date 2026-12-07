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

use crate::clipboard::{CarriedSource, Content, RegionRow};
use crate::{NodeId, SourceId};

use super::edit::MultitrackIntent;
use super::{Multitrack, Region, Second};

/// **A copy of `regions`**: each whole, grouped by the track it is on, their
/// positions measured from the earliest one's start, and the tracks counted
/// from the topmost. Regions the multitrack does not hold are left out;
/// `None` when none is held.
///
/// `origin` names the multitrack the copy is of (see
/// [`Content::Regions::origin`]), and `located` says where a source of it is,
/// for a paste into another one.
pub fn copy(
    multitrack: &Multitrack,
    regions: &[NodeId],
    origin: &str,
    located: &dyn Fn(SourceId) -> Option<String>,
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
    let from = held.iter().map(|(row, _)| *row).min()?;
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
    Some(Content::Regions {
        rows,
        from,
        origin: origin.to_string(),
        sources,
    })
}

/// **What a cut of `regions` takes out**: each take lane that held one,
/// stated whole without it. The copy is [`copy`]'s; a cut is the two.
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

/// **A paste of `content`**, landed where `landing` says: each region whole
/// with a new identity, and its curves with new ones, since an id names one
/// thing; each placed on the active take lane of its track. The crossfades
/// the overlaps make follow, as for any edit a hand makes
/// ([`super::Defaults::crossfade`]).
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
) -> Result<Vec<MultitrackIntent>, String> {
    let Content::Regions {
        rows,
        from,
        origin: copied_from,
        sources,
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
    let depth = rows.iter().map(|row| row.track).max().unwrap_or(0);
    let onto = landing.onto.unwrap_or(*from);
    if onto + depth >= multitrack.tracks.len() {
        return Err(format!(
            "this block is {} track(s) tall and needs {} here; the multitrack has {}",
            depth + 1,
            onto + depth + 1,
            multitrack.tracks.len()
        ));
    }
    let mut next = super::ids::fresh(multitrack);
    let mut mint = || {
        let id = NodeId(next);
        next += 1;
        id
    };
    let mut lanes: Vec<(NodeId, Vec<Region>)> = Vec::new();
    for row in rows {
        let track = &multitrack.tracks[onto + row.track];
        let lane = track
            .active_take_lane()
            .ok_or("a track to paste on has no take lane")?;
        let at = match lanes.iter().position(|(id, _)| *id == lane.id) {
            Some(i) => i,
            None => {
                lanes.push((lane.id, lane.regions.clone()));
                lanes.len() - 1
            }
        };
        for region in &row.regions {
            let mut pasted = region.clone();
            if let Some(source) = region.content.source() {
                let read = here(source)?;
                if let super::Content::Window { window, .. } = &mut pasted.content {
                    window.source.source = read;
                }
            }
            pasted.id = mint();
            for curve in &mut pasted.automation {
                curve.id = mint();
            }
            pasted.position = landing.at + region.position;
            lanes[at].1.push(pasted);
        }
    }
    let mut out: Vec<MultitrackIntent> = lanes
        .into_iter()
        .map(|(take_lane, mut regions)| {
            regions.sort_by(|a, b| {
                a.position
                    .partial_cmp(&b.position)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            MultitrackIntent::SetTakeLane { take_lane, regions }
        })
        .collect();
    let crossed = super::picture::crossfades(multitrack, &out);
    out.extend(crossed);
    Ok(out)
}

#[cfg(test)]
mod tests;
