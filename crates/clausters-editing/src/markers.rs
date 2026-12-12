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
//! into its own document's edits. The multitrack is one such application;
//! any other states its markers on its ruler the same way
//! (`clausters_apps::ruler::TimeRuler::mark`) and reads them back through
//! this.

use serde_json::{Value, json};

use clausters_core::timing::tempoclock::{samples_to_secs, secs_to_samples};
use clausters_document::multitrack::Marker;
use clausters_document::{NodeId, Second};

use crate::intake::{number, text};

/// **What a hand did to the markers**, one marker at a time: what the
/// application writes into its document.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// The marker `marker` is at `at`, called `name` (`None` for no name):
    /// one put down, with a fresh id, or one renamed.
    Set {
        marker: NodeId,
        at: Second,
        name: Option<String>,
    },
    /// The marker `marker` is gone.
    Remove { marker: NodeId },
}

/// What a marker is labelled with on the strip: its name, or its place in
/// the list counted from one where it has none.
fn label(marker: &Marker, n: usize) -> String {
    marker.name.clone().unwrap_or_else(|| (n + 1).to_string())
}

/// The markers in the order of their times.
fn sorted(markers: &[Marker]) -> Vec<&Marker> {
    let mut sorted: Vec<_> = markers.iter().collect();
    sorted.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
    sorted
}

/// **`markers` as the ruler draws them**: flat `time label color` triples,
/// the time in the axis' samples (`rate` a second) and the label the
/// marker's name (its place in the list when it has none), in the order of
/// their times.
pub fn ruler(markers: &[Marker], rate: f64) -> Vec<Value> {
    sorted(markers)
        .iter()
        .enumerate()
        .flat_map(|(n, m)| {
            [
                json!(secs_to_samples(m.at.0, rate) as f64),
                json!(label(m, n)),
                json!(""),
            ]
        })
        .collect()
}

/// **The ruler's markers as changes**: the `time label color` triples a hand
/// left on the strip, against `markers`, on an axis of `rate` samples a
/// second. A marker at the time of one of `markers` is that one, renamed if
/// its label changed; one of `markers` at no time of the list is removed;
/// one at a time it has none is put down, with an id from `fresh` up. One
/// hand's act is one of the three.
pub fn read(markers: &[Marker], values: &[Value], rate: f64, fresh: u64) -> Vec<Change> {
    let secs = |frame: f64| {
        if rate <= 0.0 {
            0.0
        } else {
            samples_to_secs(frame.round_ties_even() as i64, rate)
        }
    };
    let told: Vec<(f64, String)> = values
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| (secs(number(&c[0])), text(&c[1])))
        .collect();
    // the same instant, as the ruler states it and reads it back
    let same = |a: f64, b: f64| secs_to_samples(a, rate) == secs_to_samples(b, rate);
    let mut changes = Vec::new();
    let mut matched = vec![false; told.len()];
    for (n, marker) in sorted(markers).iter().enumerate() {
        let Some(i) = (0..told.len()).find(|i| !matched[*i] && same(told[*i].0, marker.at.0))
        else {
            changes.push(Change::Remove { marker: marker.id });
            continue;
        };
        matched[i] = true;
        if told[i].1 != label(marker, n) {
            changes.push(Change::Set {
                marker: marker.id,
                at: marker.at,
                name: Some(told[i].1.clone()).filter(|t| !t.is_empty()),
            });
        }
    }
    let mut fresh = fresh;
    for (i, (at, label)) in told.iter().enumerate() {
        if matched[i] {
            continue;
        }
        changes.push(Change::Set {
            marker: NodeId(fresh),
            at: Second(*at),
            name: Some(label.clone()).filter(|t| !t.is_empty()),
        });
        fresh += 1;
    }
    changes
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
    /// marker with no name labelled by its place.
    #[test]
    fn markers_are_stated_in_time_order_labelled_by_name_or_place() {
        let markers = [marker(1, 2.0, Some("verse")), marker(2, 1.0, None)];
        assert_eq!(
            ruler(&markers, RATE),
            vec![
                json!(RATE),
                json!("1"),
                json!(""),
                json!(2.0 * RATE),
                json!("verse"),
                json!("")
            ]
        );
    }

    /// **Read back, each act is one change**: a marker put down takes a
    /// fresh id, one renamed keeps its own, one missing is removed, and the
    /// list as it was stated is no change at all.
    #[test]
    fn a_hand_on_the_ruler_reads_as_one_change() {
        let markers = [marker(1, 1.0, Some("intro")), marker(2, 2.0, None)];
        let stated = ruler(&markers, RATE);
        assert!(read(&markers, &stated, RATE, 9).is_empty(), "as it was");
        let mut added = stated.clone();
        added.extend([json!(3.0 * RATE), json!("3"), json!("")]);
        assert_eq!(
            read(&markers, &added, RATE, 9),
            [Change::Set {
                marker: NodeId(9),
                at: Second(3.0),
                name: Some("3".into())
            }]
        );
        let mut renamed = stated.clone();
        renamed[4] = json!("chorus");
        assert_eq!(
            read(&markers, &renamed, RATE, 9),
            [Change::Set {
                marker: NodeId(2),
                at: Second(2.0),
                name: Some("chorus".into())
            }]
        );
        assert_eq!(
            read(&markers, &stated[..3], RATE, 9),
            [Change::Remove { marker: NodeId(2) }]
        );
    }
}
