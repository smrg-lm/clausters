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

/// **The edge of the window is held where the strip ends, beside a panel**:
/// the divider's slop reaches into the strip, and there the strip is what the
/// press is on. Under the strip the divider is held as it always is.
#[test]
fn an_edge_beside_a_docks_divider_is_the_overviews() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"status":0,"children":[
        {"id":5,"type":"dock","children":[
          {"id":6,"type":"layout","direction":"col","margin":0,"spacing":0,"children":[
            {"id":60,"type":"field","h":36,"axes":{"x":{"overviews":61}}},
            {"id":61,"type":"notes","weight":1,"sample_rate":1000,"autofit":false,
             "notes":[0,1000,60,100,0],"view_start":0,"view_len":1000}]},
          {"id":13,"type":"layout","title":"Files","side":"left","w":140,
           "children":[{"id":23,"type":"label","text":"a"}]}]}]}"#,
    );
    host.set_timeline_total(61, 1000);
    host.set_timeline_view(61, Some(0.0), Some(1000.0));
    let ctx = GestureCtx::new(1, 1000, 300);
    let strip = placed_rect(&host, &ctx, 60);
    let x = f64::from(strip.x) + 1.0;
    let mut g = Gestures::default();
    let y = f64::from(strip.y + strip.h * 0.5);
    g.press(&mut host, &ctx, x, y);
    g.drag_to(&mut host, &ctx, x + 100.0, y);
    g.release(&mut host, &ctx, x + 100.0, y);
    assert_eq!(placed_rect(&host, &ctx, 60), strip, "no panel moved");
    let (start, len) = shown(&host);
    assert!(start > 50.0 && len < 950.0, "{start} {len}");
    let y = f64::from(strip.y + strip.h + 40.0);
    g.press(&mut host, &ctx, x, y);
    g.drag_to(&mut host, &ctx, x + 100.0, y);
    g.release(&mut host, &ctx, x + 100.0, y);
    assert!(placed_rect(&host, &ctx, 60).x > strip.x + 50.0);
}

/// **The strip goes on showing everything after the window is sent again**
/// (a panel shown, a control added): the axis is what the view holds, not the
/// part it was showing.
#[test]
fn a_window_sent_again_keeps_the_whole_axis_on_its_overview() {
    let tree = r#"{"type":"window","margin":0,"children":[
        {"id":60,"type":"field","h":36,"axes":{"x":{"overviews":61}}},
        {"id":61,"type":"notes","weight":1,"sample_rate":1000,"autofit":false,
         "notes":[0,1000,60,100,0]}]}"#;
    let mut host = host_from(tree);
    let total = |host: &Host| {
        let key = host.timeline_key(61).expect("a group");
        host.timelines().state(key).expect("its state").total
    };
    let whole = total(&host);
    assert!(whole >= 1000);
    host.set_timeline_view(61, Some(100.0), Some(200.0));
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(tree.into())],
        }),
        from(),
    );
    assert_eq!(shown(&host), (100.0, 200.0), "the zoom is kept");
    assert_eq!(total(&host), whole);
}

/// **An edge carried past the other stops at the least rectangle**, so the
/// view is never left at a sample nobody chose.
#[test]
fn an_edge_carried_onto_the_other_leaves_a_window_that_is_seen() {
    let (mut host, strip) = opened();
    let y = f64::from(strip.y + strip.h * 0.5);
    let ctx = GestureCtx::new(1, 1000, 300);
    let mut g = Gestures::default();
    g.press(&mut host, &ctx, 600.0, y);
    g.drag_to(&mut host, &ctx, 100.0, y);
    g.release(&mut host, &ctx, 100.0, y);
    let (start, len) = shown(&host);
    assert_eq!(start, 400.0);
    assert!((2.0..50.0).contains(&len), "{len}");
}
