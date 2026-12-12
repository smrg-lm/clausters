//! A marker, put down and asked of its owner.

use super::*;

/// **A marker is told at once, and edited by its owner.** A Ctrl+click on
/// the ruler puts one down with no text, which the ruler numbers, and the
/// markers are reported then; a double click on a marker asks its owner to
/// edit it, naming it by its index in the markers, and nothing else.
#[test]
fn a_marker_is_put_down_told_and_asked_for() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9,"markers":[]},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 0, 0, 1.0, 1, 0, 1],
             "clips":["a","one",0,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let mut ctrl = GestureCtx::new(1, 800, 400);
    ctrl.ctrl = true;
    let strip = placed_rect(&host, &ctrl, 60);
    // in the markers' lane, along the top of a strip over its content
    let at = (f64::from(strip.x + strip.w * 0.4), f64::from(strip.y + 3.0));
    let mut effects = g.press(&mut host, &ctrl, at.0, at.1);
    effects.extend(g.release(&mut host, &ctrl, at.0, at.1));
    assert_eq!(markers_of(&host, 60), vec![String::new()], "with no text");
    assert!(has_emit_tag(&effects, 60, "markers"), "and told at once");

    // a double click on it asks for it by its index
    let mut asked = Vec::new();
    for now in [1000.0, 1100.0] {
        let mut clock = GestureCtx::new(1, 800, 400);
        clock.now_ms = now;
        asked.extend(g.press(&mut host, &clock, at.0, at.1));
        asked.extend(g.release(&mut host, &clock, at.0, at.1));
    }
    let edits: Vec<_> = emitted(&asked, 60)
        .into_iter()
        .filter(|args| matches!(args.first(), Some(OscType::String(t)) if t == "marker_edit"))
        .collect();
    assert_eq!(edits.len(), 1, "one ask, {asked:?}");
    assert_eq!(edits[0].get(1), Some(&OscType::Int(0)));
    assert!(!has_emit_tag(&asked, 60, "markers"), "nothing edited here");
}

/// **A marker reads `|name` in a lane of its own**: the strip grows by the
/// lane, a name its tag holds whole has no tab, and one its tag cuts at the
/// next marker shows whole on a tab of its colour as soon as the pointer is
/// on it, over the tag; the ticks' row under a tag is the axis' own.
#[test]
fn a_cut_name_shows_on_a_tab_as_the_pointer_reaches_it() {
    let mut host = host_from(
        r##"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9,
             "markers":[1000, "intro", "", 20000, "the long name of a verse", "",
                        23000, "b", "#ff0000"]},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 0, 0, 1.0, 1, 0, 1],
             "clips":["a","one",0,48000,0,"",-1]}]}"##,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let strip = placed_rect(&host, &ctx, 60);
    let m = host.metrics_for(1);
    assert_eq!(
        strip.h,
        m.ruler_h + crate::host::ruler::lanes::Lane::Markers.height(m),
        "the ticks' row and the markers' lane"
    );
    let mid = (
        f64::from(strip.x + strip.w * 0.6),
        f64::from(strip.y + strip.h * 0.5),
    );
    let found = interact::hit(&host, 1, 800, 400, mid.0, mid.1, &|_, _| 1).unwrap();
    let (_, axis) = interact::time_of(&found.chain).unwrap();
    let x_of = |t: f64| {
        f64::from(axis.body.x) + f64::from(axis.body.w) * (t - axis.nav.start) / axis.nav.len
    };
    let lane_y = f64::from(strip.y + 3.0);
    let tip = |host: &Host| host.popups(1).and_then(|p| p.tip.clone());

    g.hover(&mut host, &ctx, Some((x_of(1000.0), lane_y)));
    assert!(tip(&host).is_none(), "held whole by its tag");
    g.hover(&mut host, &ctx, Some((x_of(20000.0), lane_y)));
    let shown = tip(&host).expect("a cut name, at once");
    assert_eq!(shown.text, "the long name of a verse");
    assert_eq!(shown.fill, Some(crate::host::markers::Hue::Series(1)));
    assert!(
        shown.anchor.x <= x_of(20000.0) as f32
            && x_of(20000.0) as f32 <= shown.anchor.x + shown.anchor.w
    );
    // off every marker, and under the tag in the ticks' row, none
    g.hover(&mut host, &ctx, Some((x_of(10000.0), lane_y)));
    assert!(tip(&host).is_none(), "off every marker");
    let ticks_y = f64::from(strip.y + strip.h - 2.0);
    g.hover(&mut host, &ctx, Some((x_of(20000.0), ticks_y)));
    assert!(tip(&host).is_none(), "the ticks' row");
}

/// **A ruler whose axis states no markers keeps no lane for them, and
/// takes none by hand**: a Ctrl+click on it adds nothing.
#[test]
fn a_ruler_with_no_markers_takes_none() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 0, 0, 1.0, 1, 0, 1],
             "clips":["a","one",0,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let mut ctrl = GestureCtx::new(1, 800, 400);
    ctrl.ctrl = true;
    let strip = placed_rect(&host, &ctrl, 60);
    assert_eq!(strip.h, host.metrics_for(1).ruler_h, "no lane");
    let at = (f64::from(strip.x + strip.w * 0.4), f64::from(strip.y + 3.0));
    let effects = g.press(&mut host, &ctrl, at.0, at.1);
    g.release(&mut host, &ctrl, at.0, at.1);
    assert!(!has_emit_tag(&effects, 60, "markers"));
    assert!(markers_of(&host, 60).is_empty());
}
