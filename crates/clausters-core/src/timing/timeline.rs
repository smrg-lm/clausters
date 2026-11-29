//! **A timeline's plan, and the line a pass draws**: the arithmetic both
//! clients' `Timeline` and `PlayheadSync` play by, written once.
//!
//! A client's timeline holds its items (an event, a pattern, a routine, a
//! child timeline: language objects) and the clock that wakes it; what is
//! *arithmetic* about it is here. [`Order`] keeps the items' beats, each
//! under the id its client gave it, in the order a pass meets them: by beat,
//! two at one beat in the order they were added. A pass over one timeline
//! stands at a beat, and whether an item *at* that beat is still to come;
//! [`Order::next_due`] says what it meets next (an onset, or the end of its
//! loop) and when, in seconds of the tree's axis, and [`wrap_origin`] where
//! its beat 0 falls after a wrap. Composing the passes of a tree (a child's
//! sooner onset wins) and rendering an item stay the client's, since they
//! are its objects.
//!
//! [`anchor`], [`tail_position`] and [`pass_end`] are the views' line: where
//! a pass's beat 0 falls on the engine's sample clock, where the line stands
//! while the last item still sounds after the scan ran out, and whether the
//! pass has now ended and where its cursor parks.

use crate::timing::tempomap::TempoMap;

/// One item's place: its beat and the id its client knows it by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub beat: f64,
    pub id: u64,
}

/// What a pass meets next: see [`Order::next_due`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Due {
    /// The items at `beat`, at `secs` on the tree's axis.
    Onset { secs: f64, beat: f64 },
    /// The end of the loop, at `secs`: the pass wraps to its start.
    Wrap { secs: f64 },
}

impl Due {
    /// When it is due, in seconds of the tree's axis.
    pub fn secs(&self) -> f64 {
        match self {
            Due::Onset { secs, .. } | Due::Wrap { secs } => *secs,
        }
    }
}

/// **A timeline's items, kept by beat**: see the module.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Order {
    entries: Vec<Entry>,
}

impl Order {
    pub fn new() -> Self {
        Self::default()
    }

    /// The entries, in the order a pass meets them.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// **The first entry a pass at `beat` has not reached**: the first at or
    /// after it while an item at `beat` is still to come (`inclusive`), the
    /// first after it once those have played.
    pub fn first_unreached(&self, beat: f64, inclusive: bool) -> usize {
        if inclusive {
            self.entries.partition_point(|e| e.beat < beat)
        } else {
            self.entries.partition_point(|e| e.beat <= beat)
        }
    }

    /// The index of the first item at or after `beat` -- where a pass entered
    /// at `beat` finds its next onset.
    pub fn index_at(&self, beat: f64) -> usize {
        self.first_unreached(beat, true)
    }

    /// Insert `id` at `beat`, after every item already there.
    pub fn insert(&mut self, beat: f64, id: u64) {
        let at = self.first_unreached(beat, false);
        self.entries.insert(at, Entry { beat, id });
    }

    /// Take `id` out; whether it was there.
    pub fn remove(&mut self, id: u64) -> bool {
        match self.entries.iter().position(|e| e.id == id) {
            Some(i) => {
                self.entries.remove(i);
                true
            }
            None => false,
        }
    }

    /// Move `id` to `beat`, after every item already there; whether it was
    /// there.
    pub fn move_to(&mut self, id: u64, beat: f64) -> bool {
        let found = self.remove(id);
        if found {
            self.insert(beat, id);
        }
        found
    }

    /// The beat `id` is at.
    pub fn beat_of(&self, id: u64) -> Option<f64> {
        self.entries.iter().find(|e| e.id == id).map(|e| e.beat)
    }

    /// Every item replaced by `entries`, ordered by beat, two at one beat in
    /// the order given.
    pub fn replace(&mut self, mut entries: Vec<Entry>) {
        entries.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.entries = entries;
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// **Every beat snapped to the nearest line of `grid`** (beats), never
    /// below 0 ([`TempoMap::snap_beats`]: halfway goes to the later line); no
    /// grid (`grid` not positive) changes nothing. The order is kept for
    /// items that land on one beat.
    pub fn quantize(&mut self, grid: f64) {
        if grid <= 0.0 {
            return;
        }
        for e in &mut self.entries {
            e.beat = TempoMap::snap_beats(e.beat, grid).max(0.0);
        }
        let entries = std::mem::take(&mut self.entries);
        self.replace(entries);
    }

    /// The entries in the half-open window `[t0, t1)`.
    pub fn range(&self, t0: f64, t1: f64) -> &[Entry] {
        let (i, j) = (self.index_at(t0), self.index_at(t1));
        &self.entries[i..j.max(i)]
    }

    /// The ids exactly at `beat`, in order.
    pub fn at(&self, beat: f64) -> Vec<u64> {
        self.entries
            .iter()
            .filter(|e| e.beat == beat)
            .map(|e| e.id)
            .collect()
    }

    /// **The next onset of a pass at `beat`**: its beat, and the indices of
    /// the entries that sound on it, in order -- `None` once the pass has
    /// met every item.
    pub fn onset(&self, beat: f64, inclusive: bool) -> Option<(f64, std::ops::Range<usize>)> {
        let i = self.first_unreached(beat, inclusive);
        let at = self.entries.get(i)?.beat;
        Some((at, i..self.first_unreached(at, false)))
    }

    /// **What a pass over this timeline meets next**: its next onset, or the
    /// end of its `loop` (`[start, end)` beats) when that comes first or at
    /// the same time, each in seconds of the tree's axis, the timeline's
    /// beat 0 standing at `origin` there and its beats crossing through
    /// `map`. `None` when the pass has met everything and does not loop.
    pub fn next_due(
        &self,
        map: &TempoMap,
        origin: f64,
        beat: f64,
        inclusive: bool,
        looping: Option<(f64, f64)>,
    ) -> Option<Due> {
        let onset = self
            .entries
            .get(self.first_unreached(beat, inclusive))
            .map(|e| Due::Onset {
                secs: origin + map.secs_at(e.beat),
                beat: e.beat,
            });
        match looping {
            Some((_, end)) => {
                let wrap = origin + map.secs_at(end);
                match onset {
                    Some(due) if due.secs() < wrap => Some(due),
                    _ => Some(Due::Wrap { secs: wrap }),
                }
            }
            None => onset,
        }
    }
}

/// **Where a timeline's beat 0 falls after its pass wraps** from the end of
/// its loop back to the start: on by the loop's length in seconds.
pub fn wrap_origin(map: &TempoMap, origin: f64, start: f64, end: f64) -> f64 {
    origin + map.secs_at(end) - map.secs_at(start)
}

/// **The sample-clock value a pass's beat 0 maps to**, so the line starts at
/// `at_samples` (the beat it plays from, in samples) and sweeps on with the
/// engine: the clock `now`, plus the `latency` (seconds) items sound ahead
/// of the time they were played at, less what has already been played.
pub fn anchor(now: f64, latency: f64, sample_rate: f64, at_samples: f64) -> f64 {
    now + latency * sample_rate - at_samples
}

/// **Where the line stands while the last item still sounds**: the beat the
/// scan ran out at (`beat`, reached when the pass's clock read `since`),
/// plus what the clock has advanced since (`clock` is its beat now), never
/// past the `end` of what plays.
pub fn tail_position(since: f64, beat: f64, clock: f64, end: f64) -> f64 {
    (beat + (clock - since)).min(end.max(beat))
}

/// What a pass that has run out of items is: see [`pass_end`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PassEnd {
    /// Its last item still sounds: the line goes on from `beat`, reached
    /// when the clock read `since`.
    Ringing { since: f64, beat: f64 },
    /// It has ended, and its cursor parks at `at`.
    Ended { at: f64 },
}

/// **Whether a pass whose scan ran out has ended**: not while the line is
/// short of the `end` of what plays on a rolling clock (the last item still
/// sounds), and then it parks there. `position` is where the scan stands,
/// `tail` where the ringing began when it already had, `since` the clock's
/// beat when the last item was rendered (for a tail that begins now) and
/// `clock` the clock's beat now.
pub fn pass_end(
    position: f64,
    end: f64,
    rolling: bool,
    tail: Option<(f64, f64)>,
    since: f64,
    clock: f64,
) -> PassEnd {
    if end > position && rolling {
        let (since, beat) = tail.unwrap_or((since, position));
        if tail_position(since, beat, clock, end) < end {
            return PassEnd::Ringing { since, beat };
        }
    }
    PassEnd::Ended { at: end.max(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(beats: &[f64]) -> Order {
        let mut o = Order::new();
        for (i, b) in beats.iter().enumerate() {
            o.insert(*b, i as u64);
        }
        o
    }

    /// By beat, two at one beat in the order they were added; a move goes
    /// after what is already there.
    #[test]
    fn an_order_keeps_items_by_beat_and_by_arrival() {
        let mut o = order(&[2.0, 1.0, 2.0, 0.0]);
        let ids: Vec<u64> = o.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [3, 1, 0, 2]);
        assert!(o.move_to(3, 2.0));
        let ids: Vec<u64> = o.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [1, 0, 2, 3]);
        assert_eq!(o.index_at(2.0), 1);
        assert_eq!(o.first_unreached(2.0, false), 4);
        assert_eq!(o.at(2.0), [0, 2, 3]);
        assert_eq!(o.range(1.0, 2.0).len(), 1);
        assert_eq!(o.onset(1.5, true), Some((2.0, 1..4)));
        assert_eq!(o.onset(2.0, false), None);
        assert!(!o.remove(99));
    }

    #[test]
    fn a_quantize_snaps_halfway_to_the_later_line() {
        let mut o = order(&[0.5, 2.5, -0.4]);
        o.quantize(1.0);
        let beats: Vec<f64> = o.entries().iter().map(|e| e.beat).collect();
        assert_eq!(beats, [0.0, 1.0, 3.0]);
    }

    /// The next onset in seconds through the map; the loop's end when it
    /// comes first or with it.
    #[test]
    fn a_pass_meets_its_next_onset_or_its_loop_end() {
        let map = TempoMap::new(2.0);
        let o = order(&[0.0, 4.0]);
        assert_eq!(
            o.next_due(&map, 10.0, 0.0, false, None),
            Some(Due::Onset {
                secs: 12.0,
                beat: 4.0
            })
        );
        assert_eq!(
            o.next_due(&map, 10.0, 0.0, false, Some((0.0, 4.0))),
            Some(Due::Wrap { secs: 12.0 })
        );
        assert_eq!(o.next_due(&map, 0.0, 4.0, false, None), None);
        assert_eq!(wrap_origin(&map, 10.0, 1.0, 3.0), 11.0);
    }

    #[test]
    fn the_line_rings_on_then_parks() {
        assert_eq!(
            anchor(1000.0, 0.1, 48000.0, 9600.0),
            1000.0 + 4800.0 - 9600.0
        );
        assert_eq!(tail_position(1.0, 3.0, 2.0, 10.0), 4.0);
        assert_eq!(tail_position(1.0, 3.0, 20.0, 10.0), 10.0);
        assert_eq!(
            pass_end(3.0, 5.0, true, None, 1.0, 2.0),
            PassEnd::Ringing {
                since: 1.0,
                beat: 3.0
            }
        );
        assert_eq!(
            pass_end(3.0, 5.0, true, Some((1.0, 3.0)), 0.0, 3.5),
            PassEnd::Ended { at: 5.0 }
        );
        assert_eq!(
            pass_end(3.0, 5.0, false, None, 1.0, 2.0),
            PassEnd::Ended { at: 5.0 }
        );
    }
}
