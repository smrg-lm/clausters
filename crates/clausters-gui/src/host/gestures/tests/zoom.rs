//! The zoom's verbs: every view a step closer or farther, in time about the
//! position cursor and down about the middle, frequencies about the band
//! selected, a multitrack by its rows.

use super::*;

fn perform(host: &mut Host, verb: &str) -> Vec<GestureEffect> {
    let ctx = GestureCtx::new(1, 1000, 300);
    Gestures::default().command(host, &ctx, verb)
}

fn roll() -> Host {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"gap":0,"children":[
        {"id":61,"type":"notes","weight":1,"sample_rate":1000,"min":0,"max":127,
         "y_start":0.25,"y_len":0.5,"notes":[0,1000,60,100,0]},
        {"id":62,"type":"notes","weight":1,"sample_rate":1000,"notes":[0,1000,60,100,0]}]}"#,
    );
    for id in [61, 62] {
        host.set_timeline_total(id, 1000);
        host.set_timeline_view(id, Some(200.0), Some(400.0));
    }
    host
}

fn shown(host: &Host) -> (f64, f64) {
    let (nav, _) = host.timeline_nav(61).expect("a group");
    (nav.start, nav.len)
}

#[test]
fn a_zoom_in_time_holds_the_cursor_or_the_middle() {
    let mut host = roll();
    let effects = perform(&mut host, "zoom_time_in");
    assert!(has_emit_tag(&effects, 61, "view"), "{effects:?}");
    let (start, len) = shown(&host);
    assert!(len < 250.0, "{len}");
    assert!((start + len * 0.5 - 400.0).abs() < 1.0, "{start} {len}");
    perform(&mut host, "zoom_time_out");
    let (start, len) = shown(&host);
    assert!((start - 200.0).abs() < 1.0 && (len - 400.0).abs() < 1.0);
    // the position cursor, in view, stays where it stands
    host.set_timeline_cursor(61, 300.0);
    perform(&mut host, "zoom_time_in");
    let (start, len) = shown(&host);
    assert!(((300.0 - start) / len - 0.25).abs() < 0.01, "{start} {len}");
}

#[test]
fn a_zoom_down_a_view_holds_the_middle_of_its_range() {
    let mut host = roll();
    perform(&mut host, "zoom_height_in");
    let y = |host: &Host| {
        host.widget_kind(1, 61)
            .and_then(|k| k.editor())
            .expect("a roll")
            .y_view()
    };
    let (start, len) = y(&host);
    assert!(len < 0.3 && (start + len * 0.5 - 0.5).abs() < 1e-6);
    perform(&mut host, "zoom_height_out");
    let (start, len) = y(&host);
    assert!((start - 0.25).abs() < 1e-6 && (len - 0.5).abs() < 1e-6);
}

/// **Over frequencies a step is about the band selected, else about the low
/// end of a linear axis**, whose middle is ten octaves up.
#[test]
fn a_zoom_down_a_spectrogram_holds_the_band_or_the_low_end() {
    let zoomed = |scale: &str, more: &str| {
        let mut host = host_from(&format!(
            r#"{{"type":"window","margin":0,"gap":0,"children":[
            {{"id":61,"type":"signal","view":"spectrogram","data":[0.0,0.5,-0.5,1.0],
              "fft_size":512,"hop":128,"sample_rate":48000,"weight":1,
              "freq_scale":"{scale}"{more}}}]}}"#
        ));
        host.set_timeline_total(61, 48_000);
        perform(&mut host, "zoom_height_in");
        let editor = host.widget_kind(1, 61).unwrap().editor().unwrap();
        editor.y_view()
    };
    let part = |hz: f64, (start, len): (f64, f64)| (hz / 24_000.0 - start) / len;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} {b}");
    let plain = zoomed("linear", "");
    assert!(plain.1 < 0.6, "{plain:?}");
    near(plain.0, 0.0);
    let band = zoomed(
        "linear",
        r#","sel_len":100,"sel_min":11000,"sel_max":13000"#,
    );
    near(part(12_000.0, band), 0.5);
    // the low end out of view is no place to go to: the middle
    let above = zoomed("linear", r#","y_start":0.5,"y_len":0.4"#);
    near(above.0 + above.1 * 0.5, 0.7);
    let log = zoomed("log", "");
    near(log.0 + log.1 * 0.5, 0.5);
}

/// A multitrack's vertical is its tracks: they grow, and time stays.
#[test]
fn a_zoom_down_a_multitrack_is_its_tracks_heights() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"gap":0,"children":[
        {"id":61,"type":"multitrack","weight":1,
         "tracks":["a","a",60,"","b","b",60,""]}]}"#,
    );
    let content = |host: &Host| {
        let placed = host.layout_window(1, 1000, 300).expect("laid out");
        let p = placed.iter().find(|p| p.widget.id == Some(61)).unwrap();
        let el = p.widget.kind.as_element().unwrap();
        el.stack_seen(p.rect, p.indent, &p.metrics).unwrap().span
    };
    let was = content(&host).content;
    let nav = host.timeline_nav(61).map(|(nav, _)| nav);
    perform(&mut host, "zoom_height_in");
    assert!(content(&host).content > was * 1.3);
    perform(&mut host, "zoom_height_out");
    assert!((content(&host).content - was).abs() < 1.0);
    assert_eq!(host.timeline_nav(61).map(|(nav, _)| nav), nav);
}
