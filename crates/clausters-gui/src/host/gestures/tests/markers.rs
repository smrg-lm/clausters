//! A marker, named where it is put.

use super::*;

/// **A marker is named before its owner hears of it.** A Ctrl+click on the
/// ruler puts one down numbered, with its number selected in a name typed
/// where its label stands: the keys type over it, as a text field's (its undo,
/// its select all and copy), Enter gives it the name and only then are the
/// markers reported. Escape takes a new one away again, unreported; and a
/// double click on a marker opens its name to rename it.
#[test]
fn a_marker_is_named_where_it_is_put() {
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
    let ctx = GestureCtx::new(1, 800, 400);
    let mut ctrl = GestureCtx::new(1, 800, 400);
    ctrl.ctrl = true;
    let strip = placed_rect(&host, &ctx, 60);
    // in the markers' lane, along the top of a strip over its content
    let at = (f64::from(strip.x + strip.w * 0.4), f64::from(strip.y + 3.0));
    let type_in = |g: &Gestures, host: &mut Host, text: &str| {
        text.chars()
            .flat_map(|c| key(g, host, &ctx, Key::Char(c)).unwrap())
            .collect::<Vec<_>>()
    };

    let mut effects = g.press(&mut host, &ctrl, at.0, at.1);
    effects.extend(g.release(&mut host, &ctrl, at.0, at.1));
    assert_eq!(
        markers_of(&host, 60),
        (vec!["1".to_string()], Some("1".to_string())),
        "put down numbered, its name open"
    );
    assert!(!has_emit_tag(&effects, 60, "markers"), "and not told yet");
    let typed = type_in(&g, &mut host, "/cue");
    assert!(!has_emit_tag(&typed, 60, "markers"));
    assert_eq!(
        markers_of(&host, 60).1.as_deref(),
        Some("/cue"),
        "typed over"
    );
    let given = key(&g, &mut host, &ctx, Key::Enter).unwrap();
    assert!(has_emit_tag(&given, 60, "markers"), "Enter tells the owner");
    assert_eq!(markers_of(&host, 60), (vec!["/cue".to_string()], None));

    // a second one, left: it goes, and nobody heard of it
    let away = (f64::from(strip.x + strip.w * 0.75), at.1);
    g.press(&mut host, &ctrl, away.0, away.1);
    g.release(&mut host, &ctrl, away.0, away.1);
    assert_eq!(markers_of(&host, 60).0.len(), 2);
    let left = key(&g, &mut host, &ctx, Key::Escape).unwrap();
    assert!(!has_emit_tag(&left, 60, "markers"));
    assert_eq!(markers_of(&host, 60), (vec!["/cue".to_string()], None));

    // a double click on the first opens its name, and Enter renames it
    for now in [1000.0, 1100.0] {
        let mut clock = GestureCtx::new(1, 800, 400);
        clock.now_ms = now;
        g.press(&mut host, &clock, at.0, at.1);
        g.release(&mut host, &clock, at.0, at.1);
    }
    assert_eq!(markers_of(&host, 60).1.as_deref(), Some("/cue"));
    // **it is a text field's**: Ctrl+Z takes back what was typed, Ctrl+A
    // and Ctrl+C copy the name, and none of it reaches the view behind
    type_in(&g, &mut host, "/stop");
    let undone = key(&g, &mut host, &ctrl, Key::Char('z')).unwrap();
    assert!(!has_emit_tag(&undone, 60, "markers"));
    assert_eq!(markers_of(&host, 60).1.as_deref(), Some("/cue"), "undone");
    key(&g, &mut host, &ctrl, Key::Char('a'));
    key(&g, &mut host, &ctrl, Key::Char('c'));
    assert_eq!(host.clipboard.text(), "/cue", "copied from the name");
    type_in(&g, &mut host, "/go");
    // a press elsewhere gives the name, as a field loses its edit
    let effects = g.press(&mut host, &ctx, away.0, away.1);
    g.release(&mut host, &ctx, away.0, away.1);
    assert!(has_emit_tag(&effects, 60, "markers"));
    assert_eq!(markers_of(&host, 60), (vec!["/go".to_string()], None));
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
    assert_eq!(markers_of(&host, 60), (vec![], None));
}
