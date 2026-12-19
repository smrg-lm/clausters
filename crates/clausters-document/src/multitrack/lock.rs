//! **What a region's lock holds**, checked where every edit is applied.
//!
//! A region locks its position, its length or everything ([`Lock`]), and an
//! edit that would change what a lock holds is **refused**, naming the
//! region: one rule in the one door ([`super::edit::apply`]), so a hand's
//! drag, a script's property and a verb's statement all meet it. A verb that
//! acts on several regions leaves the locked ones out before it states
//! anything ([`editable`]), which is the field's behaviour for a selection
//! that holds one: the others move, the locked one stays.
//!
//! A region locked in its position or its length may still be removed;
//! one locked in everything may not.
//!
//! **An edit that states a different lock is the lock being changed**, and
//! may change what the lock held with it. That is what keeps a history
//! whole: undoing a lock puts back the region as it was before it, unlocked,
//! and undoing a move made before the lock then finds nothing locked.

use super::edit::MultitrackIntent;
use super::{ChainOwner, Lock, Multitrack, Region, Track};
use crate::NodeId;

/// **Whether `intent` leaves every lock whole**: `Err` names the first
/// region whose lock it would break, and why.
pub fn check(multitrack: &Multitrack, intent: &MultitrackIntent) -> Result<(), String> {
    match intent {
        MultitrackIntent::PlaceRegion {
            region,
            track,
            take_lane,
            position,
            ..
        } => {
            let Some((t, l, held)) = multitrack.locate(*region) else {
                return Ok(());
            };
            let moved = held.position != *position || t.id != *track || l.id != *take_lane;
            if moved && held.lock.holds_position() {
                return Err(refusal(held, "its position"));
            }
            Ok(())
        }
        MultitrackIntent::TrimRegion {
            region,
            position,
            length,
            content,
        } => {
            let Some((_, _, held)) = multitrack.locate(*region) else {
                return Ok(());
            };
            if held.position != *position && held.lock.holds_position() {
                return Err(refusal(held, "its position"));
            }
            if held.length != *length && held.lock.holds_length() {
                return Err(refusal(held, "its length"));
            }
            if content.as_ref().is_some_and(|c| *c != held.content) && held.lock.everything {
                return Err(refusal(held, "what it reads"));
            }
            Ok(())
        }
        MultitrackIntent::SplitRegion { region, .. } => held_length(multitrack, &[*region]),
        MultitrackIntent::JoinRegions { regions, .. } => held_length(multitrack, regions),
        MultitrackIntent::FadeRegion { region, .. }
        | MultitrackIntent::SetEffects {
            owner: ChainOwner::Region(region),
            ..
        } => held_whole(multitrack, *region),
        MultitrackIntent::SetParameters { values } => {
            values.keys().try_for_each(|p| match p.holder {
                ChainOwner::Region(region) => held_whole(multitrack, region),
                _ => Ok(()),
            })
        }
        MultitrackIntent::SetAutomation { automation, .. } => {
            match owner(multitrack, *automation) {
                Some(held) if held.lock.everything => Err(refusal(held, "everything")),
                _ => Ok(()),
            }
        }
        MultitrackIntent::SetTakeLane { take_lane, regions } => {
            let Some((_, lane)) = multitrack.take_lane(*take_lane) else {
                return Ok(());
            };
            for held in &lane.regions {
                kept(held, regions.iter().find(|r| r.id == held.id))?;
            }
            Ok(())
        }
        MultitrackIntent::SetTracks { tracks } => {
            for held in multitrack.regions() {
                kept(held, find(tracks, held.id))?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// **The regions of `ids` an edit of `what` may reach**: the ones whose lock
/// does not hold it, in the order given. What a verb over several regions
/// acts on.
pub fn editable(multitrack: &Multitrack, ids: &[NodeId], what: Held) -> Vec<NodeId> {
    ids.iter()
        .copied()
        .filter(|id| {
            multitrack
                .locate(*id)
                .is_some_and(|(_, _, r)| !what.held_by(&r.lock))
        })
        .collect()
}

/// **What a verb changes of a region**, which is what a lock is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Where it is.
    Position,
    /// How long it is (and, with it, where an edge is).
    Length,
    /// Anything else: what it reads, its level, its edges, its curves.
    Rest,
}

impl Held {
    /// Whether `lock` holds this.
    pub fn held_by(self, lock: &Lock) -> bool {
        match self {
            Held::Position => lock.holds_position(),
            Held::Length => lock.holds_length(),
            Held::Rest => lock.everything,
        }
    }
}

fn refusal(region: &Region, what: &str) -> String {
    let name = region
        .name
        .clone()
        .unwrap_or_else(|| format!("region {}", region.id.0));
    format!("{name} is locked: its lock holds {what}")
}

/// Refuses where `region`'s lock holds everything.
fn held_whole(multitrack: &Multitrack, region: NodeId) -> Result<(), String> {
    match multitrack.locate(region) {
        Some((_, _, held)) if held.lock.everything => Err(refusal(held, "everything")),
        _ => Ok(()),
    }
}

fn held_length(multitrack: &Multitrack, regions: &[NodeId]) -> Result<(), String> {
    for id in regions {
        if let Some((_, _, held)) = multitrack.locate(*id)
            && held.lock.holds_length()
        {
            return Err(refusal(held, "its length"));
        }
    }
    Ok(())
}

/// The region that holds curve `automation`, when a region does.
fn owner(multitrack: &Multitrack, automation: NodeId) -> Option<&Region> {
    multitrack
        .regions()
        .find(|r| r.automation.iter().any(|a| a.id == automation))
}

fn find(tracks: &[Track], id: NodeId) -> Option<&Region> {
    tracks
        .iter()
        .flat_map(|t| t.take_lanes.iter())
        .flat_map(|l| l.regions.iter())
        .find(|r| r.id == id)
}

/// **Whether `after` keeps what `held`'s lock holds**: a region gone, moved,
/// resized or otherwise changed against its lock is refused; one whose lock
/// the edit changes is the lock being changed.
fn kept(held: &Region, after: Option<&Region>) -> Result<(), String> {
    if !held.lock.holds_any() {
        return Ok(());
    }
    let Some(after) = after else {
        return if held.lock.everything {
            Err(refusal(held, "everything"))
        } else {
            Ok(())
        };
    };
    if after.lock != held.lock {
        return Ok(());
    }
    if held.lock.everything {
        return if after == held {
            Ok(())
        } else {
            Err(refusal(held, "everything"))
        };
    }
    if held.lock.position && after.position != held.position {
        return Err(refusal(held, "its position"));
    }
    if held.lock.length && after.length != held.length {
        return Err(refusal(held, "its length"));
    }
    Ok(())
}
