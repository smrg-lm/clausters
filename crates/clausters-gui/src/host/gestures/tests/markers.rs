//! A marker, put down and edited on its card.

use super::*;
use std::collections::BTreeMap;

/// The card up over window 1: what its fields hold, and its widgets' ids
/// by name.
fn card_of(host: &Host) -> Option<(BTreeMap<String, String>, BTreeMap<String, i32>)> {
    crate::host::ruler_card::card_of(host, 1)
}

/// **What widget `id` of a card says**, as the front delivers it.
fn say(host: &mut Host, id: i32, args: Vec<OscType>) {
    let message = host.event_message(id, 0, args);
    assert!(host.deliver(1, &message), "the card's own");
}

/// Field `name` of the card typed to `text`.
fn type_on(host: &mut Host, ids: &BTreeMap<String, i32>, name: &str, text: &str) {
    say(host, ids[name], vec![OscType::String(text.into())]);
}

/// Time field `name` of the card set to `secs`.
fn time_on(host: &mut Host, ids: &BTreeMap<String, i32>, name: &str, secs: f64) {
    say(host, ids[name], vec![OscType::Double(secs)]);
}

/// The reports the host sent its owner itself, by tag.
fn told(host: &mut Host) -> Vec<Vec<OscType>> {
    host.take_effects()
        .into_iter()
        .filter_map(|e| match e {
            crate::host::HostEffect::Emit { message, .. } => {
                message.args.get(3..).map(<[_]>::to_vec)
            }
            _ => None,
        })
        .collect()
}

/// **A marker is told at once, and edited on its card.** A Ctrl+click on
/// the ruler puts one down with no text, which the ruler numbers, and the
/// markers are reported then. A double click on a marker opens its card, a
/// popover standing where it was clicked, its first field taking the keys:
/// its text, its time in seconds and its color. `OK` gives them, reported
/// as the one list a Ctrl+click reports; a cancel leaves it as it was,
/// unreported.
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
    let (values, ids) = card_of(&host).expect("its card");
    assert_eq!(values["name"], "");
    let held: f64 = values["time"].parse().unwrap();
    assert!(held > 0.0, "it opened on its time");
    // a popover, standing where it was asked for, the keys on its name
    let dialog = host.dialog(1).expect("up");
    let card = dialog.id.unwrap();
    assert!(matches!(
        &dialog.kind,
        WidgetKind::Panel { group, .. } if group.popover
            && group.anchor == Some((at.0 as f32, at.1 as f32))
    ));
    let placed = placed_rect(&host, &ctx, card);
    assert_eq!(
        (placed.x, placed.y),
        ((at.0 as f32).round(), (at.1 as f32).round())
    );
    assert_eq!(host.focused(), Some((1, ids["marker:name"])));
    let _ = host.take_effects();

    type_on(&mut host, &ids, "marker:name", "verse");
    time_on(&mut host, &ids, "marker:time", 1.5);
    assert!(told(&mut host).is_empty(), "nothing told while it is typed");
    say(
        &mut host,
        ids["marker:ok"],
        vec![OscType::String("click".into())],
    );
    assert!(
        host.dialog(1).is_none() && card_of(&host).is_none(),
        "OK closes it"
    );
    let reports = told(&mut host);
    let report = reports
        .iter()
        .find(|a| matches!(a.first(), Some(OscType::String(t)) if t == "markers"))
        .expect("the owner is told");
    assert_eq!(report.len(), 4, "{report:?}");
    assert!(
        matches!(report[1], OscType::Double(t) if t == 1.5 * 48000.0),
        "{report:?}"
    );
    assert_eq!(report[2], OscType::String("verse".into()));

    // a cancel leaves it as it was, and nobody hears of it
    let editor_time = |host: &Host| {
        host.window_def(1)
            .and_then(|t| t.find(60))
            .and_then(|w| w.kind.editor())
            .map(|e| e.marks()[0].time)
    };
    let before = editor_time(&host);
    host.open_ruler_card(1, 60, false, 0);
    let (_, ids) = card_of(&host).expect("open again");
    type_on(&mut host, &ids, "marker:name", "gone");
    say(
        &mut host,
        ids["marker"],
        vec![OscType::String("cancel".into())],
    );
    assert!(card_of(&host).is_none() && host.dialog(1).is_none());
    assert!(told(&mut host).is_empty());
    assert_eq!(markers_of(&host, 60), vec!["verse".to_string()]);
    assert_eq!(editor_time(&host), before);

    // a color chosen by its index, the time left as it was kept exactly
    host.open_ruler_card(1, 60, false, 0);
    let (_, ids) = card_of(&host).expect("open again");
    say(&mut host, ids["marker:color"], vec![OscType::Int(1)]);
    say(
        &mut host,
        ids["marker:ok"],
        vec![OscType::String("click".into())],
    );
    let marker = host
        .window_def(1)
        .and_then(|t| t.find(60))
        .and_then(|w| w.kind.editor())
        .map(|e| e.marks()[0].clone())
        .unwrap();
    assert_eq!(marker.color.as_deref(), Some("#e5484d"));
    assert_eq!(Some(marker.time), before);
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
/// click on a span opens its card, a popover where its name, its start and
/// its end are typed, reported on `OK`; a start not changed is kept
/// exactly.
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
    let (values, ids) = card_of(&host).expect("its card");
    assert_eq!(
        (values["name"].as_str(), values["start"].as_str()),
        ("intro", "0.5")
    );
    let _ = host.take_effects();
    type_on(&mut host, &ids, "section:name", "verse");
    time_on(&mut host, &ids, "section:end", 1.5);
    say(
        &mut host,
        ids["section:ok"],
        vec![OscType::String("click".into())],
    );
    assert!(
        told(&mut host)
            .iter()
            .any(|a| matches!(a.first(), Some(OscType::String(t)) if t == "spans"))
    );
    let span = editor(&host).spans.unwrap()[0].clone();
    assert_eq!(span.label, "verse");
    assert_eq!((span.start, span.end), (24000.0, 72000.0));
}

/// **The punch is moved by its ends**, on the row of the ticks: a drag from
/// one moves it alone and is reported once, as the punch, when the hand lets
/// go; the pointer over it says so, and a press beside it is the ruler's own.
/// Stated empty, there is none to take.
#[test]
fn the_punch_is_moved_by_its_ends() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,
             "markers":[], "spans":[], "punch":[12000, 24000]},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,48000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let strip = placed_rect(&host, &ctx, 60);
    let editor = |host: &Host| {
        let widget = host.window_def(1).and_then(|t| t.find(60)).unwrap();
        widget.kind.editor().cloned().unwrap()
    };
    let ticks = editor(&host).split_strip(strip, host.metrics_for(1)).ticks;
    let y = f64::from(ticks.y + ticks.h * 0.5);
    let found =
        interact::hit(&host, 1, 800, 400, f64::from(strip.x + 400.0), y, &|_, _| 1).unwrap();
    let (_, axis) = interact::time_of(&found.chain).unwrap();
    let x_of = |t: f64| {
        f64::from(axis.body.x) + f64::from(axis.body.w) * (t - axis.nav.start) / axis.nav.len
    };
    assert_eq!(
        g.pointer_at(&mut host, &ctx, x_of(24000.0), y),
        crate::host::pointer::Pointer::ColResize
    );
    assert_ne!(
        g.pointer_at(&mut host, &ctx, x_of(18000.0), y),
        crate::host::pointer::Pointer::ColResize
    );
    let carry = |g: &mut Gestures, host: &mut Host, from: f64, to: f64| {
        let mut out = g.press(host, &ctx, x_of(from), y);
        out.extend(g.drag_to(host, &ctx, x_of((from + to) / 2.0), y));
        out.extend(g.drag_to(host, &ctx, x_of(to), y));
        out.extend(g.release(host, &ctx, x_of(to), y));
        out
    };
    let moved = carry(&mut g, &mut host, 24000.0, 36000.0);
    assert!(has_emit_tag(&moved, 60, "punch"), "reported on release");
    let punch = editor(&host).punch[0].clone();
    assert_eq!(punch.start, 12000.0, "the other end stays");
    assert!((punch.end - 36000.0).abs() < 100.0, "{}", punch.end);

    // an end stops at the other one
    let moved = carry(&mut g, &mut host, 12000.0, 40000.0);
    assert!(has_emit_tag(&moved, 60, "punch"));
    let punch = editor(&host).punch[0].clone();
    assert_eq!(punch.start, punch.end - 1.0);

    // taken away by its owner
    let taken = host
        .window_def_mut(1)
        .and_then(|t| t.find_mut(60))
        .and_then(|w| w.kind.editor_mut())
        .unwrap()
        .apply("punch", &serde_json::json!("[]"));
    assert!(taken);
    assert!(editor(&host).punch.is_empty());
    let pressed = carry(&mut g, &mut host, 36000.0, 38000.0);
    assert!(!has_emit_tag(&pressed, 60, "punch"));
}

/// **The ruler's context menu is what it was opened over**, then the
/// owner's lists. Over a marker: its card (standing where the menu was
/// opened), its removal and the cursor taken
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
    // its card stands where the menu was opened, not on the row picked
    let opened_at = (x_of(12000.0), marker_y);
    pick(&mut g, &mut host, 0);
    let dialog = host.dialog(1).expect("its card");
    assert!(matches!(
        &dialog.kind,
        WidgetKind::Panel { group, .. }
            if group.anchor == Some((opened_at.0 as f32, opened_at.1 as f32))
    ));
    let (_, ids) = card_of(&host).expect("up");
    say(
        &mut host,
        ids["marker"],
        vec![OscType::String("cancel".into())],
    );
    assert!(host.dialog(1).is_none());
    g.context(&mut host, &ctx, opened_at.0, opened_at.1)
        .expect("a menu");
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

/// A live `/gui_set` of one number.
fn set_number(host: &mut Host, id: i32, key: &str, value: f64) {
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::GUI_SET.into(),
            args: vec![
                OscType::Int(id),
                OscType::String(key.into()),
                OscType::Double(value),
            ],
        }),
        from(),
    );
}

/// What time field `id` of window `def` shows.
fn written(host: &Host, def: i32, id: i32) -> String {
    let widget = host.window_def(def).and_then(|t| t.find(id));
    let element = widget.and_then(|w| w.kind.as_element());
    match element.and_then(|el| el.held()) {
        Some((_, crate::host::widget::Held::Written(text))) => text.to_string(),
        other => panic!("no time: {other:?}"),
    }
}

/// **A time field counts as the ruler it names does**, in the ruler's window
/// or another: as it is defined, and as the ruler's unit, its tempo or its
/// bars move. One that names no widget is in clock time, and one whose value
/// is set later is written in the unit too.
#[test]
fn a_time_field_follows_the_ruler_it_names() {
    let mut host = host_from(
        r#"{"type":"window","children":[
            {"id":60,"type":"field","sample_rate":48000,"ruler":"beats",
             "tempo":2.0,"quant":4.0},
            {"id":61,"type":"number","ruler":60,"max":600,"value":4.25},
            {"id":62,"type":"number","ruler":99,"max":600,"value":4.25}]}"#,
    );
    define_as(
        &mut host,
        2,
        r#"{"type":"window","children":[
            {"id":71,"type":"number","ruler":60,"start":2.0,"value":3.0}]}"#,
    );
    assert_eq!(written(&host, 1, 61), "3:1.500");
    assert_eq!(written(&host, 1, 62), "0:04.250");
    assert_eq!(written(&host, 2, 71), "1:2.000", "a length, from zero");
    set_prop(&mut host, 60, "ruler", "samples");
    assert_eq!(written(&host, 1, 61), "204000");
    assert_eq!(written(&host, 2, 71), "144000");
    set_prop(&mut host, 60, "ruler", "beats");
    set_number(&mut host, 60, "quant", 3.0);
    assert_eq!(written(&host, 1, 61), "3:3.500");
    set_number(&mut host, 61, "value", 0.5);
    assert_eq!(written(&host, 1, 61), "1:2.000");
    set_number(&mut host, 62, "ruler", 60.0);
    assert_eq!(written(&host, 1, 62), "3:3.500");
}

/// **A marker is put on a bar from its card, by the keyboard**: the field is
/// reached with Tab, the whole time is typed in the ruler's unit, and Enter
/// answers the card.
#[test]
fn a_cards_time_is_typed_in_the_rulers_unit() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":60,"type":"field","sample_rate":48000,"ruler":"beats",
             "tempo":2.0,"quant":4.0,"markers":[24000,"a",""]}]}"#,
    );
    let g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    host.open_ruler_card(1, 60, false, 0);
    let (_, ids) = card_of(&host).expect("its card");
    assert_eq!(written(&host, 1, ids["marker:time"]), "1:2.000");
    let _ = key(&g, &mut host, &ctx, Key::Tab);
    assert_eq!(host.focused(), Some((1, ids["marker:time"])));
    let mut said = Vec::new();
    for c in "3:2.5".chars() {
        said.extend(key(&g, &mut host, &ctx, Key::Char(c)).expect("taken"));
    }
    assert!(emitted(&said, ids["marker:time"]).is_empty(), "not set yet");
    let said = key(&g, &mut host, &ctx, Key::Enter).expect("taken");
    assert_eq!(
        emitted(&said, ids["marker:time"]),
        vec![vec![OscType::Double(4.75)]]
    );
}

/// **A section whose end is typed before its start is refused**, its card up
/// with what was typed and the reason on the window's status line.
#[test]
fn a_section_that_ends_before_it_starts_stays_on_its_card() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":60,"type":"field","sample_rate":48000,"ruler":"beats",
             "tempo":2.0,"quant":4.0,"spans":[24000,48000,"a",""]}]}"#,
    );
    host.open_ruler_card(1, 60, true, 0);
    let (_, ids) = card_of(&host).expect("its card");
    time_on(&mut host, &ids, "section:start", 6.0);
    let ok = vec![OscType::String("click".into())];
    say(&mut host, ids["section:ok"], ok.clone());
    assert!(card_of(&host).is_some(), "up, to be put right");
    let said = host.statuses()[&1].last().map(|l| l.text.clone());
    assert!(said.is_some_and(|s| s.contains("ends after it starts")));
    let start = |host: &Host| {
        let ruler = host.window_def(1).unwrap().find(60).unwrap();
        ruler.kind.editor().unwrap().spans.clone().unwrap()[0].start
    };
    assert_eq!(start(&host), 24000.0);
    time_on(&mut host, &ids, "section:start", 0.75);
    say(&mut host, ids["section:ok"], ok);
    assert!(card_of(&host).is_none());
    assert_eq!(start(&host), 36000.0);
}

/// **A change of the tempo or the meter is told by its place in the list**: a
/// click chooses it and places the cursor at its time, a double click asks for
/// it to be opened, a drag of one that moves reports where it was let go, once,
/// and one that does not stays. The ruler's menu over it opens it or takes it
/// away.
#[test]
fn a_change_is_pressed_opened_and_carried_by_its_place() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,
             "changes":[0, "120", "fixed", 0, 24000, "60", "moves", 0]},
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,48000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let placed = placed_rect(&host, &ctx, 60);
    let inside = (
        f64::from(placed.x + placed.w * 0.6),
        f64::from(placed.y + placed.h * 0.5),
    );
    let found = interact::hit(&host, 1, 800, 400, inside.0, inside.1, &|_, _| 1).unwrap();
    let (_, axis) = interact::time_of(&found.chain).unwrap();
    // beside the headers of the tracks, as the views of its group are
    let strip = crate::host::frame::ruler_strip(placed, axis.body);
    let editor = |host: &Host| {
        let tree = host.window_def(1).unwrap();
        tree.find(60).unwrap().kind.editor().cloned().unwrap()
    };
    let lane = editor(&host)
        .split_strip(strip, host.metrics_for(1))
        .lane(crate::host::ruler::lanes::Lane::Changes)
        .expect("a lane of their own");
    let (start, len, _) = group_view(&host, 60).unwrap();
    let nav = crate::viewport::View { start, len };
    let changes = editor(&host).changes.unwrap();
    let tags = crate::host::changes::tags(lane, &nav, &changes, host.metrics_for(1));
    let middle = |i: usize| {
        let r = tags[i].1;
        (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5))
    };
    let said = |out: &[GestureEffect], tag: &str| -> Vec<Vec<OscType>> {
        out.iter()
            .filter_map(|e| match e {
                GestureEffect::Emit { args, .. } => Some(args.clone()),
                _ => None,
            })
            .filter(|a| matches!(a.first(), Some(OscType::String(t)) if t == tag))
            .collect()
    };
    let at = |now: f64| {
        let mut ctx = GestureCtx::new(1, 800, 400);
        ctx.now_ms = now;
        ctx
    };

    let (x, y) = middle(1);
    let mut out = Vec::new();
    for now in [5000.0, 5100.0] {
        out.extend(g.press(&mut host, &at(now), x, y));
        out.extend(g.release(&mut host, &at(now), x, y));
    }
    assert_eq!(said(&out, "change_select").len(), 1);
    assert_eq!(said(&out, "change_select")[0][1], OscType::Int(1));
    assert_eq!(
        said(&out, "change_edit").len(),
        1,
        "the second click opens it"
    );
    assert_eq!(said(&out, "change").len(), 0, "a click carries nothing");
    assert_eq!(said(&out, "locate").len(), 1, "at its own time, once");

    let carry = |g: &mut Gestures, host: &mut Host, from: (f64, f64), by: f64, now: f64| {
        let ctx = at(now);
        let mut out = g.press(host, &ctx, from.0, from.1);
        for k in 1..=4 {
            out.extend(g.drag_to(host, &ctx, from.0 + by * f64::from(k) / 4.0, from.1));
        }
        out.extend(g.release(host, &ctx, from.0 + by, from.1));
        out
    };
    let out = carry(&mut g, &mut host, (x, y), 40.0, 9000.0);
    let told = said(&out, "change");
    assert_eq!(told.len(), 1, "told once, on release");
    assert_eq!(told[0][1], OscType::Int(1));
    let OscType::Double(time) = told[0][2] else {
        panic!("{told:?}")
    };
    let by = 40.0 * len / f64::from(strip.w);
    assert!(
        (time - 24000.0 - by).abs() < 1.0,
        "as far as the hand went: {time}"
    );
    assert_eq!(editor(&host).changes.unwrap()[1].time, time, "drawn there");

    let out = carry(&mut g, &mut host, middle(0), 40.0, 13000.0);
    assert!(said(&out, "change").is_empty(), "the first one stays");
    assert_eq!(editor(&host).changes.unwrap()[0].time, 0.0);
}
