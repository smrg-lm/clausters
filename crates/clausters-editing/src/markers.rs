//! **The markers on a ruler, as an application states them and reads them
//! back**, written once for every application whose window has a time
//! ruler.
//!
//! A marker is a named instant ([`Marker`]), and the host draws, hits and
//! names the markers of any ruler by one component (`host::markers` in the
//! GUI host). What an application owes it is the two halves of one
//! conversation: the list its document holds, stated on the strip as the
//! flat `time label color` triples the strip takes ([`ruler`]), and the list
//! a hand left on the strip, read back into what changed ([`read`]) -- a
//! marker put down, renamed or taken away -- which the application turns
//! into its own document's edits. The multitrack, the audio editor (its
//! take's markers) and the notes editor (its sequence's) each state their
//! markers on their ruler this way (`clausters_apps::ruler::TimeRuler::mark`)
//! and read them back through this.
//!
//! A holder counts its markers on its own axis -- seconds, or a sequence's
//! beats -- and the strip in samples of its axis: each call is given the
//! [`Axis`] between the two, so the rule is one whatever the unit.

use serde_json::{Value, json};

use clausters_core::timing::tempoclock::{samples_to_secs, secs_to_samples};
use clausters_document::marker::Marker;
use clausters_document::{NodeId, Second};

use crate::intake::{number, text};

/// **Between a holder's time and the ruler's samples**: where an instant of
/// the holder is on the strip, and which instant a sample of the strip is.
pub trait Axis<T> {
    /// The strip's sample at `at`.
    fn frame(&self, at: T) -> f64;
    /// The holder's instant at the strip's sample `frame`.
    fn at(&self, frame: f64) -> T;
}

/// **Seconds on an axis of `rate` samples a second**: a multitrack's
/// markers, and a take's.
#[derive(Debug, Clone, Copy)]
pub struct Seconds(pub f64);

impl Axis<Second> for Seconds {
    fn frame(&self, at: Second) -> f64 {
        secs_to_samples(at.0, self.0) as f64
    }

    fn at(&self, frame: f64) -> Second {
        if self.0 <= 0.0 {
            return Second(0.0);
        }
        Second(samples_to_secs(frame.round_ties_even() as i64, self.0))
    }
}

/// **A sequence's beats on a roll's axis**: through its tempo map, at the
/// axis' rate, a grid line read back settled on its beat.
impl Axis<clausters_document::timebase::Beat> for crate::notes::Axis {
    fn frame(&self, at: clausters_document::timebase::Beat) -> f64 {
        self.units(at.0)
    }

    fn at(&self, frame: f64) -> clausters_document::timebase::Beat {
        clausters_document::timebase::Beat(self.beat(frame.max(0.0)))
    }
}

/// **What a hand did to the markers**, one marker at a time: what the
/// application writes into its document.
#[derive(Debug, Clone, PartialEq)]
pub enum Change<T = Second> {
    /// The marker `marker` is at `at`, called `name` (`None` for no name),
    /// in `color` (`None` for the one its place gives it): one put down,
    /// with a fresh id, or one renamed or recoloured.
    Set {
        marker: NodeId,
        at: T,
        name: Option<String>,
        color: Option<String>,
    },
    /// The marker `marker` is gone.
    Remove { marker: NodeId },
}

/// What a marker is labelled with on the strip: its name, or nothing where
/// it has none (the strip numbers its markers itself).
fn on_strip<T>(marker: &Marker<T>) -> String {
    marker.name.clone().unwrap_or_default()
}

/// What a marker's colour is on the strip: its own, or nothing for the one
/// its place gives it.
fn color_on_strip<T>(marker: &Marker<T>) -> String {
    marker.color.clone().unwrap_or_default()
}

/// The markers in the order of their frames on the strip, with them.
fn sorted<'a, T: Copy>(markers: &'a [Marker<T>], axis: &impl Axis<T>) -> Vec<(f64, &'a Marker<T>)> {
    let mut sorted: Vec<_> = markers.iter().map(|m| (axis.frame(m.at), m)).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    sorted
}

/// **`markers` as the ruler draws them**: flat `time label color` triples,
/// the time in the strip's samples (`axis`), the label the marker's name
/// (empty where it has none) and its colour (empty for the one its place
/// gives it), in the order of their times.
pub fn ruler<T: Copy>(markers: &[Marker<T>], axis: &impl Axis<T>) -> Vec<Value> {
    sorted(markers, axis)
        .iter()
        .flat_map(|(frame, m)| [json!(frame), json!(on_strip(m)), json!(color_on_strip(m))])
        .collect()
}

/// **The ruler's markers as changes**: the `time label color` triples a hand
/// left on the strip, against `markers`, through `axis`. A marker at the
/// sample of one of `markers` is that one, renamed or recoloured if its
/// label or its colour changed; one of `markers` at no sample of the list is
/// removed; one at a sample it has none at is put down, with an id from
/// `fresh` up. One hand's act is one of those, or a marker edited where it
/// stands on the ruler: the one marker gone from its sample and the one new
/// sample are that marker, moved, and it keeps its identity.
pub fn read<T: Copy>(
    markers: &[Marker<T>],
    values: &[Value],
    axis: &impl Axis<T>,
    fresh: u64,
) -> Vec<Change<T>> {
    let told: Vec<(f64, String, String)> = values
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| (number(&c[0]), text(&c[1]), text(&c[2])))
        .collect();
    let same = |a: f64, b: f64| a.round() == b.round();
    let mut changes = Vec::new();
    let mut matched = vec![false; told.len()];
    for (frame, marker) in sorted(markers, axis) {
        let Some(i) = (0..told.len()).find(|i| !matched[*i] && same(told[*i].0, frame)) else {
            changes.push(Change::Remove { marker: marker.id });
            continue;
        };
        matched[i] = true;
        if told[i].1 != on_strip(marker) || told[i].2 != color_on_strip(marker) {
            changes.push(Change::Set {
                marker: marker.id,
                at: marker.at,
                name: Some(told[i].1.clone()).filter(|t| !t.is_empty()),
                color: Some(told[i].2.clone()).filter(|c| !c.is_empty()),
            });
        }
    }
    let unmatched: Vec<usize> = (0..told.len()).filter(|i| !matched[*i]).collect();
    let removed: Vec<usize> = (0..changes.len())
        .filter(|i| matches!(changes[*i], Change::Remove { .. }))
        .collect();
    if let ([i], [r]) = (unmatched.as_slice(), removed.as_slice()) {
        let Change::Remove { marker } = changes[*r] else {
            unreachable!("the index of a removal")
        };
        let (frame, label, color) = &told[*i];
        changes[*r] = Change::Set {
            marker,
            at: axis.at(*frame),
            name: Some(label.clone()).filter(|t| !t.is_empty()),
            color: Some(color.clone()).filter(|c| !c.is_empty()),
        };
        return changes;
    }
    let mut fresh = fresh;
    for (i, (frame, label, color)) in told.iter().enumerate() {
        if matched[i] {
            continue;
        }
        changes.push(Change::Set {
            marker: NodeId(fresh),
            at: axis.at(*frame),
            name: Some(label.clone()).filter(|t| !t.is_empty()),
            color: Some(color.clone()).filter(|c| !c.is_empty()),
        });
        fresh += 1;
    }
    changes
}

/// **The words a history gives a hand's act on the markers**, the
/// multitrack's own (`place a marker`, `remove a marker`); `None` when it
/// changed nothing.
pub fn label<T>(changes: &[Change<T>]) -> Option<&'static str> {
    if changes.iter().any(|c| matches!(c, Change::Remove { .. })) {
        return Some("remove a marker");
    }
    (!changes.is_empty()).then_some("place a marker")
}

/// **`changes` written into `markers`**: what a holder that keeps its
/// markers as a list does with a hand's act (a take; a multitrack and a
/// sequence write theirs through their own intents).
pub fn apply<T>(markers: &mut Vec<Marker<T>>, changes: Vec<Change<T>>) {
    for change in changes {
        match change {
            Change::Set {
                marker,
                at,
                name,
                color,
            } => match markers.iter_mut().find(|m| m.id == marker) {
                Some(held) => {
                    held.at = at;
                    held.name = name;
                    held.color = color;
                }
                None => {
                    let mut placed = Marker::new(marker, at);
                    placed.name = name;
                    placed.color = color;
                    markers.push(placed);
                }
            },
            Change::Remove { marker } => markers.retain(|m| m.id != marker),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn marker(id: u64, at: f64, name: Option<&str>) -> Marker {
        let marker = Marker::new(NodeId(id), Second(at));
        match name {
            Some(name) => marker.named(name),
            None => marker,
        }
    }

    /// **Stated in the order of their times**, in the axis' samples, a
    /// marker with no name labelled with nothing (the strip numbers it), and
    /// each with its colour, nothing for the one its place gives it.
    #[test]
    fn markers_are_stated_in_time_order_with_their_names_and_colours() {
        let mut verse = marker(1, 2.0, Some("verse"));
        verse.color = Some("#ff0000".into());
        let markers = [verse, marker(2, 1.0, None)];
        assert_eq!(
            ruler(&markers, &Seconds(RATE)),
            vec![
                json!(RATE),
                json!(""),
                json!(""),
                json!(2.0 * RATE),
                json!("verse"),
                json!("#ff0000")
            ]
        );
    }

    /// **Read back, each act is one change**: a marker put down takes a
    /// fresh id, one renamed or recoloured keeps its own, one missing is
    /// removed, and the list as it was stated is no change at all.
    #[test]
    fn a_hand_on_the_ruler_reads_as_one_change() {
        let markers = [marker(1, 1.0, Some("intro")), marker(2, 2.0, None)];
        let stated = ruler(&markers, &Seconds(RATE));
        assert!(
            read(&markers, &stated, &Seconds(RATE), 9).is_empty(),
            "as it was"
        );
        let mut added = stated.clone();
        added.extend([json!(3.0 * RATE), json!(""), json!("")]);
        assert_eq!(
            read(&markers, &added, &Seconds(RATE), 9),
            [Change::Set {
                marker: NodeId(9),
                at: Second(3.0),
                name: None,
                color: None,
            }]
        );
        let mut renamed = stated.clone();
        renamed[4] = json!("chorus");
        renamed[5] = json!("#00ff00");
        assert_eq!(
            read(&markers, &renamed, &Seconds(RATE), 9),
            [Change::Set {
                marker: NodeId(2),
                at: Second(2.0),
                name: Some("chorus".into()),
                color: Some("#00ff00".into()),
            }]
        );
        assert_eq!(
            read(&markers, &stated[..3], &Seconds(RATE), 9),
            [Change::Remove { marker: NodeId(2) }]
        );
        // one gone from its sample and one at a new one: that marker, moved
        let mut moved = stated.clone();
        moved[3] = json!(2.5 * RATE);
        moved[4] = json!("bridge");
        assert_eq!(
            read(&markers, &moved, &Seconds(RATE), 9),
            [Change::Set {
                marker: NodeId(2),
                at: Second(2.5),
                name: Some("bridge".into()),
                color: None,
            }]
        );
    }
}
