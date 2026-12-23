//! A view that holds more than it shows, down, has the host's bar over it: a
//! drag of its thumb, a press on its track and the wheel over it scroll the
//! tracks of a multitrack, the channels of a take and the pitches of a roll.

use super::*;
use crate::host::chrome;

const CTX: (u32, u32) = (1000, 300);

/// The bar widget `id` shows, when it shows one.
fn bar(host: &Host, id: i32) -> Option<chrome::Shown> {
    let placed = host.layout_window(1, CTX.0, CTX.1).expect("laid out");
    let p = placed.iter().find(|p| p.widget.id == Some(id))?;
    let shown = chrome::bars(&placed, p, host.metrics_for(1));
    assert!(shown.len() <= 1);
    shown.first().copied()
}

/// The middle of the thumb.
fn thumb(shown: &chrome::Shown) -> (f64, f64) {
    let r = shown.bar.thumb;
    (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5))
}

/// `count` tracks of 100 pixels in a window of 300.
fn tracks(count: usize) -> Host {
    let rows = (0..count)
        .map(|i| format!(r#""t{i}","t{i}",100,"""#))
        .collect::<Vec<_>>()
        .join(",");
    host_from(&format!(
        r#"{{"type":"window","margin":0,"gap":0,"children":[
            {{"id":61,"type":"multitrack","weight":1,"tracks":[{rows}]}}]}}"#
    ))
}

/// Six channels of samples, whose rows do not fit.
fn channels(count: usize) -> Host {
    host_from(&format!(
        r#"{{"type":"window","margin":0,"gap":0,"children":[
            {{"id":61,"type":"signal","view":"trace","weight":1,"channels":{count},
              "data":[{}]}}]}}"#,
        vec!["0.5"; count * 8].join(",")
    ))
}

/// **Each view is dragged by its thumb, to the end and back.**
fn dragged(mut host: Host) {
    let ctx = GestureCtx::new(1, CTX.0, CTX.1);
    let mut g = Gestures::default();
    let first = bar(&host, 61).expect("a bar");
    let (x, y) = thumb(&first);
    let room = f64::from(first.bar.track.h);
    g.press(&mut host, &ctx, x, y);
    // the thumb held where it was taken moves nothing
    let held = bar(&host, 61).expect("a bar");
    assert!((held.at - first.at).abs() < 1.0, "{held:?} {first:?}");
    g.drag_to(&mut host, &ctx, x, y + 2.0 * room);
    let end = bar(&host, 61).expect("a bar");
    assert!((end.at - end.bar.span()).abs() < 1.0, "{end:?}");
    g.drag_to(&mut host, &ctx, x, y - 2.0 * room);
    g.release(&mut host, &ctx, x, y - 2.0 * room);
    assert!(bar(&host, 61).expect("a bar").at < 1.0);
    // and the wheel over it goes the way it goes over any list
    g.wheel(&mut host, &ctx, x, y, -1.0);
    assert!(bar(&host, 61).expect("a bar").at > 1.0);
    g.wheel(&mut host, &ctx, x, y, 1.0);
    assert!(bar(&host, 61).expect("a bar").at < 1.0);
}

#[test]
fn the_tracks_a_window_cannot_hold_are_scrolled_by_their_bar() {
    assert_eq!(bar(&tracks(2), 61), None, "they all fit");
    dragged(tracks(8));
}

#[test]
fn the_channels_a_take_cannot_show_are_scrolled_by_their_bar() {
    assert_eq!(bar(&channels(2), 61), None, "they all fit");
    dragged(channels(24));
}

/// A roll's pitches: its vertical window, reported as the keys' gutter
/// reports it.
#[test]
fn the_pitches_out_of_a_rolls_window_are_scrolled_by_its_bar() {
    let roll = |len: f64| {
        host_from(&format!(
            r#"{{"type":"window","margin":0,"gap":0,"children":[
            {{"id":61,"type":"notes","weight":1,"sample_rate":1000,
              "min":0,"max":127,"y_start":0.5,"y_len":{len},
              "notes":[0,1000,60,100,0]}}]}}"#
        ))
    };
    dragged(roll(0.25));
    let mut host = roll(0.25);
    let ctx = GestureCtx::new(1, CTX.0, CTX.1);
    let mut g = Gestures::default();
    let shown = bar(&host, 61).expect("a bar");
    let (x, y) = thumb(&shown);
    g.press(&mut host, &ctx, x, y);
    let effects = g.drag_to(&mut host, &ctx, x, y - 20.0);
    assert!(has_emit_tag(&effects, 61, "view_y"), "{effects:?}");
    let (start, len) = host
        .widget_kind(1, 61)
        .and_then(|k| k.editor())
        .expect("a roll")
        .y_view();
    assert!(start > 0.5 && (len - 0.25).abs() < 1e-9, "{start} {len}");
}
