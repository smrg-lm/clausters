//! An overview shows everything on its view's time axis and moves the window
//! on it: the middle scrolls, an edge zooms, a press off it goes there.

use super::*;

/// A take of 1000 frames under its overview, showing 400..600.
const OVER: &str = r#"{"type":"window","margin":0,"gap":0,"children":[
    {"id":62,"type":"field","axes":{"x":{"overviews":61}}},
    {"id":61,"type":"signal","view":"trace","data":[0.0,0.5,-0.5,1.0],"base_bucket":2,
     "weight":1}]}"#;

fn opened() -> (Host, Rect) {
    let mut host = host_from(OVER);
    host.set_timeline_total(61, 1000);
    host.set_timeline_view(61, Some(400.0), Some(200.0));
    let strip = host
        .layout_window(1, 1000, 300)
        .expect("laid out")
        .iter()
        .find(|p| p.widget.id == Some(62))
        .map(|p| p.rect)
        .expect("placed");
    assert_eq!((strip.x, strip.w), (0.0, 1000.0));
    (host, strip)
}

fn shown(host: &Host) -> (f64, f64) {
    let (nav, _) = host.timeline_nav(61).expect("a group");
    (nav.start.round(), nav.len.round())
}

#[test]
fn the_window_of_an_overview_scrolls_and_zooms_its_view() {
    let (mut host, strip) = opened();
    let y = f64::from(strip.y + strip.h * 0.5);
    let ctx = GestureCtx::new(1, 1000, 300);
    let mut g = Gestures::default();
    // the middle scrolls, reported as the view's own
    g.press(&mut host, &ctx, 500.0, y);
    let effects = g.drag_to(&mut host, &ctx, 600.0, y);
    g.release(&mut host, &ctx, 600.0, y);
    assert!(has_emit_tag(&effects, 61, "view"), "{effects:?}");
    assert_eq!(shown(&host), (500.0, 200.0));
    // the right edge zooms, the left one still
    g.press(&mut host, &ctx, 700.0, y);
    g.drag_to(&mut host, &ctx, 900.0, y);
    g.release(&mut host, &ctx, 900.0, y);
    assert_eq!(shown(&host), (500.0, 400.0));
    // a press off it goes there at once, and the end stops it
    g.press(&mut host, &ctx, 100.0, y);
    g.release(&mut host, &ctx, 100.0, y);
    assert_eq!(shown(&host), (0.0, 400.0));
}

#[test]
fn the_wheel_over_an_overview_zooms_about_the_middle_of_the_window() {
    let (mut host, strip) = opened();
    let y = f64::from(strip.y + strip.h * 0.5);
    let ctx = GestureCtx::new(1, 1000, 300);
    let mut g = Gestures::default();
    g.wheel(&mut host, &ctx, 50.0, y, 2.0);
    let (start, len) = shown(&host);
    assert!(len < 200.0);
    assert!((start + len * 0.5 - 500.0).abs() <= 1.0, "{start} {len}");
}
