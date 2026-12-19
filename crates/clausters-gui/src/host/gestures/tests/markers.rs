//! A marker, put down and edited on its card.

use super::*;

/// The marker card open on widget `id` of window 1: its text, its time and
/// whether the keys go to the time.
fn card_of(host: &Host, id: i32) -> Option<(String, String, bool)> {
    let naming = host
        .window_def(1)?
        .find(id)?
        .kind
        .editor()?
        .naming
        .as_ref()?;
    Some((
        naming.field.value().to_string(),
        naming.time.value().to_string(),
        naming.focus == 1,
    ))
}

/// **A marker is told at once, and edited on its card.** A Ctrl+click on
/// the ruler puts one down with no text, which the ruler numbers, and the
/// markers are reported then. A double click on a marker opens its card
/// over its tag: its text selected whole, so the first key replaces it,
/// Tab to its time in seconds, and Enter gives both, reported as the one
/// list a Ctrl+click reports. Escape leaves it as it was, unreported.
#[test]
fn a_marker_is_put_down_told_and_edited_on_its_card() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,"markers":[]},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let mut ctrl = GestureCtx::new(1, 800, 400);
    ctrl.ctrl = true;
    let strip = placed_rect(&host, &ctrl, 60);
    // in the markers' lane, along the top of a strip over its content
    let at = (f64::from(strip.x + strip.w * 0.4), f64::from(strip.y + 3.0));
    let mut effects = g.press(&mut host, &ctrl, at.0, at.1);
    effects.extend(g.release(&mut host, &ctrl, at.0, at.1));
    assert_eq!(markers_of(&host, 60), vec![String::new()], "with no text");
    assert!(has_emit_tag(&effects, 60, "markers"), "and told at once");
    let type_in = |g: &Gestures, host: &mut Host, text: &str| {
        text.chars()
            .flat_map(|c| key(g, host, &ctx, Key::Char(c)).unwrap())
            .collect::<Vec<_>>()
    };
    let double = |g: &mut Gestures, host: &mut Host, t0: f64| {
        let mut out = Vec::new();
        for now in [t0, t0 + 100.0] {
            let mut clock = GestureCtx::new(1, 800, 400);
            clock.now_ms = now;
            out.extend(g.press(host, &clock, at.0, at.1));
            out.extend(g.release(host, &clock, at.0, at.1));
        }
        out
    };

    let asked = double(&mut g, &mut host, 1000.0);
    assert!(!has_emit_tag(&asked, 60, "markers"), "nothing edited yet");
    let (text, time, on_time) = card_of(&host, 60).expect("its card");
    assert!(text.is_empty() && !on_time);
    let held = time.parse::<f64>().unwrap();
    let typed = type_in(&g, &mut host, "verse");
    assert!(!has_emit_tag(&typed, 60, "markers"));
    key(&g, &mut host, &ctx, Key::Tab);
    assert_eq!(
        card_of(&host, 60).map(|c| c.2),
        Some(true),
        "Tab to its time"
    );
    type_in(&g, &mut host, "0:01.5");
    let given = key(&g, &mut host, &ctx, Key::Enter).unwrap();
    assert!(has_emit_tag(&given, 60, "markers"), "Enter tells the owner");
    assert!(card_of(&host, 60).is_none(), "and closes it");
    let told = emitted(&given, 60)
        .into_iter()
        .find(|a| matches!(a.first(), Some(OscType::String(t)) if t == "markers"))
        .unwrap();
    assert_eq!(told.len(), 4, "{told:?}");
    assert!(
        matches!(told[1], OscType::Double(t) if t == 1.5 * 48000.0),
        "{told:?}"
    );
    assert_eq!(told[2], OscType::String("verse".into()));
    assert!(held > 0.0, "it opened on its time");

    // Escape leaves it as it was, and nobody hears of it
    let editor_time = |host: &Host| {
        host.window_def(1)
            .and_then(|t| t.find(60))
            .and_then(|w| w.kind.editor())
            .map(|e| e.marks()[0].time)
    };
    let before = editor_time(&host);
    crate::host::gestures::in_place::open_marker(&mut host, 1, 60, 0);
    type_in(&g, &mut host, "gone");
    let left = key(&g, &mut host, &ctx, Key::Escape).unwrap();
    assert!(!has_emit_tag(&left, 60, "markers"));
    assert!(card_of(&host, 60).is_none());
    assert_eq!(markers_of(&host, 60), vec!["verse".to_string()]);
    assert_eq!(editor_time(&host), before);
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
             "tracks":["one", "", 120, 1],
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
             "tracks":["one", "", 120, 1],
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

/// **A marker is carried by its tag, and a span by its edges**: a drag
/// from a marker's tag moves it, and a drag from a span's edge moves that
/// edge, each reported once as the ruler's list when the hand lets go;
/// a press that goes no further than the hit slop is a click. A double
/// click on a span opens its card, where its name, its start and its end
/// are typed (Tab from one to the next), reported on Enter.
#[test]
fn markers_and_spans_are_carried_and_a_span_is_edited_on_its_card() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,
             "markers":[12000, "a", ""],
             "spans":[24000, 36000, "intro", ""]},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,48000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let strip = placed_rect(&host, &ctx, 60);
    let mid = (
        f64::from(strip.x + strip.w * 0.6),
        f64::from(strip.y + strip.h * 0.5),
    );
    let found = interact::hit(&host, 1, 800, 400, mid.0, mid.1, &|_, _| 1).unwrap();
    let (_, axis) = interact::time_of(&found.chain).unwrap();
    let x_of = |t: f64| {
        f64::from(axis.body.x) + f64::from(axis.body.w) * (t - axis.nav.start) / axis.nav.len
    };
    let t_of = |x: f64| {
        axis.nav.start + axis.nav.len * (x - f64::from(axis.body.x)) / f64::from(axis.body.w)
    };
    let editor = |host: &Host| {
        host.window_def(1)
            .and_then(|t| t.find(60))
            .and_then(|w| w.kind.editor())
            .cloned()
            .unwrap()
    };
    let m = host.metrics_for(1);
    let split = editor(&host).split_strip(strip, m);
    let lane_y = |lane| {
        let r = split.lane(lane).unwrap();
        f64::from(r.y + r.h * 0.3)
    };
    let marker_y = lane_y(crate::host::ruler::lanes::Lane::Markers);
    let span_y = lane_y(crate::host::ruler::lanes::Lane::Spans);
    let carry = |g: &mut Gestures, host: &mut Host, from: (f64, f64), to: f64| {
        let mut out = g.press(host, &ctx, from.0, from.1);
        for k in 1..=4 {
            let x = from.0 + (to - from.0) * f64::from(k) / 4.0;
            out.extend(g.drag_to(host, &ctx, x, from.1));
        }
        out.extend(g.release(host, &ctx, to, from.1));
        out
    };

    // a marker carried by its tag
    let to = x_of(18000.0);
    let moved = carry(&mut g, &mut host, (x_of(12000.0), marker_y), to);
    assert!(has_emit_tag(&moved, 60, "markers"), "reported on release");
    let at = editor(&host).marks()[0].time;
    assert!((at - t_of(to)).abs() < 1.0, "{at}");

    // a span's end carried, its start where it was
    let to = x_of(42000.0);
    let moved = carry(&mut g, &mut host, (x_of(36000.0), span_y), to);
    assert!(has_emit_tag(&moved, 60, "spans"), "reported on release");
    let span = editor(&host).spans.unwrap()[0].clone();
    assert_eq!(span.start, 24000.0);
    assert!((span.end - t_of(to)).abs() < 1.0, "{}", span.end);

    // a double click on its box opens its card
    let inside = (x_of(30000.0), span_y);
    for now in [5000.0, 5100.0] {
        let mut clock = GestureCtx::new(1, 800, 400);
        clock.now_ms = now;
        g.press(&mut host, &clock, inside.0, inside.1);
        g.release(&mut host, &clock, inside.0, inside.1);
    }
    let naming = editor(&host).naming.expect("its card");
    assert!(naming.span && naming.fields() == 3);
    assert_eq!(naming.field.value(), "intro");
    assert_eq!(naming.time.value(), "0.500");
    for c in "verse".chars() {
        key(&g, &mut host, &ctx, Key::Char(c));
    }
    key(&g, &mut host, &ctx, Key::Tab);
    key(&g, &mut host, &ctx, Key::Tab);
    for c in "1.5".chars() {
        key(&g, &mut host, &ctx, Key::Char(c));
    }
    let given = key(&g, &mut host, &ctx, Key::Enter).unwrap();
    assert!(has_emit_tag(&given, 60, "spans"));
    let span = editor(&host).spans.unwrap()[0].clone();
    assert_eq!(span.label, "verse");
    assert_eq!((span.start, span.end), (24000.0, 72000.0));
}

/// **The ruler's context menu is what it was opened over**, then the
/// owner's lists. Over a marker: its card, its removal and the cursor taken
/// to it; over a span: its card, its time selected and the cursor at its
/// start, then the owner's verbs over a span, reported with that span;
/// anywhere else, a marker added and the cursor placed there. Each pick is
/// the edit the hand's gesture makes, reported the same way.
#[test]
fn the_ruler_s_context_menu_is_its_marker_s_its_span_s_or_its_own() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,
             "markers":[12000, "a", ""],
             "spans":[24000, 36000, "intro", ""],
             "ruler_menu":[{"label":"Samples","verb":"ruler_samples"}],
             "span_menu":[{"label":"Delete the Section","verb":"delete_section"}]},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,48000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let strip = placed_rect(&host, &ctx, 60);
    let found = interact::hit(
        &host,
        1,
        800,
        400,
        400.0,
        f64::from(strip.y + 2.0),
        &|_, _| 1,
    )
    .unwrap();
    let (_, axis) = interact::time_of(&found.chain).unwrap();
    let x_of = |t: f64| {
        f64::from(axis.body.x) + f64::from(axis.body.w) * (t - axis.nav.start) / axis.nav.len
    };
    let editor = |host: &Host| {
        host.window_def(1)
            .and_then(|t| t.find(60))
            .and_then(|w| w.kind.editor())
            .cloned()
            .unwrap()
    };
    let split = editor(&host).split_strip(strip, host.metrics_for(1));
    let lane_y = |lane| {
        let r = split.lane(lane).unwrap();
        f64::from(r.y + r.h * 0.3)
    };
    let marker_y = lane_y(crate::host::ruler::lanes::Lane::Markers);
    let span_y = lane_y(crate::host::ruler::lanes::Lane::Spans);
    let labels = |host: &Host| -> Vec<String> {
        host.popup(1).unwrap().levels[0]
            .entries
            .iter()
            .map(|e| e.label.clone())
            .collect()
    };
    let pick = |g: &mut Gestures, host: &mut Host, row: usize| {
        let rows = host.popup_placed(1, 800, 400).unwrap()[0].rows.clone();
        let r = rows[row];
        let at = (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5));
        let mut out = g.press(host, &ctx, at.0, at.1);
        out.extend(g.release(host, &ctx, at.0, at.1));
        out
    };

    // over a marker
    g.context(&mut host, &ctx, x_of(12000.0), marker_y)
        .expect("a menu");
    assert_eq!(
        labels(&host),
        [
            "Edit Marker...",
            "Remove Marker",
            "Move the Cursor to the Marker",
            "",
            "Samples"
        ]
    );
    let removed = pick(&mut g, &mut host, 1);
    assert!(has_emit_tag(&removed, 60, "markers"), "told as a hand's");
    assert!(markers_of(&host, 60).is_empty());

    // anywhere else: a marker added there
    g.context(&mut host, &ctx, x_of(6000.0), marker_y)
        .expect("a menu");
    assert_eq!(
        labels(&host)[..2],
        ["Add a Marker Here", "Move the Cursor Here"]
    );
    let added = pick(&mut g, &mut host, 0);
    assert!(has_emit_tag(&added, 60, "markers"));
    let at = editor(&host).marks()[0].time;
    assert!((at - 6000.0).abs() < 200.0, "{at}");

    // over a span: its own, the owner's over a span, the ruler's
    g.context(&mut host, &ctx, x_of(30000.0), span_y)
        .expect("a menu");
    assert_eq!(
        labels(&host),
        [
            "Edit Section...",
            "Select the Section",
            "Move the Cursor to Its Start",
            "",
            "Delete the Section",
            "",
            "Samples"
        ]
    );
    let deleted = pick(&mut g, &mut host, 4);
    assert!(
        emitted(&deleted, 1).contains(&vec![
            OscType::String("menu".into()),
            OscType::String("delete_section".into()),
            OscType::String(r#"{"span":0}"#.into()),
        ]),
        "the owner's verb, with the span it was opened over: {deleted:?}"
    );
    g.context(&mut host, &ctx, x_of(30000.0), span_y)
        .expect("a menu");
    let selected = pick(&mut g, &mut host, 1);
    assert!(has_emit_tag(&selected, 60, "selection"), "{selected:?}");
}

/// **The markers stated while one is carried**, and the sections while an edge of
/// one is: what is in the hand is the same one wherever the list has it, and
/// what is let go stands until the owner answers.
#[test]
fn a_ruler_s_lists_stated_under_a_hand_keep_what_it_carries() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","answers":1,"children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,
             "markers":[200,"one","", 600,"two",""]},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let ctx = GestureCtx::new(1, 800, 400);
    let times = |host: &Host| -> Vec<(String, i64)> {
        let editor = host.window_def(1).unwrap().find(60).unwrap().kind.editor();
        let marks = editor.unwrap().marks().iter();
        marks.map(|m| (m.label.clone(), m.time as i64)).collect()
    };
    let strip = placed_rect(&host, &ctx, 60);
    let mid = f64::from(strip.x + strip.w * 0.6);
    let found = interact::hit(&host, 1, 800, 400, mid, f64::from(strip.y + 3.0), &|_, _| 1);
    let (_, axis) = interact::time_of(&found.unwrap().chain).unwrap();
    let x = |t: f64| {
        f64::from(axis.body.x) + f64::from(axis.body.w) * (t - axis.nav.start) / axis.nav.len
    };
    let y = f64::from(strip.y + 3.0);
    let mut g = Gestures::default();
    g.press(&mut host, &ctx, x(600.0) + 2.0, y);
    g.drag_to(&mut host, &ctx, x(700.0), y);
    let carried = times(&host)[1].1;
    assert!((carried - 700).abs() < 10, "{carried}");
    let state = |host: &mut Host, list: serde_json::Value| {
        host.set_props(60, vec![("markers".into(), list)], &mut Vec::new());
    };
    let stated = serde_json::json!([600, "two", "", 900, "new", ""]);
    state(&mut host, stated.clone());
    assert_eq!(times(&host), [("two".into(), carried), ("new".into(), 900)]);
    g.drag_to(&mut host, &ctx, x(800.0), y);
    let carried = times(&host)[0].1;
    assert!((carried - 800).abs() < 10);
    let told = g.release(&mut host, &ctx, x(800.0), y);
    assert!(has_emit_tag(&told, 60, "markers"));
    state(&mut host, stated);
    assert_eq!(times(&host)[0], ("two".into(), carried), "as it was left");
    // and one that is gone is let go of, and says so
    g.press(&mut host, &ctx, x(900.0) + 2.0, y);
    state(&mut host, serde_json::json!([600, "two", ""]));
    let gone = g.drag_to(&mut host, &ctx, x(950.0), y);
    assert!(has_emit_tag(&gone, 60, "refused"), "{gone:?}");
    assert!(!has_emit_tag(
        &g.release(&mut host, &ctx, x(950.0), y),
        60,
        "markers"
    ));
}
