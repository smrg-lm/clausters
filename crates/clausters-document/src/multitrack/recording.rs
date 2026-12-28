//! **Where a recording lands**: what a pass of the transport recorded, made
//! into regions of its track.
//!
//! A recording is one file per track, written without a stop from the instant
//! the transport rolled, so what one place of the timeline sounded against is
//! a window onto it ([`passes`]): a loop gone round three times is three
//! windows, a punch is the part of each inside its span, and the latency is
//! how far into the file every window starts. No sample is moved or written
//! again for any of it, and dragging a region's edge shows what the punch or
//! the pre-roll left out.
//!
//! [`land`] puts the windows on the track. **What plays is the last pass**,
//! written into the comp as a promote writes a take
//! ([`super::comping::promote`]). The earlier passes, and what the comp held
//! there, are take lanes of the track, so nothing recorded is lost and any
//! of it can be promoted back. A first take over nothing makes no lane.

use serde::{Deserialize, Serialize};

use super::area::{Mint, advanced, cut, ordered, split_lane};
use super::comping::{keep_lost, take};
use super::edit::MultitrackIntent;
use super::{Content, Multitrack, Region, Span, Track, Window};
use crate::timebase::Second;
use crate::{Lifetime, NodeId, SourceId, SourceRef};

/// The shortest pass a loop leaves, in seconds: a transport stopped just past
/// the loop's start has not played a pass of it.
const SHORTEST: f64 = 0.1;

/// **Whether a track's input is heard through it.**
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Monitor {
    /// Never: it is heard some other way, or not at all.
    #[default]
    Off,
    /// While the track is armed and does not play what it holds: with the
    /// transport stopped, and while it records.
    Auto,
    /// Always.
    On,
}

impl Monitor {
    /// The three, in the order a control goes through them.
    pub const ALL: [Monitor; 3] = [Monitor::Off, Monitor::Auto, Monitor::On];

    /// Off, which is what a track that says nothing is.
    pub fn is_off(&self) -> bool {
        *self == Monitor::Off
    }

    /// The one after it, round.
    #[must_use]
    pub fn next(self) -> Monitor {
        match self {
            Monitor::Off => Monitor::Auto,
            Monitor::Auto => Monitor::On,
            Monitor::On => Monitor::Off,
        }
    }

    /// Whether the input is heard on a track `armed`, with the transport
    /// `rolling` and the track `recording`.
    #[must_use]
    pub fn heard(self, armed: bool, rolling: bool, recording: bool) -> bool {
        match self {
            Monitor::Off => false,
            Monitor::Auto => armed && (recording || !rolling),
            Monitor::On => true,
        }
    }
}

/// **The device's channels `track` records**, of the `inputs` it has: those
/// the track names that are there, or as many as it plays, `width`
/// ([`super::read::track_width`]), from the first, where it names none.
#[must_use]
pub fn inputs_of(track: &Track, width: usize, inputs: usize) -> Vec<usize> {
    if track.record_inputs.is_empty() {
        return (0..width.min(inputs)).collect();
    }
    let named = track.record_inputs.iter().copied();
    named.filter(|input| *input < inputs).collect()
}

/// **The inputs `track` names that a device of `inputs` has not**, which a
/// recording leaves out.
#[must_use]
pub fn inputs_missing(track: &Track, inputs: usize) -> Vec<usize> {
    let named = track.record_inputs.iter().copied();
    named.filter(|input| *input >= inputs).collect()
}

/// **Whether what `track` records is notes**, and not a sound: it has an
/// instrument, or what it plays is boxes and every one reads a sequence, as
/// `sequence` says of a source.
#[must_use]
pub fn of_notes(track: &Track, sequence: impl Fn(SourceId) -> bool) -> bool {
    if track.instrument.is_some() {
        return true;
    }
    let regions = track.active_take_lane().map_or(&[][..], |l| &l.regions);
    !regions.is_empty() && (regions.iter()).all(|r| r.content.source().is_some_and(&sequence))
}

/// **What a transport did while it recorded**, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rolled {
    /// Where on the timeline it rolled from, with the file's first frame.
    pub from: f64,
    /// How long it rolled.
    pub lasted: f64,
    /// The span it looped over, while it did.
    pub looping: Option<Span>,
    /// The span recorded, where only one is: a punch.
    pub within: Option<Span>,
    /// How late what was played along with it is in the file.
    pub latency: f64,
}

/// **One pass over a stretch of the timeline**: the span of it, and the
/// second of the file that lines up with the span's start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pass {
    /// Where it lies.
    pub span: Span,
    /// The second of the recording it is read from.
    pub read: f64,
}

/// **The passes `rolled` made**, in the order they were played.
#[must_use]
pub fn passes(rolled: &Rolled) -> Vec<Pass> {
    let looping = rolled
        .looping
        .filter(|l| rolled.from < l.end.0 && l.end.0 - l.start.0 >= 1e-3);
    let (mut at, mut played) = (rolled.from, 0.0);
    let mut out: Vec<Pass> = Vec::new();
    while rolled.lasted - played > 1e-6 {
        let left = rolled.lasted - played;
        let lasts = looping.map_or(left, |l| (l.end.0 - at).min(left));
        let (mut from, mut to) = (at, at + lasts);
        if let Some(within) = rolled.within {
            from = from.max(within.start.0);
            to = to.min(within.end.0);
        }
        if to - from > 1e-6 {
            out.push(Pass {
                span: Span::new(Second(from), Second(to)),
                read: rolled.latency + played + (from - at),
            });
        }
        played += lasts;
        at = looping.map_or(at + lasts, |l| l.start.0);
    }
    if out.len() > 1 {
        out.retain(|p| p.span.end.0 - p.span.start.0 >= SHORTEST);
    }
    out
}

/// **The pass of `passes` the track plays**: the last one that reached as far
/// as the others, which one a hand stopped early did not.
fn playing(passes: &[Pass]) -> Option<&Pass> {
    let ends = passes.iter().map(|p| p.span.end.0);
    let furthest = ends.fold(f64::NEG_INFINITY, f64::max);
    (passes.iter().rev()).find(|p| p.span.end.0 >= furthest - 1e-6)
}

/// **What one track recorded.**
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    /// The track.
    pub track: NodeId,
    /// The file, already in the caller's table.
    pub source: SourceId,
    /// What its regions are called.
    pub name: Option<String>,
    /// The passes over it, in order.
    pub passes: Vec<Pass>,
    /// **Where the latency changed as it was recorded**: from each second of
    /// the file, as the passes count them, it is read that many seconds later
    /// than they say. In order, and empty where one latency holds for all.
    pub moved: Vec<(f64, f64)>,
}

/// **The regions `pass` of `recorded` is**: one, or one from each change of
/// the latency inside it on, each read from where its own latency puts it.
fn regions(recorded: &Recorded, pass: &Pass, mint: &mut Mint) -> Vec<Region> {
    let mut out = Vec::new();
    let mut last = region(recorded, pass, mint.next());
    let mut by = 0.0;
    for &(from, now) in &recorded.moved {
        let at = pass.span.start.0 + from - pass.read;
        if at >= last.end().0 - 1e-6 {
            break;
        }
        if at > last.position.0 + 1e-6 {
            let (before, after) = cut(&last, Second(at), mint);
            out.push(before);
            last = after;
        }
        advanced(&mut last, now - by);
        by = now;
    }
    out.push(last);
    out
}

/// The region `pass` of `recorded` is, over one latency.
fn region(recorded: &Recorded, pass: &Pass, id: NodeId) -> Region {
    let length = pass.span.end - pass.span.start;
    let window = Window {
        source: SourceRef {
            source: recorded.source,
            lifetime: Lifetime::Session,
            generation: 0,
            range: None,
        },
        start: pass.read,
        duration: length.0,
    };
    let mut region = Region::new(id, pass.span.start, length, Content::window(window));
    region.name = recorded.name.clone();
    region
}

/// **The tracks as `recorded` leaves them**, one intent, so one undo takes
/// the recording back (its files stay sources of the multitrack).
///
/// # Errors
/// Where nothing was recorded, or on a track that is gone.
pub fn land(multitrack: &Multitrack, recorded: &[Recorded]) -> Result<MultitrackIntent, String> {
    if recorded.iter().all(|r| r.passes.is_empty()) {
        return Err("nothing was recorded".into());
    }
    let mut mint = Mint::new(multitrack);
    let mut tracks = multitrack.tracks.clone();
    for recorded in recorded {
        let Some(last) = playing(&recorded.passes) else {
            continue;
        };
        let track = tracks
            .iter_mut()
            .find(|t| t.id == recorded.track)
            .ok_or_else(|| format!("no track {}", recorded.track.0))?;
        let comp = track
            .active_take_lane()
            .ok_or("the track plays no take lane")?;
        let under: Vec<Region> = comp
            .regions
            .iter()
            .filter(|r| r.position < last.span.end && r.end() > last.span.start)
            .cloned()
            .collect();
        keep_lost(track, &under, &mut mint);
        if recorded.passes.len() > 1 || !under.is_empty() {
            for pass in &recorded.passes {
                let id = mint.next();
                take(track, id, regions(recorded, pass, &mut mint));
            }
        }
        let comp = track.active_take_lane_mut().expect("read above");
        let (mut placed, _) = split_lane(
            &comp.regions,
            last.span.start,
            last.span.end,
            &mut mint,
            false,
        );
        placed.extend(regions(recorded, last, &mut mint));
        ordered(&mut placed);
        comp.regions = placed;
    }
    Ok(MultitrackIntent::SetTracks { tracks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::TakeLane;
    use crate::multitrack::handle;

    fn span(from: f64, to: f64) -> Span {
        Span::new(Second(from), Second(to))
    }

    fn of(passes: &[Pass]) -> Vec<(f64, f64, f64)> {
        let round = |v: f64| (v * 1e6).round() / 1e6;
        passes
            .iter()
            .map(|p| (round(p.span.start.0), round(p.span.end.0), round(p.read)))
            .collect()
    }

    fn one() -> Multitrack {
        let mut multitrack = Multitrack::new();
        multitrack.tracks.push(Track::new(NodeId(1), NodeId(2)));
        multitrack
    }

    fn recorded(source: u64, passes: Vec<Pass>) -> Recorded {
        Recorded {
            track: NodeId(1),
            source: SourceId(source),
            name: Some(format!("take {source}")),
            passes,
            moved: Vec::new(),
        }
    }

    /// **A latency that changed as it was recorded is counted from there on**:
    /// the pass it changed in is cut there, the ones after it read by the new
    /// one, and each second lies where it was played.
    #[test]
    fn a_pass_is_cut_where_its_latency_changed() {
        let mut multitrack = one();
        let passes = passes(&Rolled {
            from: 1.0,
            lasted: 6.0,
            looping: Some(span(1.0, 4.0)),
            latency: 0.25,
            ..Rolled::default()
        });
        let mut one = recorded(9, passes);
        one.moved = vec![(1.25, 0.5), (1.75, 0.125)];
        landed(&mut multitrack, &[one]);
        let track = &multitrack.tracks[0];
        let read = |lane: &TakeLane| -> Vec<(f64, f64, f64)> {
            let regions = lane.regions.iter();
            regions
                .map(|r| {
                    let start = match &r.content {
                        Content::Window { window, .. } => window.start,
                        _ => panic!("a window"),
                    };
                    (r.position.0, r.length.0, start)
                })
                .collect()
        };
        let lanes: Vec<_> = track.take_lanes.iter().map(read).collect();
        let first = vec![(1.0, 1.0, 0.25), (2.0, 0.5, 1.75), (2.5, 1.5, 1.875)];
        let second = vec![(1.0, 3.0, 3.375)];
        assert!(lanes.contains(&first), "{lanes:?}");
        assert_eq!(read(track.active_take_lane().unwrap()), second);
    }

    fn landed(multitrack: &mut Multitrack, recorded: &[Recorded]) {
        let intent = land(multitrack, recorded).unwrap();
        assert!(handle::apply(multitrack, &intent, false).applied);
    }

    #[test]
    fn a_track_that_plays_notes_records_notes() {
        use crate::multitrack::Effect;
        let mut track = Track::new(NodeId(1), NodeId(2));
        let notes = |source: SourceId| source == SourceId(7);
        assert!(!of_notes(&track, notes), "an empty one records a sound");
        let pass = Pass {
            span: span(0.0, 1.0),
            read: 0.0,
        };
        for (source, plays) in [(7, true), (8, false)] {
            let one = region(&recorded(source, vec![pass]), &pass, NodeId(source));
            track.take_lanes[0].regions.push(one);
            assert_eq!(of_notes(&track, notes), plays);
        }
        track.instrument = Some(Effect::new(0, "lead"));
        assert!(of_notes(&track, notes));
    }

    #[test]
    fn a_pass_reads_its_file_from_the_latency_on() {
        let rolled = Rolled {
            from: 2.0,
            lasted: 3.0,
            latency: 0.064,
            ..Rolled::default()
        };
        assert_eq!(of(&passes(&rolled)), [(2.0, 5.0, 0.064)]);
        // a punch is a window further into the same file
        let punched = Rolled {
            within: Some(span(3.0, 4.0)),
            ..rolled
        };
        assert_eq!(of(&passes(&punched)), [(3.0, 4.0, 1.064)]);
        let missed = Rolled {
            within: Some(span(9.0, 10.0)),
            ..rolled
        };
        assert!(passes(&missed).is_empty());
    }

    #[test]
    fn a_loop_leaves_a_pass_for_each_time_round() {
        // from before the loop, two rounds and a half
        let rolled = Rolled {
            from: 1.0,
            lasted: 1.0 + 2.0 + 2.0 + 1.0,
            looping: Some(span(2.0, 4.0)),
            latency: 0.5,
            ..Rolled::default()
        };
        assert_eq!(
            of(&passes(&rolled)),
            [(1.0, 4.0, 0.5), (2.0, 4.0, 3.5), (2.0, 3.0, 5.5)]
        );
        // stopped just past the loop's start: no pass of it
        let stopped = Rolled {
            lasted: 3.05,
            ..rolled
        };
        assert_eq!(passes(&stopped).len(), 1);
        // from past the loop, the transport never goes round
        let past = Rolled {
            from: 5.0,
            ..rolled
        };
        assert_eq!(passes(&past).len(), 1);
    }

    #[test]
    fn a_first_take_lands_on_the_lane_that_plays_and_makes_no_other() {
        let mut multitrack = one();
        let pass = Pass {
            span: span(1.0, 3.0),
            read: 0.064,
        };
        landed(&mut multitrack, &[recorded(7, vec![pass])]);
        let track = &multitrack.tracks[0];
        assert_eq!(track.take_lanes.len(), 1);
        let region = &track.take_lanes[0].regions[0];
        assert_eq!((region.position.0, region.length.0), (1.0, 2.0));
        assert_eq!(region.content.as_window().unwrap().start, 0.064);
    }

    #[test]
    fn what_a_take_covers_is_kept_once_and_every_pass_is_a_lane() {
        let mut multitrack = one();
        let pass = |from: f64, to: f64, read: f64| Pass {
            span: span(from, to),
            read,
        };
        landed(&mut multitrack, &[recorded(7, vec![pass(0.0, 4.0, 0.0)])]);
        landed(&mut multitrack, &[recorded(8, vec![pass(1.0, 2.0, 0.0)])]);
        let of_lane = |m: &Multitrack, lane: usize| -> Vec<(u64, f64, f64)> {
            m.tracks[0].take_lanes[lane]
                .regions
                .iter()
                .map(|r| {
                    let source = r.content.as_window().unwrap().source.source.0;
                    (source, r.position.0, r.end().0)
                })
                .collect()
        };
        // the first take, whole, then the second; the comp plays both
        assert_eq!(multitrack.tracks[0].take_lanes.len(), 3);
        assert_eq!(of_lane(&multitrack, 1), [(7, 0.0, 4.0)]);
        assert_eq!(of_lane(&multitrack, 2), [(8, 1.0, 2.0)]);
        assert_eq!(
            of_lane(&multitrack, 0),
            [(7, 0.0, 1.0), (8, 1.0, 2.0), (7, 2.0, 4.0)]
        );
        // over the second alone: a lane has it already
        landed(&mut multitrack, &[recorded(9, vec![pass(1.0, 2.0, 0.0)])]);
        assert_eq!(multitrack.tracks[0].take_lanes.len(), 4);
        assert_eq!(of_lane(&multitrack, 0)[1], (9, 1.0, 2.0));
        // and over an edge of the first, which its lane shows whole
        landed(&mut multitrack, &[recorded(11, vec![pass(0.5, 1.5, 0.0)])]);
        assert_eq!(multitrack.tracks[0].take_lanes.len(), 5);
        // three passes of a loop: a lane each, the last one playing
        let rounds = vec![
            pass(6.0, 8.0, 0.0),
            pass(6.0, 8.0, 2.0),
            pass(6.0, 8.0, 4.0),
        ];
        landed(&mut multitrack, &[recorded(10, rounds)]);
        assert_eq!(multitrack.tracks[0].take_lanes.len(), 8);
        let last = of_lane(&multitrack, 0);
        assert_eq!(last.last(), Some(&(10, 6.0, 8.0)));
        // the last one stopped early: the one before it plays, and it is kept
        let rounds = vec![pass(6.0, 8.0, 0.0), pass(6.0, 6.5, 2.0)];
        landed(&mut multitrack, &[recorded(12, rounds)]);
        assert_eq!(of_lane(&multitrack, 0).last(), Some(&(12, 6.0, 8.0)));
        assert_eq!(multitrack.tracks[0].take_lanes.len(), 10);
        let ids: Vec<u64> = multitrack.regions().map(|r| r.id.0).collect();
        let unique: std::collections::BTreeSet<u64> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len(), "every region has an id of its own");
    }

    #[test]
    fn a_track_that_names_no_input_records_the_first_ones() {
        let mut track = Track::new(NodeId(1), NodeId(2));
        assert_eq!(inputs_of(&track, 2, 8), [0, 1]);
        assert_eq!(inputs_of(&track, 1, 8), [0], "as wide as it plays");
        assert_eq!(inputs_of(&track, 2, 1), [0]);
        assert_eq!(inputs_of(&track, 2, 0), [0usize; 0]);
        assert_eq!(inputs_missing(&track, 1), [0usize; 0]);
        track.record_inputs = vec![3, 9];
        assert_eq!(inputs_of(&track, 1, 8), [3]);
        assert_eq!(inputs_missing(&track, 8), [9]);
    }
}
