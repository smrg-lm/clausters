//! **A named instant**, on whatever time axis its holder counts in: a
//! multitrack's seconds, a take's seconds from its origin, a sequence's
//! beats. Every document that names instants holds them as [`Marker`]s,
//! and every edit that takes time out of a holder or puts time in moves
//! them by one rule ([`close`], [`open`]).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::NodeId;
use crate::timebase::{Axis, Second};

/// A named point on a time axis, in seconds unless its holder counts in
/// another unit (a sequence's markers are on its beats).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "T: Axis", deserialize = "T: Axis"))]
pub struct Marker<T = Second> {
    /// Its identity, so an intent can move or rename one.
    pub id: NodeId,
    /// What it is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where it sits.
    pub at: T,
    /// The colour it is drawn in, as `#rrggbb`; `None` for the one its
    /// place on the axis gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Fields a newer writer wrote, kept as they were.
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

impl<T> Marker<T> {
    /// A marker at `at`.
    pub fn new(id: NodeId, at: T) -> Self {
        Self {
            id,
            name: None,
            at,
            color: None,
            extra: Map::new(),
        }
    }

    /// Names it.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
}

/// **A marker as a script states it and reads it**: its instant, its name
/// (none for no name) and its colour (`#rrggbb`, none for the one its place
/// gives it). Written as a list of the three; read from the three, or from
/// the instant and the name alone, as a script wrote it before markers had
/// a colour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "SaidWire<T>")]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: Deserialize<'de>"))]
pub struct Said<T>(pub T, pub Option<String>, pub Option<String>);

/// What a [`Said`] is read from: the three, or the first two.
#[derive(Deserialize)]
#[serde(untagged)]
enum SaidWire<T> {
    Three(T, Option<String>, Option<String>),
    Two(T, Option<String>),
}

impl<T> From<SaidWire<T>> for Said<T> {
    fn from(wire: SaidWire<T>) -> Self {
        match wire {
            SaidWire::Three(at, name, color) => Said(at, name, color),
            SaidWire::Two(at, name) => Said(at, name, None),
        }
    }
}

impl<T: Copy> Said<T> {
    /// What a script reads of `marker`.
    pub fn of(marker: &Marker<T>) -> Self {
        Said(marker.at, marker.name.clone(), marker.color.clone())
    }

    /// The marker it states, called `id`: a name or a colour left empty is
    /// none.
    pub fn marker(self, id: NodeId) -> Marker<T> {
        let mut marker = Marker::new(id, self.0);
        marker.name = self.1.filter(|n| !n.is_empty());
        marker.color = self.2.filter(|c| !c.is_empty());
        marker
    }
}

/// **The time from `start` to `end` taken out**: the markers inside it go, one
/// at its very start with them, and those after it move earlier by its
/// length, one at its very end to where it started.
pub fn close<T: Axis>(markers: &mut Vec<Marker<T>>, start: T, end: T) {
    let by = end.number() - start.number();
    markers.retain(|m| m.at < start || m.at >= end);
    for marker in markers.iter_mut().filter(|m| m.at >= end) {
        marker.at = T::at(marker.at.number() - by);
    }
}

/// **`by` of time put in at `at`**: the markers at it and after it move
/// later by that much.
pub fn open<T: Axis>(markers: &mut [Marker<T>], at: T, by: f64) {
    for marker in markers.iter_mut().filter(|m| m.at >= at) {
        marker.at = T::at(marker.at.number() + by);
    }
}

/// **An id no marker of `markers` has**: one past the largest.
pub fn fresh<T>(markers: &[Marker<T>]) -> NodeId {
    NodeId(markers.iter().map(|m| m.id.0).max().map_or(1, |n| n + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(markers: &[Marker]) -> Vec<f64> {
        markers.iter().map(|m| m.at.0).collect()
    }

    /// **Time taken out takes its markers with it, and pulls in the rest;
    /// time put in pushes the rest out.** A marker at the very start of
    /// what is put in moves with it, as a region starting there does.
    #[test]
    fn markers_follow_the_time_that_moves_under_them() {
        let mut markers: Vec<Marker> = [1.0, 2.0, 3.0, 4.0, 5.0]
            .iter()
            .enumerate()
            .map(|(i, s)| Marker::new(NodeId(i as u64 + 1), Second(*s)))
            .collect();
        close(&mut markers, Second(2.0), Second(4.0));
        assert_eq!(at(&markers), [1.0, 2.0, 3.0]);
        open(&mut markers, Second(1.0), 0.5);
        assert_eq!(at(&markers), [1.5, 2.5, 3.5]);
        assert_eq!(fresh(&markers), NodeId(6));
    }
}
