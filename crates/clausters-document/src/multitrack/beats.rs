//! **What a tempo change moves**: the regions fixed on beats.
//!
//! The multitrack places everything in seconds, and a tempo change moves
//! nothing on its own: the tempo map is a musical structure over that time.
//! A region may say otherwise ([`Timebase`]): one fixed on beats keeps the
//! beat it starts on, so a change of the map that moves that beat moves the
//! region; one fixed on beats and stretched keeps the beat it ends on too,
//! its playrate following so it still reads the same span of its source, its
//! fades, its curves and its snap point scaled with it (a region's curves
//! scale in time when it is stretched, `super::behaviour`).
//!
//! So a change of the tempo map is a verb that states those moves beside the
//! map ([`retempo`]), and every writer of the map goes through it: the
//! policy is the regions', and an edit of the map alone would leave them
//! where the old map put them.

use super::area::{self, Overlap, Policies};
use super::edit::MultitrackIntent;
use super::nodes::tempo_map;
use super::{Content, Fade, Multitrack, Region, Tempo, Timebase, Track};
use crate::timebase::Second;
use clausters_core::timing::tempomap::TempoMap;

/// **The tempo a multitrack that states none is read at**, in beats per
/// second: one, so a beat of its ruler is a second. What its ruler counts
/// beats by, where a region fixed on beats sits, and what a change of a map
/// that was empty is measured from. Not written into a multitrack that said
/// no tempo: it did not say one.
pub const DEFAULT_TEMPO: f64 = 1.0;

/// **The axis `region` is fixed on**, on `track`: its own, or its
/// track's where it states none, or time.
pub fn timebase_of(track: &Track, region: &Region) -> Timebase {
    region.timebase.or(track.timebase).unwrap_or(Timebase::Time)
}

/// **The edits that make `tempo` the multitrack's tempo map**: the map,
/// and each region fixed on beats moved (and stretched, where it says so)
/// to keep its beats under the new map, and the curves of a track fixed on
/// beats with them. A region whose lock holds its position, or its length for
/// a stretch, stays where it is, and so do the markers and the sections, which
/// are the multitrack's and in time.
///
/// **The regions it moves are settled as any edit's are** ([`area::settle`]):
/// while automation follows, the curves of a track that is not fixed on beats
/// go with them, and an overlap it makes is crossfaded where `policies` say
/// so. **It cuts nothing**: under [`Overlap::Replace`] what comes to overlap
/// stays layered, since a tempo passed on the way to another one would take
/// away what no hand put a region over.
pub fn retempo(
    multitrack: &Multitrack,
    tempo: &[Tempo],
    policies: &Policies,
) -> Vec<MultitrackIntent> {
    let mut ordered = tempo.to_vec();
    ordered.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    let before = tempo_map(multitrack, DEFAULT_TEMPO);
    let mut after = multitrack.clone();
    after.tempo.clone_from(&ordered);
    let now = tempo_map(&after, DEFAULT_TEMPO);
    for track in &mut after.tracks {
        let track_base = track.timebase;
        for region in track
            .take_lanes
            .iter_mut()
            .flat_map(|l| l.regions.iter_mut())
        {
            retime(region, region.timebase.or(track_base), &before, &now);
        }
        // the curves of a track fixed on the beats are beside its boxes
        if on_beats(track_base) {
            let moved = |at: Second| Second(now.secs_at(before.beats_at(at.get())));
            for curve in &mut track.automation {
                for point in &mut curve.points {
                    point.at = moved(point.at);
                }
                for region in &mut curve.regions {
                    region.start = moved(region.start);
                    region.end = moved(region.end);
                }
            }
        }
    }
    let mut out = vec![MultitrackIntent::SetTempoMap { tempo: ordered }];
    if policies.follows {
        area::follow(multitrack, &mut after, |track| !on_beats(track.timebase));
    }
    out.extend(area::stated(multitrack, &after));
    let crossfades = policies.overlap(multitrack) == Overlap::Crossfade;
    let crossed = super::picture::crossfaded(multitrack, &out, crossfades);
    out.extend(crossed);
    out
}

/// Whether a track of `timebase` has its own curves on its beats.
fn on_beats(timebase: Option<Timebase>) -> bool {
    timebase.is_some_and(|base| base != Timebase::Time)
}

/// **One region kept on its beats** from the map `before` to the map `now`,
/// on the axis `timebase` says.
fn retime(region: &mut Region, timebase: Option<Timebase>, before: &TempoMap, now: &TempoMap) {
    let Some(timebase) = timebase else {
        return;
    };
    if timebase == Timebase::Time || region.lock.holds_position() {
        return;
    }
    let start = before.beats_at(region.position.get());
    let position = now.secs_at(start);
    if timebase == Timebase::BeatsStretched && !region.lock.holds_length() {
        let end = now.secs_at(before.beats_at(region.end().get()));
        let length = end - position;
        if length > 0.0 && region.length.get() > 0.0 {
            stretch(region, length / region.length.get());
        }
    }
    region.position = Second(position);
}

/// **A region stretched in time by `k`**: `k` times as long, reading the
/// same span of its source at a playrate `k` times slower, its fades, its
/// curves and its snap point `k` times as far from its start.
pub fn stretch(region: &mut Region, k: f64) {
    if !(k.is_finite() && k > 0.0) {
        return;
    }
    region.length = Second(region.length.get() * k);
    region.snap = Second(region.snap.get() * k);
    if let Content::Window { playrate, .. } = &mut region.content {
        *playrate /= k;
    }
    let scaled = |fade: &mut Option<Fade>| {
        if let Some(fade) = fade {
            fade.length = Second(fade.length.get() * k);
        }
    };
    scaled(&mut region.fade_in);
    scaled(&mut region.fade_out);
    for curve in &mut region.automation {
        for point in &mut curve.points {
            point.at = Second(point.at.get() * k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::{Track, Window};
    use crate::timebase::Beat;
    use crate::{Lifetime, NodeId, SourceId, SourceRef};

    fn region(id: u64, at: f64, timebase: Option<Timebase>) -> Region {
        let window = Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 8.0,
        };
        let mut r = Region::new(NodeId(id), Second(at), Second(2.0), Content::window(window));
        r.timebase = timebase;
        r
    }

    fn holding(regions: Vec<Region>) -> Multitrack {
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0].regions = regions;
        Multitrack {
            tempo: vec![Tempo::at(Beat(0.0), 1.0)],
            tracks: vec![track],
            ..Multitrack::default()
        }
    }

    fn applied(m: &Multitrack, intents: &[MultitrackIntent]) -> Multitrack {
        let mut out = m.clone();
        for intent in intents {
            let done = crate::multitrack::edit::apply(
                &mut out,
                intent,
                &crate::intent::Against::unstated(),
                &crate::intent::Rules::none(),
            );
            assert!(done.applied, "{intent:?}: {:?}", done.reason);
        }
        out
    }

    fn layered() -> Policies {
        Policies {
            overlap: Some(Overlap::Layer),
            ..Policies::default()
        }
    }

    fn crossfading() -> Policies {
        Policies {
            overlap: Some(Overlap::Crossfade),
            ..Policies::default()
        }
    }

    /// **Two boxes a faster tempo makes overlap are crossfaded over the
    /// overlap**, and parted again they have no crossfade; an overlap that
    /// replaces cuts neither.
    #[test]
    fn boxes_a_tempo_makes_overlap_are_crossfaded() {
        let beats = Some(Timebase::Beats);
        let m = holding(vec![region(10, 0.0, beats), region(11, 2.0, beats)]);
        let at = |tempo| [Tempo::at(Beat(0.0), tempo)];
        let faster = applied(&m, &retempo(&m, &at(2.0), &crossfading()));
        let r = |m: &Multitrack, id| m.locate(NodeId(id)).unwrap().2.clone();
        let length = |fade: Option<Fade>| fade.map(|f| f.length);
        assert_eq!(length(r(&faster, 10).fade_out), Some(Second(1.0)));
        assert_eq!(length(r(&faster, 11).fade_in), Some(Second(1.0)));
        let back = applied(&faster, &retempo(&faster, &at(1.0), &crossfading()));
        assert_eq!(r(&back, 11).position, Second(2.0));
        assert!(r(&back, 10).fade_out.is_none_or(|f| !f.crossfade));
        assert!(r(&back, 11).fade_in.is_none_or(|f| !f.crossfade));
        let replace = Policies {
            overlap: Some(Overlap::Replace),
            ..Policies::default()
        };
        let kept = applied(&m, &retempo(&m, &at(2.0), &replace));
        assert_eq!(r(&kept, 10).length, Second(2.0), "nothing is cut");
    }

    /// **While automation follows, the curves go with the boxes a tempo
    /// moves**, each box with its own where one lands on another's place, and
    /// once on a track fixed on beats, whose curves the tempo moves.
    #[test]
    fn the_curves_under_the_boxes_a_tempo_moves_follow() {
        let port = |name: &str| {
            crate::multitrack::target::CurveTarget {
                owner: None,
                port: name.into(),
            }
            .write()
        };
        let point = |at: f64, value: f64| crate::Point {
            at: Second(at),
            value,
            data: crate::Opaque::none(),
        };
        for base in [None, Some(Timebase::Beats)] {
            let beats = Some(Timebase::Beats);
            let mut m = holding(vec![region(10, 4.0, beats), region(11, 8.0, beats)]);
            let mut curve = crate::multitrack::Automation::new(NodeId(9), port("gain"));
            curve.points = vec![point(5.0, 0.25), point(9.0, 0.75)];
            m.tracks[0].automation.push(curve);
            m.tracks[0].timebase = base;
            let policies = Policies {
                follows: true,
                ..layered()
            };
            let after = applied(&m, &retempo(&m, &[Tempo::at(Beat(0.0), 2.0)], &policies));
            let points = &after.tracks[0].automation[0].points;
            // a second into each box, as they were, or on the beats of each
            let at = if base.is_none() {
                [3.0, 5.0]
            } else {
                [2.5, 4.5]
            };
            for (at, value) in at.into_iter().zip([0.25, 0.75]) {
                let there = |p: &crate::Point<Second>| p.at == Second(at) && p.value == value;
                assert!(points.iter().any(there), "{base:?}: {points:?}");
            }
        }
    }

    /// **The curves of a track fixed on the beats keep them** with its boxes,
    /// and those of one in time stay.
    #[test]
    fn a_tempo_change_moves_the_curves_of_a_track_on_the_beats() {
        for (base, at) in [(Some(Timebase::Beats), 2.0), (None, 4.0)] {
            let mut m = holding(vec![region(10, 4.0, None)]);
            let mut curve = crate::multitrack::Automation::new(NodeId(9), crate::Opaque::none());
            curve.points = vec![crate::Point {
                at: Second(4.0),
                value: 0.5,
                data: crate::Opaque::none(),
            }];
            m.tracks[0].automation.push(curve);
            m.tracks[0].timebase = base;
            let after = applied(&m, &retempo(&m, &[Tempo::at(Beat(0.0), 2.0)], &layered()));
            assert_eq!(after.tracks[0].automation[0].points[0].at, Second(at));
            let box_ = after.locate(NodeId(10)).unwrap().2;
            assert_eq!(box_.position, Second(at), "as its box");
        }
    }

    /// **A tempo twice as fast moves a region fixed on beats to half its
    /// time, stretches one fixed on beats and stretched, and leaves one fixed
    /// in time where it was.**
    #[test]
    fn a_tempo_change_moves_what_is_fixed_on_beats() {
        let m = holding(vec![
            region(10, 4.0, None),
            region(11, 4.0, Some(Timebase::Beats)),
            region(12, 4.0, Some(Timebase::BeatsStretched)),
        ]);
        let intents = retempo(&m, &[Tempo::at(Beat(0.0), 2.0)], &layered());
        let after = applied(&m, &intents);
        assert_eq!(after.tempo[0].tempo, 2.0);
        let r = |id| after.locate(NodeId(id)).unwrap().2.clone();
        assert_eq!(r(10).position, Second(4.0), "fixed in time");
        assert_eq!(r(11).position, Second(2.0), "on its beat");
        assert_eq!(r(11).length, Second(2.0), "its length in seconds kept");
        assert_eq!(r(12).position, Second(2.0));
        assert_eq!(r(12).length, Second(1.0), "stretched with its beats");
        assert_eq!(r(12).rate(), 2.0, "reading the same span of its source");
    }

    /// A region whose lock holds its position stays where it is.
    #[test]
    fn a_locked_region_is_not_moved_by_the_tempo() {
        let mut held = region(11, 4.0, Some(Timebase::Beats));
        held.lock.position = true;
        let m = holding(vec![held]);
        let after = applied(&m, &retempo(&m, &[Tempo::at(Beat(0.0), 2.0)], &layered()));
        assert_eq!(after.locate(NodeId(11)).unwrap().2.position, Second(4.0));
    }

    /// **A track fixed on beats moves its regions that state no axis of
    /// their own**, and leaves one that says time where it was.
    #[test]
    fn a_track_s_timebase_is_its_regions_unless_they_state_one() {
        let mut m = holding(vec![
            region(10, 4.0, None),
            region(11, 4.0, Some(Timebase::Time)),
        ]);
        m.tracks[0].timebase = Some(Timebase::Beats);
        let after = applied(&m, &retempo(&m, &[Tempo::at(Beat(0.0), 2.0)], &layered()));
        let r = |id| after.locate(NodeId(id)).unwrap().2.clone();
        assert_eq!(r(10).position, Second(2.0), "on the track's beats");
        assert_eq!(r(11).position, Second(4.0), "its own axis, time");
        assert_eq!(
            timebase_of(&after.tracks[0], &r(10)),
            Timebase::Beats,
            "read through its track"
        );
    }
}
