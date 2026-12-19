use super::*;
use crate::events::{Event, EventsIntent};
use crate::points::{Point, PointsIntent};
use crate::samples::SamplesIntent;

#[test]
fn every_domain_the_crate_speaks_answers_its_own_sentence() {
    let tree = crate::log::payload(&crate::Intent::Place {
        node: crate::NodeId(7),
        offset: 1.0,
        dur: None,
    });
    assert_eq!(coalesce_key(TREE, &tree).as_deref(), Some("place:7"));

    let curve = crate::points::payload(&PointsIntent::SetPoints {
        points: vec![Point {
            at: 0.0,
            value: 1.0,
            data: Opaque::default(),
        }],
    });
    assert_eq!(coalesce_key(POINTS, &curve).as_deref(), Some("points"));

    let span = crate::samples::payload(&SamplesIntent::Write {
        channel: 1,
        start: 40,
        values: vec![0.5, 0.5],
    });
    assert_eq!(
        coalesce_key(SAMPLES, &span).as_deref(),
        Some("samples:1:40:2")
    );

    let roll = crate::events::payload(&EventsIntent::SetEvents {
        events: vec![Event::new(0.0, serde_json::Value::Null)],
    });
    assert_eq!(coalesce_key(EVENTS, &roll).as_deref(), Some("events"));
}

#[test]
fn a_domain_the_crate_does_not_speak_answers_nothing() {
    // Which is also what catches a misspelled domain name: `register` takes any
    // string, so a typo would otherwise mint a structure in a vocabulary nobody
    // reads and go on working until an undo did the wrong thing.
    assert!(!known("smaples"));
    assert!(coalesce_key("smaples", &crate::Opaque::none()).is_none());
}

#[test]
fn a_payload_in_another_vocabulary_answers_nothing() {
    let curve = crate::points::payload(&PointsIntent::SetPoints { points: Vec::new() });
    assert!(
        coalesce_key(SAMPLES, &curve).is_none(),
        "a curve's edit is not a span, whatever the caller says the domain is"
    );
}

#[test]
fn the_table_lists_each_domain_once() {
    let mut seen = DOMAINS.to_vec();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), DOMAINS.len());
}

mod editing_a_structure_the_crate_can_hold {
    use super::*;
    use crate::points::{Point, PointsIntent};

    fn points(pairs: &[(f64, f64)]) -> Opaque {
        Opaque(
            serde_json::to_value(
                pairs
                    .iter()
                    .map(|(at, value)| Point {
                        at: *at,
                        value: *value,
                        data: Opaque::default(),
                    })
                    .collect::<Vec<_>>(),
            )
            .expect("points serialize"),
        )
    }

    fn set(pairs: &[(f64, f64)]) -> Opaque {
        Opaque(
            serde_json::to_value(PointsIntent::SetPoints {
                points: pairs
                    .iter()
                    .map(|(at, value)| Point {
                        at: *at,
                        value: *value,
                        data: Opaque::default(),
                    })
                    .collect(),
            })
            .expect("intent serializes"),
        )
    }

    #[test]
    fn answers_the_new_state_and_the_payload_that_puts_it_back() {
        let before = points(&[(0.0, 1.0), (1.0, 0.0)]);
        let edited = edit(POINTS, &before, &set(&[(0.0, 0.5)])).expect("a curve is held here");
        assert!(edited.applied);
        assert_eq!(edited.state, points(&[(0.0, 0.5)]));
        // The inverse is read *before* the edit lands, which is the whole reason
        // one call answers both: it states the curve as it stood.
        assert_eq!(edited.current, Some(set(&[(0.0, 1.0), (1.0, 0.0)])));
    }

    #[test]
    fn a_resend_moves_nothing_and_is_still_answered() {
        let before = points(&[(0.0, 1.0)]);
        let edited = edit(POINTS, &before, &set(&[(0.0, 1.0)])).expect("a curve is held here");
        assert!(!edited.applied, "a resend is not an edit");
        assert_eq!(edited.state, before, "and it leaves the state where it was");
        assert!(
            edited.reason.is_none(),
            "refused for nothing: it simply did not move"
        );
    }

    #[test]
    fn a_sequence_of_events_is_held_the_same_way() {
        // A bare list still reads, which is how a timeline's events were
        // handed over before a sequence held anything beside them.
        let before = Opaque(serde_json::json!([{"at": 0.0}]));
        let payload = Opaque(serde_json::json!({
            "intent": "setevents",
            "events": [{"at": 0.0}, {"at": 2.0}],
        }));
        let edited = edit(EVENTS, &before, &payload).expect("a sequence is held here");
        assert!(edited.applied);
        assert_eq!(
            edited.state,
            Opaque(serde_json::json!({
                "events": [{"id": 1, "at": 0.0}, {"id": 2, "at": 2.0}],
                "next_id": 2,
            }))
        );
        assert_eq!(
            edited.current,
            Some(Opaque(serde_json::json!({
                "intent": "restore",
                "sequence": {"events": [{"id": 1, "at": 0.0}], "next_id": 1},
            })))
        );
    }

    #[test]
    fn the_domains_whose_state_is_not_a_value_are_not_held_here() {
        // Not an omission, and the two reasons differ: a tree's edit needs a
        // version and a grid, and a span of samples is a borrowed view whose
        // frames are in a buffer somewhere else.
        let anything = Opaque(serde_json::json!([]));
        let payload = set(&[(0.0, 0.0)]);
        assert!(edit(TREE, &anything, &payload).is_none());
        assert!(edit(SAMPLES, &anything, &payload).is_none());
        assert!(edit("smaples", &anything, &payload).is_none());
    }

    #[test]
    fn a_state_that_is_not_this_vocabulary_is_declined_rather_than_guessed() {
        let not_points = Opaque(serde_json::json!({"curve": "later"}));
        assert!(edit(POINTS, &not_points, &set(&[(0.0, 0.0)])).is_none());
    }
}

fn curve(values: &[f64]) -> Opaque {
    Opaque(
        serde_json::to_value(Points::new(
            values
                .iter()
                .enumerate()
                .map(|(i, v)| Point {
                    at: i as f64,
                    value: *v,
                    data: Opaque::default(),
                })
                .collect(),
        ))
        .unwrap(),
    )
}

fn set(values: &[f64]) -> Opaque {
    let Opaque(points) = curve(values);
    crate::points::payload(&PointsIntent::SetPoints {
        points: serde_json::from_value::<Points>(points).unwrap().0,
    })
}

#[test]
fn a_gesture_lands_whole_and_its_pairs_put_it_back_in_reverse() {
    let start = curve(&[0.0]);
    let gesture = edit_all(POINTS, &start, &[set(&[0.5]), set(&[0.5]), set(&[1.0])]).unwrap();
    assert!(gesture.applied);
    assert_eq!(gesture.state, curve(&[1.0]));
    assert_eq!(
        gesture.pairs.len(),
        2,
        "the resend in the middle is no edit"
    );

    let mut back = gesture.state.clone();
    for pair in gesture.pairs.iter().rev() {
        back = edit(POINTS, &back, pair.backward.as_ref().unwrap())
            .unwrap()
            .state;
    }
    assert_eq!(back, start);
}

#[test]
fn a_gesture_with_one_refused_edit_lands_not_at_all() {
    let start = curve(&[0.0]);
    let foreign = Opaque(serde_json::json!({"intent": "place", "node": 1, "offset": 0.0}));
    let gesture = edit_all(POINTS, &start, &[set(&[0.5]), foreign]).unwrap();
    assert!(!gesture.applied);
    assert!(gesture.reason.is_some(), "and it says why");
    assert_eq!(gesture.state, start, "the first edit is not left standing");
    assert!(gesture.pairs.is_empty());
}

#[test]
fn a_gesture_of_resends_changes_nothing_and_is_not_refused() {
    let start = curve(&[0.0]);
    let gesture = edit_all(POINTS, &start, &[set(&[0.0])]).unwrap();
    assert!(!gesture.applied);
    assert_eq!(gesture.reason, None);
    assert_eq!(gesture.state, start);
}

#[test]
fn a_gesture_in_a_vocabulary_held_elsewhere_has_no_answer() {
    assert!(edit_all(TREE, &curve(&[0.0]), &[]).is_none());
    assert!(edit_all("nonsense", &curve(&[0.0]), &[]).is_none());
}

/// **What landed is said only where it is not what was asked**, however the
/// client's language writes a whole number.
#[test]
fn an_edit_that_landed_as_asked_names_nothing_more() {
    let state = Opaque(serde_json::json!({"version": 1, "master": {"level": 1.0}}));
    for value in [serde_json::json!(2), serde_json::json!(2.0)] {
        let payload = Opaque(serde_json::json!({
            "intent": "setparameters", "values": {"master/gain": value}
        }));
        let edited = edit(MULTITRACK, &state, &payload).expect("a multitrack");
        assert!(edited.applied, "{:?}", edited.reason);
        assert_eq!(edited.effective, None);
    }
}

/// **A gesture on a multitrack in hand is the gesture on its state**: what
/// lands, what puts it back and what is refused, and a refusal part of the
/// way leaves it as it was.
#[test]
fn a_gesture_in_hand_is_the_one_on_its_state() {
    let state = Opaque(serde_json::json!({"version": 1, "tracks": [
        {"id": 10, "take_lanes": [{"id": 11}]}]}));
    let set = |name: &str, value: f64| {
        Opaque(serde_json::json!({"intent": "setparameters", "values": {name: value}}))
    };
    for payloads in [
        vec![set("track/10/gain", 0.5)],
        vec![set("track/10/gain", 0.5), set("track/10/pan", 0.25)],
        vec![set("track/10/gain", 0.5), set("track/99/pan", 0.25)],
        vec![set("track/10/gain", 1.0)],
    ] {
        let mut held: Multitrack = serde_json::from_value(state.0.clone()).unwrap();
        let landing = land_multitrack(&mut held, &payloads);
        let gesture = edit_all(MULTITRACK, &state, &payloads).unwrap();
        assert_eq!(
            (landing.applied, &landing.reason, &landing.pairs),
            (gesture.applied, &gesture.reason, &gesture.pairs)
        );
        let there: Multitrack = serde_json::from_value(gesture.state.0).unwrap();
        assert_eq!(held, there);
    }
}
