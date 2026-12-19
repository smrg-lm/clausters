use super::*;
use crate::history::Editable;
use crate::intent::{Against, Rules};
use crate::multitrack::edit::{MultitrackEdit, apply, coalesce_key, current};
use crate::multitrack::links::MixLink;
use crate::multitrack::routing::Send;
use crate::multitrack::{Bus, Lock};
use crate::timebase::Second;

fn named(text: &str) -> Parameter {
    text.parse().unwrap_or_else(|e| panic!("{e}"))
}

fn values(of: &[(&str, f64)]) -> MultitrackIntent {
    MultitrackIntent::SetParameters {
        values: of.iter().map(|(p, v)| (named(p), Some(*v))).collect(),
    }
}

/// Two tracks, each with a send and an effect, and a region on the first.
fn multitrack() -> Multitrack {
    let mut out = Multitrack::new();
    for id in [10u64, 20] {
        let mut track = Track::new(NodeId(id), NodeId(id + 1));
        track.sends = vec![Send::new(2, NodeId(90))];
        track.effects = vec![Effect::new(3, "verb")];
        out.tracks.push(track);
    }
    out.buses = vec![Bus::new(NodeId(90), 2)];
    out.master.effects = vec![Effect::new(1, "limit")];
    let mut region = crate::multitrack::Region::new(
        NodeId(7),
        Second(0.0),
        Second(1.0),
        crate::multitrack::Content::Unknown(serde_json::Value::Null),
    );
    region.effects = vec![Effect::new(3, "verb")];
    out.tracks[0].take_lanes[0].regions.push(region);
    out
}

/// The two tracks linked in `mix`.
fn grouped(relative: bool, mix: &[MixLink]) -> Multitrack {
    let mut out = multitrack();
    let mut set = LinkSet::new(NodeId(50), vec![NodeId(10), NodeId(20)]);
    set.mix = mix.to_vec();
    set.relative = relative;
    out.links = vec![set];
    out
}

fn set_on(multitrack: &mut Multitrack, intent: &MultitrackIntent) -> Outcome<MultitrackIntent> {
    apply(multitrack, intent, &Against::unstated(), &Rules::none())
}

/// **A name is read back as it was written**, a control whose own name has a
/// step in it too, and what names nothing is refused with its text.
#[test]
fn a_name_is_read_back_as_it_was_written() {
    for text in [
        "track/10/gain",
        "track/10/send/2/gain",
        "track/10/fx/1/freq",
        "master/pan",
        "master/fx/3/room",
        "region/7/mute",
        "region/7/fx/3/hall/size",
    ] {
        assert_eq!(named(text).to_string(), text);
        let json = serde_json::to_value(named(text)).unwrap();
        assert_eq!(json, serde_json::json!(text));
    }
    assert_eq!(
        named("region/7/fx/3/hall/size"),
        Parameter::effect(ChainOwner::Region(NodeId(7)), 3, "hall/size")
    );
    for text in [
        "",
        "gain",
        "track/gain",
        "track/x/gain",
        "track/10/",
        "bus/3/gain",
    ] {
        assert!(text.parse::<Parameter>().is_err(), "{text:?}");
    }
}

/// **Every parameter is set by its name and put back by the inverse**, the
/// edit one of one field.
#[test]
fn every_parameter_is_set_and_put_back() {
    for (text, to) in [
        ("track/10/gain", 0.5),
        ("track/10/pan", -0.25),
        ("track/10/width", 0.5),
        ("track/10/mute", 1.0),
        ("track/10/send/2/gain", 0.3),
        ("track/10/send/2/pan", 0.3),
        ("track/10/send/2/mute", 1.0),
        ("track/10/fx/3/room", 0.7),
        ("region/7/gain", 2.5),
        ("region/7/pan", 0.5),
        ("region/7/mute", 1.0),
        ("region/7/fx/3/room", 0.7),
        ("master/gain", 0.5),
        ("master/pan", 0.5),
        ("master/fx/1/ceiling", -1.0),
    ] {
        let mut held = multitrack();
        let was = held.clone();
        let intent = values(&[(text, to)]);
        let back = current(&held, &intent).unwrap_or_else(|| panic!("{text}: no inverse"));
        assert!(set_on(&mut held, &intent).applied, "{text}");
        assert_eq!(held.value_of(&named(text)), Some(to), "{text}");
        assert!(held.version > was.version);
        assert!(!set_on(&mut held, &intent).applied, "{text}: absolute");
        assert!(set_on(&mut held, &back).applied, "{text}");
        held.version = was.version;
        assert_eq!(held, was, "{text}");
    }
}

/// **What cannot be set is refused and sets nothing**, the others of the
/// edit included.
#[test]
fn what_a_port_does_not_take_is_refused_whole() {
    for (text, to) in [
        ("track/99/gain", 0.5),
        ("track/10/send/9/gain", 0.5),
        ("track/10/fx/9/room", 0.5),
        ("track/10/freq", 0.5),
        ("region/7/width", 0.5),
        ("master/mute", 1.0),
        ("processes/7/fx/1/room", 0.5),
        ("track/10/gain", -0.5),
        ("track/10/gain", f64::NAN),
        ("track/10/pan", 1.5),
        ("track/10/mute", 0.5),
        ("track/10/fx/3/room", f64::INFINITY),
    ] {
        let mut held = multitrack();
        let was = held.clone();
        let done = set_on(&mut held, &values(&[(text, to), ("track/20/pan", 0.5)]));
        assert!(!done.applied && done.reason.is_some(), "{text} {to}");
        assert_eq!(held, was, "{text} {to}");
    }
    let none = MultitrackIntent::SetParameters {
        values: [(named("track/10/gain"), None)].into(),
    };
    assert!(set_on(&mut multitrack(), &none).reason.is_some());
}

/// A region locked whole takes no value, and its track's own still do.
#[test]
fn a_locked_region_keeps_its_parameters() {
    let mut held = multitrack();
    held.tracks[0].take_lanes[0].regions[0].lock = Lock {
        everything: true,
        ..Lock::default()
    };
    for text in ["region/7/gain", "region/7/fx/3/room"] {
        let done = set_on(&mut held, &values(&[(text, 0.5)]));
        assert!(done.reason.is_some_and(|r| r.contains("locked")), "{text}");
    }
    assert!(set_on(&mut held, &values(&[("track/10/gain", 0.5)])).applied);
}

/// **A linked member's parameter moves the others' in the same edit, and one
/// inverse puts each back**: a member that stopped at the end of its range
/// returns to where it was and not to where the offset says.
#[test]
fn a_link_carries_a_parameter_and_one_undo_puts_back_every_member() {
    let mut held = grouped(true, &MixLink::ALL);
    held.tracks[0].level = 1.0;
    held.tracks[1].level = 0.5;
    held.tracks[1].pan = 0.9;
    let was = held.clone();
    for (text, to, other, lands) in [
        ("track/10/gain", 0.5, "track/20/gain", 0.25),
        ("track/10/pan", 0.5, "track/20/pan", 1.0),
        ("track/10/mute", 1.0, "track/20/mute", 1.0),
        ("track/10/send/2/gain", 0.5, "track/20/send/2/gain", 0.5),
        ("track/10/fx/3/room", 0.7, "track/20/fx/3/room", 0.7),
    ] {
        let payload = serde_json::to_value(values(&[(text, to)])).map(crate::Opaque);
        let mut editing = MultitrackEdit::new(&mut held);
        let payload = payload.unwrap();
        let back = editing.current(&payload).expect("an inverse");
        assert!(editing.apply(&payload).applied);
        assert_eq!(held.value_of(&named(other)), Some(lands), "{other}");
        assert!(MultitrackEdit::new(&mut held).apply(&back).applied);
        held.version = was.version;
        assert_eq!(held, was, "{text}");
    }
    // what the set does not share stays the member's
    let mut faders = grouped(true, &[MixLink::Gain]);
    assert!(set_on(&mut faders, &values(&[("track/10/pan", 0.5)])).applied);
    assert_eq!(faders.tracks[1].pan, 0.0);
}

/// **What landed is what is recorded**: the edit's effective form names the
/// members it carried, so doing it again does that and no more.
#[test]
fn what_landed_names_every_member() {
    let mut held = grouped(true, &[MixLink::Pan]);
    held.tracks[1].pan = 0.9;
    let done = set_on(&mut held, &values(&[("track/10/pan", 0.5)]));
    assert_eq!(
        done.effective,
        values(&[("track/10/pan", 0.5), ("track/20/pan", 1.0)])
    );
}

/// **A drag over linked tracks counts from where it began**: a member that
/// stopped at the end of its range comes back with the hand, one the mover
/// took to silence keeps its ratio, and each step names the same parameters.
#[test]
fn a_gesture_over_linked_tracks_counts_from_where_it_began() {
    let mut mt = grouped(true, &MixLink::ALL);
    mt.tracks[1].level = 0.5;
    mt.tracks[1].pan = 0.9;
    let start = mt.clone();
    for (mover, other, steps) in [
        ("track/10/pan", "track/20/pan", [(0.5, 1.0), (0.05, 0.95)]),
        ("track/10/gain", "track/20/gain", [(0.0, 0.0), (0.5, 0.25)]),
    ] {
        let names = |to: f64| -> Values { [(named(mover), Some(to))].into() };
        let began = held(&mt, &with_links(&mt, &Values::new(), &names(0.1), None)).unwrap();
        let mut key = None;
        for (to, lands) in steps {
            let values = with_links(&mt, &began, &names(to), None);
            let intent = MultitrackIntent::SetParameters { values };
            assert!(set_on(&mut mt, &intent).applied);
            let other = mt.value_of(&named(other)).unwrap();
            assert!((other - lands).abs() < 1e-9, "{mover} {to}: {other}");
            let now = coalesce_key(&intent);
            assert_eq!(*key.get_or_insert(now.clone()), now, "one run");
        }
        mt = start.clone();
    }
}

/// The key is the parameters named: two runs over two faders do not join.
#[test]
fn an_edit_is_keyed_by_the_parameters_it_names() {
    let gain = values(&[("track/10/gain", 0.5)]);
    assert_eq!(coalesce_key(&gain), "setparameters:track/10/gain");
    assert_eq!(
        coalesce_key(&gain),
        coalesce_key(&values(&[("track/10/gain", 0.2)]))
    );
    assert_ne!(
        coalesce_key(&gain),
        coalesce_key(&values(&[("track/20/gain", 0.5)]))
    );
}

/// An older multitrack's level, kept in the track's table, is the value held
/// and is gone once the fader is set.
#[test]
fn a_level_kept_in_the_table_is_the_track_s() {
    let mut held = multitrack();
    held.tracks[0].config = crate::Opaque(serde_json::json!({"level": 0.7}));
    let gain = named("track/10/gain");
    assert_eq!(held.value_of(&gain), Some(0.7));
    assert!(set_on(&mut held, &values(&[("track/10/gain", 1.0)])).applied);
    assert_eq!(held.value_of(&gain), Some(1.0));
}
