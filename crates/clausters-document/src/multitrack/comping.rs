//! **Comping**: a track's take lanes made into the one it plays.
//!
//! A track holds several take lanes and plays one ([`Track::active`]), the
//! **comp**. Comping is choosing, span by span, which take the comp reads:
//!
//! - **Promote** ([`promote`]): a span of a take lane written into the comp,
//!   the comp's own regions there taken out; the take keeps its regions, and
//!   what the comp loses that no lane holds is kept in one of its own.
//! - **Move a seam** ([`move_seam`]): where one region of the comp ends and
//!   the next begins, moved, both reading on from their sources.
//! - **Explode** ([`explode`]) a track's other lanes into tracks of their
//!   own, and **collapse** ([`collapse`]) tracks into the lanes of one.
//! - **Crop to the comp** ([`crop`]): the lanes that do not play, gone.
//! - **Match alternates** ([`alternates`]): the regions of the other lanes
//!   that cover the span of one of the comp's.
//!
//! Each answers the edits that do it, the take lane or the tracks stated
//! whole, so one undo puts it back.

use super::area::{Mint, ordered, split_lane};
use super::edit::MultitrackIntent;
use super::{Multitrack, Region, Span, TakeLane, Track, Window};
use crate::NodeId;
use crate::timebase::Second;

/// How near two instants are to be one seam, in seconds.
const NEAR: f64 = 1e-6;

/// The track holding lane `lane`, by index, and the lane's index in it.
fn lane_at(multitrack: &Multitrack, lane: NodeId) -> Option<(usize, usize)> {
    multitrack.tracks.iter().enumerate().find_map(|(t, track)| {
        track
            .take_lanes
            .iter()
            .position(|l| l.id == lane)
            .map(|l| (t, l))
    })
}

/// Whether `a` and `b` are one region but for the ids they were written with.
fn same(a: &Region, b: &Region) -> bool {
    let bare = |region: &Region| {
        let mut region = region.clone();
        region.id = NodeId(0);
        for curve in &mut region.automation {
            curve.id = NodeId(0);
        }
        region
    };
    bare(a) == bare(b)
}

/// **Whether `whole` shows all that `part` does**, at the same instants: the
/// same samples under as long a window or a longer one.
fn shows(whole: &Region, part: &Region) -> bool {
    let (Some(a), Some(b)) = (whole.content.as_window(), part.content.as_window()) else {
        return whole.content == part.content
            && whole.position == part.position
            && whole.length == part.length;
    };
    let offset = |window: &Window, region: &Region| window.start - region.position.0;
    a.source.source == b.source.source
        && (offset(a, whole) - offset(b, part)).abs() < 1e-6
        && whole.position.0 <= part.position.0 + 1e-6
        && whole.end().0 >= part.end().0 - 1e-6
}

/// A take lane of `regions`, called `Take N` by the first number no lane of
/// the track is called by.
pub(super) fn take(track: &mut Track, id: NodeId, regions: Vec<Region>) {
    let name = (1..)
        .map(|n| format!("Take {n}"))
        .find(|name| {
            let called = |lane: &TakeLane| lane.name.as_deref() == Some(name);
            !track.take_lanes.iter().any(called)
        })
        .expect("a number is free");
    track.take_lanes.push(TakeLane {
        id,
        name: Some(name),
        regions,
        extra: Default::default(),
    });
}

/// **What the comp of `track` loses is kept**: those of `under`, regions of
/// it about to be written over, that no other lane shows go into a take lane
/// of their own, whole. The ones a promote wrote are in the take they came
/// from; what is in none is a recording, or a lane that was made the one that
/// plays, and would be nowhere.
pub(super) fn keep_lost(track: &mut Track, under: &[Region], mint: &mut Mint) {
    let held = |kept: &Region| {
        let others = track.take_lanes.iter().enumerate();
        others
            .filter(|(i, _)| *i != track.active)
            .any(|(_, lane)| lane.regions.iter().any(|r| shows(r, kept)))
    };
    let mut lost: Vec<Region> = under.iter().filter(|r| !held(r)).cloned().collect();
    if lost.is_empty() {
        return;
    }
    let id = mint.next();
    for region in &mut lost {
        renumbered(region, mint);
    }
    take(track, id, lost);
}

/// A region as one of its own: new ids for it and its curves.
fn renumbered(region: &mut Region, mint: &mut Mint) {
    region.id = mint.next();
    for curve in &mut region.automation {
        curve.id = mint.next();
    }
}

/// **`span` of take lane `lane` promoted into its track's comp**: what the
/// comp holds there taken out, and the lane's regions there, cut at the
/// span's edges, written in with new ids. The lane keeps its own, and so
/// does what the comp held that no lane does, in one made for it
/// ([`keep_lost`]). No edit where the comp reads the same there already.
///
/// # Errors
/// For a lane that is not here, the comp itself, or an empty span.
pub fn promote(
    multitrack: &Multitrack,
    lane: NodeId,
    span: Span,
) -> Result<Vec<MultitrackIntent>, String> {
    if span.is_empty() {
        return Err("a promote covers some time".into());
    }
    let (t, l) = lane_at(multitrack, lane).ok_or_else(|| format!("no take lane {}", lane.0))?;
    let track = &multitrack.tracks[t];
    if l == track.active {
        return Err("the comp is the lane that plays; promote from another".into());
    }
    let comp = track
        .active_take_lane()
        .ok_or("the track plays no take lane")?;
    let mut mint = Mint::new(multitrack);
    let (_, inside) = split_lane(
        &track.take_lanes[l].regions,
        span.start,
        span.end,
        &mut mint,
        true,
    );
    let (mut kept, plays) = split_lane(&comp.regions, span.start, span.end, &mut mint, false);
    if plays.len() == inside.len() && plays.iter().zip(&inside).all(|(a, b)| same(a, b)) {
        return Ok(Vec::new());
    }
    for mut region in inside {
        renumbered(&mut region, &mut mint);
        kept.push(region);
    }
    ordered(&mut kept);
    let under: Vec<Region> = comp
        .regions
        .iter()
        .filter(|r| r.position < span.end && r.end() > span.start)
        .cloned()
        .collect();
    let mut after = track.clone();
    keep_lost(&mut after, &under, &mut mint);
    if after.take_lanes.len() == track.take_lanes.len() {
        return Ok(vec![MultitrackIntent::SetTakeLane {
            take_lane: comp.id,
            regions: kept,
        }]);
    }
    after.active_take_lane_mut().expect("read above").regions = kept;
    let mut tracks = multitrack.tracks.clone();
    tracks[t] = after;
    Ok(vec![MultitrackIntent::SetTracks { tracks }])
}

/// **The comp's seam at `at` moved to `to`** on track `track`: the region
/// that ends there ends at `to`, and the one that begins there begins at
/// `to`, each reading on from its source.
///
/// # Errors
/// For a track that is not here, no seam at `at`, or a move past either
/// region.
pub fn move_seam(
    multitrack: &Multitrack,
    track: NodeId,
    at: Second,
    to: Second,
) -> Result<Vec<MultitrackIntent>, String> {
    let held = multitrack
        .track(track)
        .ok_or_else(|| format!("no track {}", track.0))?;
    let comp = held
        .active_take_lane()
        .ok_or("the track plays no take lane")?;
    let near = |a: Second, b: Second| (a.0 - b.0).abs() < NEAR;
    let left = comp.regions.iter().position(|r| near(r.end(), at));
    let right = comp.regions.iter().position(|r| near(r.position, at));
    let (Some(left), Some(right)) = (left, right) else {
        return Err(format!("no seam at {}", at.0));
    };
    let mut regions = comp.regions.clone();
    let by = to - at;
    if regions[left].length + by <= Second::ZERO || regions[right].length - by <= Second::ZERO {
        return Err("a seam moves inside the two regions it joins".into());
    }
    regions[left].length += by;
    let second = &mut regions[right];
    second.position += by;
    second.length -= by;
    super::area::advanced(second, by.0);
    Ok(vec![MultitrackIntent::SetTakeLane {
        take_lane: comp.id,
        regions,
    }])
}

/// **Track `track`'s other lanes exploded into tracks**, one each, under it,
/// named after it and the lane; the track keeps the lane it plays.
///
/// # Errors
/// For a track that is not here or holds one lane.
pub fn explode(multitrack: &Multitrack, track: NodeId) -> Result<Vec<MultitrackIntent>, String> {
    let at = multitrack
        .tracks
        .iter()
        .position(|t| t.id == track)
        .ok_or_else(|| format!("no track {}", track.0))?;
    let held = &multitrack.tracks[at];
    if held.take_lanes.len() < 2 {
        return Err("the track holds one take lane".into());
    }
    let mut mint = Mint::new(multitrack);
    let mut tracks = multitrack.tracks.clone();
    let mut made = Vec::new();
    for (n, lane) in held.take_lanes.iter().enumerate() {
        if n == held.active {
            continue;
        }
        let mut new = Track::new(mint.next(), lane.id);
        new.take_lanes = vec![lane.clone()];
        new.channels = held.channels;
        new.name = Some(format!(
            "{} {}",
            super::picture::label(held),
            super::picture::lane_label(held, n)
        ));
        made.push(new);
    }
    let keep = held.take_lanes[held.active].clone();
    tracks[at].take_lanes = vec![keep];
    tracks[at].active = 0;
    for (k, new) in made.into_iter().enumerate() {
        tracks.insert(at + 1 + k, new);
    }
    Ok(vec![MultitrackIntent::SetTracks { tracks }])
}

/// **Tracks collapsed into the first's lanes**: the lanes of each other
/// track, the ones it does not play among them, become take lanes of the
/// first, after its own, and the other tracks go; one with nothing in it is
/// carried only when it plays. The first keeps playing its comp.
///
/// # Errors
/// For fewer than two tracks, or one that is not here.
pub fn collapse(
    multitrack: &Multitrack,
    tracks: &[NodeId],
) -> Result<Vec<MultitrackIntent>, String> {
    if tracks.len() < 2 {
        return Err("a collapse is of two tracks or more".into());
    }
    for id in tracks {
        multitrack
            .track(*id)
            .ok_or_else(|| format!("no track {}", id.0))?;
    }
    let mut all = multitrack.tracks.clone();
    let lanes: Vec<TakeLane> = tracks[1..]
        .iter()
        .filter_map(|id| multitrack.track(*id))
        .flat_map(|t| {
            let lanes = t.take_lanes.iter().enumerate();
            lanes.filter(|(at, lane)| *at == t.active || !lane.regions.is_empty())
        })
        .map(|(_, lane)| lane.clone())
        .collect();
    let first = all.iter_mut().find(|t| t.id == tracks[0]).expect("checked");
    first.take_lanes.extend(lanes);
    all.retain(|t| !tracks[1..].contains(&t.id));
    Ok(vec![MultitrackIntent::SetTracks { tracks: all }])
}

/// **Track `track` cropped to its comp**: the lanes it does not play, gone.
///
/// # Errors
/// For a track that is not here.
pub fn crop(multitrack: &Multitrack, track: NodeId) -> Result<Vec<MultitrackIntent>, String> {
    let mut tracks = multitrack.tracks.clone();
    let held = tracks
        .iter_mut()
        .find(|t| t.id == track)
        .ok_or_else(|| format!("no track {}", track.0))?;
    if held.take_lanes.len() < 2 {
        return Ok(Vec::new());
    }
    let comp = held
        .take_lanes
        .remove(held.active.min(held.take_lanes.len() - 1));
    held.take_lanes = vec![comp];
    held.active = 0;
    Ok(vec![MultitrackIntent::SetTracks { tracks }])
}

/// **The alternates of region `region`**: the regions of its track's other
/// lanes that cover its span, which a box of the comp may be a part of.
pub fn alternates(multitrack: &Multitrack, region: NodeId) -> Vec<NodeId> {
    let Some((track, lane, held)) = multitrack.locate(region) else {
        return Vec::new();
    };
    let covers =
        |r: &Region| r.position.0 <= held.position.0 + NEAR && r.end().0 >= held.end().0 - NEAR;
    track
        .take_lanes
        .iter()
        .filter(|l| l.id != lane.id)
        .flat_map(|l| l.regions.iter())
        .filter(|r| covers(r))
        .map(|r| r.id)
        .collect()
}

/// **Region `region` of the comp replaced by its next alternate**: the
/// span it covers promoted ([`promote`]) from the next lane that holds a
/// region covering it, after the one whose region shows what it shows (the
/// first when none does), so a repeated call cycles through the
/// takes of that span.
///
/// # Errors
/// For a region that is not in a comp, or one with no alternate.
pub fn next_alternate(
    multitrack: &Multitrack,
    region: NodeId,
) -> Result<Vec<MultitrackIntent>, String> {
    let (track, lane, held) = multitrack
        .locate(region)
        .ok_or_else(|| format!("no region {}", region.0))?;
    if track.active_take_lane().map(|l| l.id) != Some(lane.id) {
        return Err("an alternate replaces a box of the comp".into());
    }
    let others = alternates(multitrack, region);
    let lane_of = |id: NodeId| multitrack.locate(id).map(|(_, l, _)| l.id);
    let lanes: Vec<NodeId> = others.iter().filter_map(|r| lane_of(*r)).collect();
    if lanes.is_empty() {
        return Err("no other take lane holds this span".into());
    }
    let reads = |id: NodeId| {
        multitrack
            .locate(id)
            .is_some_and(|(_, _, r)| shows(r, held))
    };
    let next = others
        .iter()
        .position(|r| reads(*r))
        .map_or(0, |at| (at + 1) % lanes.len());
    promote(
        multitrack,
        lanes[next],
        Span::new(held.position, held.end()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::edit::apply;
    use crate::multitrack::{Content, Region, Window};
    use crate::{Lifetime, SourceId, SourceRef};

    fn region(id: u64, source: u64, at: f64, length: f64) -> Region {
        let window = Window {
            source: SourceRef {
                source: SourceId(source),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: at,
            duration: 60.0,
        };
        Region::new(
            NodeId(id),
            Second(at),
            Second(length),
            Content::window(window),
        )
    }

    /// A track with a comp reading take 1 over [0, 8) and a second lane,
    /// take 2, over the same span.
    fn takes() -> Multitrack {
        let mut t = Track::new(NodeId(1), NodeId(2));
        t.take_lanes[0].regions = vec![region(10, 1, 0.0, 8.0)];
        let mut second = TakeLane::new(NodeId(3));
        second.regions = vec![region(11, 2, 0.0, 8.0)];
        t.take_lanes.push(second);
        Multitrack {
            tracks: vec![t],
            ..Multitrack::default()
        }
    }

    fn applied(m: &Multitrack, intents: &[MultitrackIntent]) -> Multitrack {
        let mut out = m.clone();
        for intent in intents {
            let done = apply(
                &mut out,
                intent,
                &crate::intent::Against::unstated(),
                &crate::intent::Rules::none(),
            );
            assert!(done.applied, "{intent:?}: {:?}", done.reason);
        }
        out
    }

    fn sources(m: &Multitrack) -> Vec<(f64, f64, u64)> {
        m.tracks[0].take_lanes[0]
            .regions
            .iter()
            .map(|r| {
                let Content::Window { window, .. } = &r.content else {
                    panic!("a window");
                };
                (r.position.0, r.length.0, window.source.source.0)
            })
            .collect()
    }

    /// **A span promoted from take 2 is what the comp reads there**, take 1
    /// on either side; the take keeps its region.
    #[test]
    fn a_promoted_span_is_what_the_comp_reads() {
        let m = takes();
        let span = Span::new(Second(2.0), Second(4.0));
        let after = applied(&m, &promote(&m, NodeId(3), span).unwrap());
        assert_eq!(
            sources(&after),
            vec![(0.0, 2.0, 1), (2.0, 2.0, 2), (4.0, 4.0, 1)]
        );
        assert_eq!(after.tracks[0].take_lanes[1].regions.len(), 1);
        assert_eq!(promote(&after, NodeId(3), span), Ok(Vec::new()), "it plays");
        let within = Span::new(Second(2.5), Second(3.5));
        assert_eq!(promote(&after, NodeId(3), within), Ok(Vec::new()));
        assert!(promote(&m, NodeId(2), span).is_err(), "not from the comp");
    }

    /// **The comp's box cycles through its alternates**: take 2 over the
    /// span, then take 3, then take 1, which only the comp held.
    #[test]
    fn a_box_of_the_comp_cycles_through_its_alternates() {
        let mut m = takes();
        let mut third = TakeLane::new(NodeId(4));
        third.regions = vec![region(12, 3, 0.0, 8.0)];
        m.tracks[0].take_lanes.push(third);
        let mut read = Vec::new();
        for _ in 0..3 {
            let comp = m.tracks[0].take_lanes[0].regions[0].id;
            m = applied(&m, &next_alternate(&m, comp).unwrap());
            read.push(sources(&m)[0].2);
        }
        assert_eq!(read, vec![2, 3, 1]);
        assert_eq!(m.tracks[0].take_lanes.len(), 4, "kept once");
        let other = m.tracks[0].take_lanes[1].regions[0].id;
        assert!(next_alternate(&m, other).is_err(), "only the comp's");
    }

    /// **A piece of the comp cycles as a whole box does**: the takes that
    /// cover it, each read from where the piece is, wherever it was cut.
    #[test]
    fn a_piece_of_the_comp_cycles_through_the_takes_that_cover_it() {
        let mut m = takes();
        let mut third = TakeLane::new(NodeId(4));
        third.regions = vec![region(12, 3, 0.0, 8.0)];
        m.tracks[0].take_lanes.push(third);
        let span = Span::new(Second(2.0), Second(4.0));
        m = applied(&m, &promote(&m, NodeId(3), span).unwrap());
        let mut read = Vec::new();
        for _ in 0..3 {
            let piece = m.tracks[0].take_lanes[0].regions[1].id;
            m = applied(&m, &next_alternate(&m, piece).unwrap());
            read.push(sources(&m)[1]);
        }
        assert_eq!(read, vec![(2.0, 2.0, 3), (2.0, 2.0, 1), (2.0, 2.0, 2)]);
        let Content::Window { window, .. } = &m.tracks[0].take_lanes[0].regions[1].content else {
            panic!("a window");
        };
        assert_eq!(window.start, 2.0);
    }

    /// **No recording leaves the track by comping**: with a take made the
    /// lane that plays, a span promoted over it and an alternate chosen in
    /// its place leave every source whole in some lane.
    #[test]
    fn what_the_comp_loses_is_kept_whole() {
        let whole = |m: &Multitrack, source: u64| {
            m.tracks[0].take_lanes.iter().any(|lane| {
                lane.regions.iter().any(|r| {
                    let window = r.content.as_window().expect("a window");
                    window.source.source.0 == source && (r.position.0, r.length.0) == (0.0, 8.0)
                })
            })
        };
        let mut m = takes();
        m.tracks[0].active = 1;
        let span = Span::new(Second(2.0), Second(4.0));
        let promoted = applied(&m, &promote(&m, NodeId(2), span).unwrap());
        assert!(whole(&promoted, 1) && whole(&promoted, 2));
        let kept = &promoted.tracks[0].take_lanes[2];
        assert_eq!(kept.name.as_deref(), Some("Take 1"));
        let other = applied(&m, &next_alternate(&m, NodeId(11)).unwrap());
        assert!(whole(&other, 1) && whole(&other, 2));
    }

    /// **A collapse carries every lane that holds something**, whichever of
    /// the tracks is the first.
    #[test]
    fn a_collapse_carries_the_takes_of_every_track() {
        let mut m = takes();
        let mut other = Track::new(NodeId(20), NodeId(21));
        other.take_lanes[0].regions = vec![region(22, 5, 0.0, 8.0)];
        other.take_lanes.push(TakeLane::new(NodeId(23)));
        m.tracks.push(other);
        for (order, lanes) in [([20, 1], 4), ([1, 20], 3)] {
            let ids = order.map(NodeId);
            let after = applied(&m, &collapse(&m, &ids).unwrap());
            assert_eq!(after.tracks.len(), 1);
            assert_eq!(after.tracks[0].take_lanes.len(), lanes, "{order:?}");
        }
    }

    /// **A seam moved**: take 2 reaches later, take 1 starts later, each
    /// reading on from its source.
    #[test]
    fn a_seam_moves_both_regions() {
        let m = takes();
        let span = Span::new(Second(2.0), Second(4.0));
        let m = applied(&m, &promote(&m, NodeId(3), span).unwrap());
        let after = applied(
            &m,
            &move_seam(&m, NodeId(1), Second(4.0), Second(5.0)).unwrap(),
        );
        assert_eq!(
            sources(&after),
            vec![(0.0, 2.0, 1), (2.0, 3.0, 2), (5.0, 3.0, 1)]
        );
        let last = &after.tracks[0].take_lanes[0].regions[2];
        let Content::Window { window, .. } = &last.content else {
            panic!("a window");
        };
        assert_eq!(window.start, 5.0, "it reads on from its source");
    }

    /// **Explode, collapse and crop**: lanes into tracks and back, and the
    /// lanes that do not play gone; alternates are the other lane's region.
    #[test]
    fn lanes_explode_collapse_and_crop() {
        let m = takes();
        assert_eq!(alternates(&m, NodeId(10)), vec![NodeId(11)]);
        let exploded = applied(&m, &explode(&m, NodeId(1)).unwrap());
        assert_eq!(exploded.tracks.len(), 2);
        assert_eq!(exploded.tracks[0].take_lanes.len(), 1);
        let ids: Vec<NodeId> = exploded.tracks.iter().map(|t| t.id).collect();
        let collapsed = applied(&exploded, &collapse(&exploded, &ids).unwrap());
        assert_eq!(collapsed.tracks.len(), 1);
        assert_eq!(collapsed.tracks[0].take_lanes.len(), 2);
        let cropped = applied(&collapsed, &crop(&collapsed, NodeId(1)).unwrap());
        assert_eq!(cropped.tracks[0].take_lanes.len(), 1);
        assert_eq!(cropped.tracks[0].take_lanes[0].regions[0].id, NodeId(10));
    }
}
