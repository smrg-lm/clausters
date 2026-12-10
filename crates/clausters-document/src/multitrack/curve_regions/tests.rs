//! Curve regions over a track's curve.

use super::*;
use crate::Opaque;
use crate::multitrack::Track;
use crate::multitrack::edit::apply;
use crate::multitrack::nodes::value_at;

fn point(at: f64, value: f64) -> crate::Point<Second> {
    crate::Point {
        at: Second(at),
        value,
        data: Opaque::none(),
    }
}

/// One track with a gain curve rising over [0, 2) and flat at 1 to 8.
fn track() -> Multitrack {
    let mut t = Track::new(NodeId(1), NodeId(2));
    let mut curve = Automation::new(NodeId(5), Opaque(serde_json::json!({"port": "gain"})));
    curve.points = vec![point(0.0, 0.0), point(2.0, 1.0), point(8.0, 1.0)];
    t.automation = vec![curve];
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

fn curve(m: &Multitrack) -> &Automation<Second> {
    &m.tracks[0].automation[0]
}

/// **A region made changes nothing heard**, and a copy writes its points
/// where it lands, independent, the curve outside it unchanged.
#[test]
fn a_copy_of_a_curve_region_is_its_points_where_it_lands() {
    let m = track();
    let span = Span::new(Second(0.0), Second(2.0));
    let made = applied(&m, &make(&m, NodeId(5), span, NodeId(50)).unwrap());
    assert_eq!(
        curve(&made).points,
        curve(&m).points,
        "nothing heard changed"
    );
    let copied = applied(
        &made,
        &copy(&made, NodeId(50), Second(4.0), None, NodeId(51)).unwrap(),
    );
    let c = curve(&copied);
    assert_eq!(c.regions.len(), 2);
    assert!((value_at(&c.points, Second(4.0)) - 0.0).abs() < 1e-9);
    assert!((value_at(&c.points, Second(5.0)) - 0.5).abs() < 1e-9);
    assert!(
        (value_at(&c.points, Second(3.0)) - 1.0).abs() < 1e-9,
        "before it"
    );
    assert!(
        (value_at(&c.points, Second(7.0)) - 1.0).abs() < 1e-9,
        "after it"
    );
    assert_eq!(c.regions[1].link, None, "independent");
}

/// **Two copies, one linked**: an edit of the original's points reaches
/// the linked copy and not the independent one.
#[test]
fn an_edit_reaches_the_linked_copy_only() {
    let m = track();
    let span = Span::new(Second(0.0), Second(2.0));
    let m = applied(&m, &make(&m, NodeId(5), span, NodeId(50)).unwrap());
    let m = applied(
        &m,
        &copy(&m, NodeId(50), Second(4.0), None, NodeId(51)).unwrap(),
    );
    let m = applied(
        &m,
        &copy(&m, NodeId(50), Second(6.0), None, NodeId(52)).unwrap(),
    );
    let m = applied(&m, &link(&m, &[NodeId(50), NodeId(51)]).unwrap());
    // the hand flattens the original's ramp to a half
    let mut points = curve(&m).points.clone();
    for p in points.iter_mut().filter(|p| p.at.0 <= 2.0) {
        p.value = 0.5;
    }
    let m = applied(&m, &linked_points(&m, NodeId(5), &points).unwrap());
    let c = curve(&m);
    assert!(
        (value_at(&c.points, Second(4.5)) - 0.5).abs() < 1e-9,
        "the linked copy"
    );
    assert!(
        (value_at(&c.points, Second(6.0)) - 0.0).abs() < 1e-9,
        "the independent one"
    );
}

/// **Time opened before a region moves it**, and a dissolve keeps the
/// points.
#[test]
fn a_region_moves_with_time_and_dissolves_into_its_curve() {
    let m = track();
    let span = Span::new(Second(2.0), Second(4.0));
    let m = applied(&m, &make(&m, NodeId(5), span, NodeId(50)).unwrap());
    let opened = crate::multitrack::area::insert(
        &m,
        &crate::multitrack::area::Area::range(&m, Span::new(Second(0.0), Second(1.0)), &[]),
        &crate::multitrack::area::Policies::default(),
    )
    .unwrap();
    let m = applied(&m, &opened);
    assert_eq!(curve(&m).regions[0].start, Second(3.0));
    let points = curve(&m).points.clone();
    let m = applied(&m, &dissolve(&m, &[NodeId(50)]).unwrap());
    assert!(curve(&m).regions.is_empty());
    assert_eq!(curve(&m).points, points);
}

/// **The hand's report carries the edit through the link**: a curve
/// report that moves the original's points is read as the linked copy
/// moved with it.
#[test]
fn a_hand_s_report_reaches_the_linked_copy() {
    let m = track();
    let span = Span::new(Second(0.0), Second(2.0));
    let m = applied(&m, &make(&m, NodeId(5), span, NodeId(50)).unwrap());
    let m = applied(
        &m,
        &copy(&m, NodeId(50), Second(4.0), None, NodeId(51)).unwrap(),
    );
    let m = applied(&m, &link(&m, &[NodeId(50), NodeId(51)]).unwrap());
    let mut points = curve(&m).points.clone();
    for p in points.iter_mut().filter(|p| p.at.0 <= 2.0) {
        p.value = 0.5;
    }
    let read = crate::multitrack::picture::read_points(
        &m,
        &[crate::multitrack::picture::Curved {
            name: "5".into(),
            points,
        }],
    );
    let m = applied(&m, &read);
    assert!((value_at(&curve(&m).points, Second(4.5)) - 0.5).abs() < 1e-9);
}
