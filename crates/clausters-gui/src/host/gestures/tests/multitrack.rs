//! A multitrack under a click: the locate, and the time range it lets go of.

use super::*;

/// **A click lets go of a time range, wherever it lands on the stack**: on the
/// slack, on the ruler and on a box alike, and only Shift on the ruler sweeps
/// one.
#[test]
fn a_click_on_a_multitrack_lets_go_of_its_time_range() {
    let mut host = host_from(
        r#"{"type":"window","status":0,"margin":0,"layout":"col","children":[
            {"id":70,"type":"multitrack","link":"a","ruler":"samples",
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,1000,0,"",-1, "b","one",9000,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut ctx = GestureCtx::new(1, 800, 400);
    let rect = placed_rect(&host, &ctx, 70);
    let midy = (rect.y + rect.h * 0.5) as f64;
    let body = {
        let h = interact::hit(
            &host,
            1,
            800,
            400,
            (rect.x + rect.w * 0.5) as f64,
            midy,
            &|_, _| 1,
        )
        .unwrap();
        interact::time_of(&h.chain).unwrap().1.body
    };
    let empty = body.x as f64 + body.w as f64 * 0.5;
    let on_lane = rect.y as f64 + 60.0;
    let on_clip = body.x as f64 + body.w as f64 * 0.02;
    let on_ruler = (rect.y + rect.h) as f64 - 2.0;
    let key = host.timeline_key(70).unwrap();
    let mut g = Gestures::default();
    for (x, y) in [(empty, midy), (empty, on_ruler), (on_clip, on_lane)] {
        ctx.shift = true;
        g.press(&mut host, &ctx, empty, on_ruler);
        g.drag_to(&mut host, &ctx, empty + 90.0, on_ruler);
        g.release(&mut host, &ctx, empty + 90.0, on_ruler);
        ctx.shift = false;
        assert!(host.timelines().state(key).unwrap().sel_len > 0.0, "swept");
        g.press(&mut host, &ctx, x, y);
        let effects = g.release(&mut host, &ctx, x, y);
        assert_eq!(
            host.timelines().state(key).unwrap().sel_len,
            0.0,
            "a click at {x},{y} lets it go: {effects:?}"
        );
        assert!(has_emit_tag(&effects, 70, "selection"), "and says so");
    }
}

/// **A time range is the ruler's, over every lane**: Shift and a drag on
/// the ruler sweeps one and names no rows, so it is over every track there
/// is and every one to come; on the tracks neither Shift nor Alt sweeps one.
#[test]
fn a_time_range_is_swept_on_the_ruler_over_every_track() {
    let mut host = host_from(
        r#"{"type":"window","status":0,"margin":0,"layout":"col","children":[
            {"id":70,"type":"multitrack","link":"a","ruler":"samples",
             "sample_rate":48000,
             "tracks":["one", "", 120, 1, "two", "", 120, 1],
             "clips":["a","one",0,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut ctx = GestureCtx::new(1, 800, 400);
    let rect = placed_rect(&host, &ctx, 70);
    let key = host.timeline_key(70).unwrap();
    let x = (rect.x + rect.w * 0.6) as f64;
    let (top, ruler) = (rect.y as f64 + 40.0, (rect.y + rect.h) as f64 - 2.0);
    let mut g = Gestures::default();
    // on the tracks: Alt sweeps the boxes, Shift pans; no range either way
    for alt in [true, false] {
        ctx.alt = alt;
        ctx.shift = !alt;
        g.press(&mut host, &ctx, x, top);
        g.drag_to(&mut host, &ctx, x + 90.0, top + 130.0);
        g.release(&mut host, &ctx, x + 90.0, top + 130.0);
        assert_eq!(
            host.timelines().state(key).unwrap().sel_len,
            0.0,
            "alt {alt}"
        );
    }
    ctx.alt = false;
    ctx.shift = true;
    g.press(&mut host, &ctx, x, ruler);
    g.drag_to(&mut host, &ctx, x + 90.0, ruler);
    let effects = g.release(&mut host, &ctx, x + 90.0, ruler);
    assert!(host.timelines().state(key).unwrap().sel_len > 0.0, "swept");
    let said = emitted(&effects, 70)
        .into_iter()
        .rev()
        .find(|args| args.first() == Some(&OscType::String("selection".into())))
        .expect("a selection");
    assert!(
        said.len() < 4 || matches!(said[3], OscType::Bool(_)),
        "no rows named: {said:?}"
    );
}

/// **A double click is two presses close in time and in place** -- and the rule
/// is the machine's, counted from the clock the front hands it, because winit
/// reports no click count and a browser reports one of its own. Two fronts
/// answering differently is exactly the divergence the shared machine is for.
#[test]
fn two_presses_close_in_time_and_place_are_one_double_click() {
    let mut g = Gestures::default();
    let mut ctx = GestureCtx::new(1, 600, 400);

    ctx.now_ms = 1_000.0;
    assert_eq!(g.count_press(&ctx, 100.0, 50.0), 1);
    ctx.now_ms = 1_200.0;
    assert_eq!(
        g.count_press(&ctx, 102.0, 51.0),
        2,
        "close enough, both ways"
    );
    ctx.now_ms = 1_300.0;
    assert_eq!(
        g.count_press(&ctx, 102.0, 51.0),
        3,
        "a run goes on counting"
    );

    // Too slow.
    ctx.now_ms = 5_000.0;
    assert_eq!(g.count_press(&ctx, 102.0, 51.0), 1);
    // ...and too far: a hand that pressed somewhere else meant two things,
    // however fast it was.
    ctx.now_ms = 5_100.0;
    assert_eq!(g.count_press(&ctx, 400.0, 51.0), 1);
}

/// **Rows of a list are carried onto the tracks**: two sources selected in
/// a list that gives them are dragged together, shown beside the pointer
/// as two, refused over a label, and let go over the second track, which
/// the multitrack reports as the second under the pointer and that track's
/// name -- and under the last track, as no track. A row pressed and let go
/// without a drag is a click that picks it alone.
#[test]
fn rows_of_a_list_are_carried_onto_the_tracks() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"row","children":[
            {"id":20,"type":"table","w":160,"multiple":true,
             "columns":["Name"],"rows":[["one.wav"],["two.wav"],["three.wav"]],
             "selected":[0,1],
             "carry":{"kind":"sources","icon":"music","name":0,
                      "items":[{"source":4,"seconds":1.0},{"source":5,"seconds":2.0},
                               {"source":6,"seconds":0.5}]}},
            {"id":21,"type":"label","text":"nothing","w":60},
            {"id":70,"type":"multitrack","snap":0,"weight":1,
             "sample_rate":48000,
             "tracks":["one", "", 60, 1, "two", "", 60, 1],
             "clips":["a","one",0,480000,0,"",-1]}]}"#,
    );
    no_status_bar(&mut host, 1);
    host.sync_track_totals();
    let (mut g, ctx) = (Gestures::default(), GestureCtx::new(1, 900, 400));
    let list = placed_rect(&host, &ctx, 20);
    let stack = placed_rect(&host, &ctx, 70);
    let label = placed_rect(&host, &ctx, 21);
    let row = |k: usize| {
        (
            f64::from(list.x) + 30.0,
            f64::from(list.y) + 32.0 + 22.0 * k as f64,
        )
    };
    let first = row(0);
    let carried = |host: &Host| host.popups(1).and_then(|p| p.carried.clone());
    // a press on a row of the selection keeps it, for a drag to carry both
    g.press(&mut host, &ctx, first.0, first.1);
    g.drag_to(&mut host, &ctx, first.0 + 12.0, first.1);
    assert!(g.carrying(), "past the slop, the rows are carried");
    let proxy = carried(&host).expect("shown beside the pointer").proxy;
    assert_eq!((proxy.label.as_str(), proxy.count), ("one.wav", 2));
    assert_eq!(proxy.icon.as_deref(), Some("music"));
    let over_label = (
        f64::from(label.x + label.w * 0.5),
        f64::from(label.y + label.h * 0.5),
    );
    g.drag_to(&mut host, &ctx, over_label.0, over_label.1);
    assert_eq!(g.pointer(), crate::host::pointer::Pointer::NoDrop);
    // the second track, a quarter of the way along the axis
    let body = {
        let h = interact::hit(
            &host,
            1,
            900,
            400,
            f64::from(stack.x + stack.w * 0.5),
            f64::from(stack.y + 10.0),
            &|_, _| 1,
        )
        .unwrap();
        interact::time_of(&h.chain).unwrap().1.body
    };
    let x = f64::from(body.x) + f64::from(body.w) * 0.25;
    let on_second = (x, f64::from(stack.y) + 90.0);
    g.drag_to(&mut host, &ctx, on_second.0, on_second.1);
    assert_eq!(g.pointer(), crate::host::pointer::Pointer::Grabbing);
    let effects = g.release(&mut host, &ctx, on_second.0, on_second.1);
    assert!(!g.carrying() && carried(&host).is_none());
    let args = emitted_args(&effects, 70).expect("the drop is reported");
    let text = |i: usize| match &args[i] {
        OscType::String(s) => s.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!((text(0).as_str(), text(1).as_str()), ("dropped", "sources"));
    let items: serde_json::Value = serde_json::from_str(&text(2)).unwrap();
    assert_eq!(items[0]["source"], 4);
    assert_eq!(items[1]["source"], 5);
    let place: serde_json::Value = serde_json::from_str(&text(3)).unwrap();
    assert_eq!(place["track"], "two");
    let at = place["at"].as_f64().unwrap();
    assert!((at - 2.5).abs() < 0.1, "a quarter of ten seconds: {at}");
    // under the last track there is none: the owner makes one
    let under = (x, f64::from(stack.y + stack.h) - 4.0);
    g.press(&mut host, &ctx, first.0, first.1);
    g.drag_to(&mut host, &ctx, under.0, under.1);
    let effects = g.release(&mut host, &ctx, under.0, under.1);
    let args = emitted_args(&effects, 70).expect("the drop is reported");
    let OscType::String(place) = &args[3] else {
        panic!()
    };
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(place).unwrap()["track"],
        serde_json::Value::Null
    );
    // a press let go without a drag picks the row alone
    let effects = {
        let mut out = g.press(&mut host, &ctx, first.0, first.1);
        out.extend(g.release(&mut host, &ctx, first.0, first.1));
        out
    };
    assert_eq!(
        emitted_args(&effects, 20),
        Some(vec![OscType::String("select".into()), OscType::Int(0)])
    );
}

/// **Files carried in from outside land on the tracks** as rows of a list
/// do: with no press, nothing drawn beside the pointer (the platform draws
/// that), refused over a label and refused when one of them is not a sound
/// or MIDI file, and let go over the first track, reported as a drop of
/// files there. One that leaves is let go of with nothing done.
#[test]
fn files_carried_in_from_outside_land_on_the_tracks() {
    use crate::host::front::outside;
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"row","children":[
            {"id":21,"type":"label","text":"nothing","w":60},
            {"id":70,"type":"multitrack","snap":0,"weight":1,
             "sample_rate":48000,
             "tracks":["one", "", 60, 1, "two", "", 60, 1],
             "clips":["a","one",0,480000,0,"",-1]}]}"#,
    );
    no_status_bar(&mut host, 1);
    host.sync_track_totals();
    let (mut g, ctx) = (Gestures::default(), GestureCtx::new(1, 900, 400));
    let stack = placed_rect(&host, &ctx, 70);
    let label = placed_rect(&host, &ctx, 21);
    let carried = |host: &Host| host.popups(1).and_then(|p| p.carried.clone());
    let over_label = (
        f64::from(label.x + label.w * 0.5),
        f64::from(label.y + label.h * 0.5),
    );
    let on_first = (
        f64::from(stack.x + stack.w * 0.5),
        f64::from(stack.y) + 30.0,
    );
    let files = || outside::files(vec!["/home/me/kick.wav".into(), "/home/me/line.mid".into()]);

    g.carry_in(&mut host, &ctx, files(), over_label);
    assert!(g.carrying() && !g.carry_taken(), "a label takes no files");
    assert!(carried(&host).is_none(), "the platform draws what follows");
    g.carry_in_to(&mut host, &ctx, on_first, false);
    assert!(g.carry_taken(), "the tracks take sound and MIDI files");
    let effects = g.carry_in_to(&mut host, &ctx, on_first, true);
    assert!(!g.carrying());
    let args = emitted_args(&effects, 70).expect("the drop is reported");
    let text = |i: usize| match &args[i] {
        OscType::String(s) => s.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!((text(0).as_str(), text(1).as_str()), ("dropped", "files"));
    let items: serde_json::Value = serde_json::from_str(&text(2)).unwrap();
    assert_eq!(
        items,
        serde_json::json!(["/home/me/kick.wav", "/home/me/line.mid"])
    );
    let place: serde_json::Value = serde_json::from_str(&text(3)).unwrap();
    assert_eq!(place["track"], "one");

    // a file the multitrack does not import refuses the whole carry
    let text_file = outside::files(vec![
        "/home/me/kick.wav".into(),
        "/home/me/notes.txt".into(),
    ]);
    g.carry_in(&mut host, &ctx, text_file, on_first);
    assert!(!g.carry_taken());
    let effects = g.carry_off(&mut host, &ctx);
    assert!(!g.carrying() && emitted_args(&effects, 70).is_none());

    // one that leaves is let go of: nothing is dropped
    g.carry_in(&mut host, &ctx, files(), on_first);
    assert!(g.carry_taken());
    let effects = g.carry_off(&mut host, &ctx);
    assert!(!g.carrying() && emitted_args(&effects, 70).is_none());
}

/// **Shift turns the wheel over the tracks sideways**: the time scrolls,
/// its length kept, where the plain wheel zooms it.
#[test]
fn shift_and_the_wheel_over_the_tracks_scroll_the_time() {
    let mut host = host_from(
        r#"{"type":"window","status":0,"margin":0,"layout":"col","children":[
            {"id":70,"type":"multitrack","link":"a","ruler":"samples",
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,48000,0,"",-1, "b","one",96000,48000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut ctx = GestureCtx::new(1, 800, 400);
    let rect = placed_rect(&host, &ctx, 70);
    let key = host.timeline_key(70).unwrap();
    let nav = |host: &Host| host.timelines().state(key).unwrap().nav;
    let (x, y) = ((rect.x + rect.w * 0.6) as f64, rect.y as f64 + 40.0);
    let mut g = Gestures::default();
    // zoomed in first, so there is time to either side
    for _ in 0..6 {
        g.wheel(&mut host, &ctx, x, y, 1.0);
    }
    let zoomed = nav(&host);
    assert!(zoomed.len > 0.0);
    ctx.shift = true;
    g.wheel(&mut host, &ctx, x, y, -1.0);
    let moved = nav(&host);
    assert!(moved.start > zoomed.start, "later: {zoomed:?} -> {moved:?}");
    assert!((moved.len - zoomed.len).abs() < 1e-6, "the length kept");
}

/// **A track's name is typed as any field is**, through the window: a
/// double click on its header opens it with the name selected whole, so
/// what is typed replaces it; the field's chords (select all, copy, undo)
/// are the field's and not the multitrack's, a key it does not take acts
/// on nothing behind it, nothing is reported until the name is given, and
/// Enter gives it.
#[test]
fn a_track_s_name_is_typed_as_a_field_is() {
    let mut host = host_from(
        r#"{"type":"window","status":0,"margin":0,"layout":"col","children":[
            {"id":70,"type":"multitrack","link":"a","ruler":"samples",
             "sample_rate":48000,
             "tracks":["one", "Drums", 120, 1],
             "clips":["a","one",0,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut ctx = GestureCtx::new(1, 800, 400);
    let rect = placed_rect(&host, &ctx, 70);
    let at = (rect.x as f64 + 150.0, rect.y as f64 + 60.0);
    let mut g = Gestures::default();
    for t in [1_000.0, 1_150.0] {
        ctx.now_ms = t;
        g.press(&mut host, &ctx, at.0, at.1);
        g.release(&mut host, &ctx, at.0, at.1);
    }
    let mut said = Vec::new();
    let mut key = |g: &mut Gestures, host: &mut Host, ctx: &GestureCtx, k: Key| {
        said.extend(emitted(
            &g.press_key(host, ctx, k, None).unwrap_or_default(),
            70,
        ));
    };
    // the name selected whole: the first key replaces it
    key(&mut g, &mut host, &ctx, Key::Char('B'));
    // Ctrl+A selects the field's text and Ctrl+C copies it, not the boxes
    ctx.ctrl = true;
    key(&mut g, &mut host, &ctx, Key::Char('a'));
    key(&mut g, &mut host, &ctx, Key::Char('c'));
    ctx.ctrl = false;
    assert_eq!(host.clipboard.text(), "B", "copied from the field");
    for c in "Bas".chars() {
        key(&mut g, &mut host, &ctx, Key::Char(c));
    }
    // Ctrl+Z is the field's undo
    ctx.ctrl = true;
    key(&mut g, &mut host, &ctx, Key::Char('z'));
    ctx.ctrl = false;
    for c in "Bass".chars() {
        key(&mut g, &mut host, &ctx, Key::Char(c));
    }
    assert!(
        said.is_empty(),
        "nothing told before the name is given: {said:?}"
    );
    let out = g.press_key(&mut host, &ctx, Key::Enter, None).unwrap();
    assert_eq!(
        emitted(&out, 70),
        vec![vec![
            OscType::String("rename_track".into()),
            OscType::String("one".into()),
            OscType::String("Bass".into()),
        ]]
    );
}

/// **A box pressed near the edge of the view stays where it is**, clicked,
/// held or drawn inward, and the view with it: what ends at the edge, where a
/// zoom to fit puts the last box, is taken like any other.
#[test]
fn a_box_pressed_near_the_edge_does_not_scroll_until_it_is_carried_out() {
    let mut host = host_from(
        r#"{"type":"window","status":0,"margin":0,"layout":"col","children":[
            {"id":70,"type":"multitrack","link":"a","ruler":"samples",
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",6000,4000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    host.set_timeline_view(70, Some(0.0), Some(10_000.0));
    let ctx = GestureCtx::new(1, 800, 400);
    let rect = placed_rect(&host, &ctx, 70);
    let y = f64::from(rect.y) + 80.0;
    let body = {
        let h = interact::hit(&host, 1, 800, 400, 400.0, y, &|_, _| 1).unwrap();
        interact::time_of(&h.chain).unwrap().1.body
    };
    let right = f64::from(body.x + body.w);
    let view = |host: &Host| {
        let key = host.timeline_key(70).unwrap();
        host.timelines().state(key).unwrap().nav.start
    };
    let mut g = Gestures::default();
    let at = right - 20.0;
    for to in [at, at - 5.0, at - 60.0] {
        g.press(&mut host, &ctx, at, y);
        assert!(
            matches!(g.drag, Some(Drag::Element { edge: Some(_), .. })),
            "the box took the press"
        );
        if to != at {
            g.drag_to(&mut host, &ctx, to, y);
        }
        let held = g.tick(&mut host, &ctx, to, y, 0.5);
        assert!(
            !g.edge_scrolling((to, y)) && held.is_empty(),
            "{to}: {held:?}"
        );
        assert_eq!(view(&host), 0.0, "{to}");
        let let_go = g.release(&mut host, &ctx, to, y);
        assert_eq!(has_emit_tag(&let_go, 70, "clips"), to != at, "{let_go:?}");
        g.press(&mut host, &ctx, to, y);
        g.drag_to(&mut host, &ctx, at, y);
        g.release(&mut host, &ctx, at, y);
    }
    g.press(&mut host, &ctx, at, y);
    g.drag_to(&mut host, &ctx, right - 2.0, y);
    assert!(g.edge_scrolling((right - 2.0, y)));
    g.tick(&mut host, &ctx, right - 2.0, y, 0.5);
    assert!(view(&host) > 0.0, "carried out, the view goes with it");
}

/// **A box carried past the foot of the tracks scrolls them**, and past the
/// top back, down to the last and no further; a trim stays in its row.
#[test]
fn a_box_held_at_the_foot_scrolls_the_tracks() {
    let mut host = host_from(
        r#"{"type":"window","status":0,"margin":0,"layout":"col","children":[
            {"id":70,"type":"multitrack","link":"a","sample_rate":48000,
             "tracks":["one","",150,1,"two","",150,1,"three","",150,1,"four","",150,1],
             "clips":["a","one",2000,4000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    host.set_timeline_view(70, Some(0.0), Some(10_000.0));
    let ctx = GestureCtx::new(1, 800, 400);
    let rect = placed_rect(&host, &ctx, 70);
    let body = {
        let h = interact::hit(&host, 1, 800, 400, 400.0, 80.0, &|_, _| 1).unwrap();
        interact::time_of(&h.chain).unwrap().1.body
    };
    let x = |t: f64| f64::from(body.x) + t / 10_000.0 * f64::from(body.w);
    let seen = |host: &Host| {
        let el = host.widget_kind(1, 70).and_then(WidgetKind::as_element);
        let m = *host.metrics_for(1);
        el.unwrap().stack_seen(rect, 0.0, &m).unwrap()
    };
    let y = f64::from(rect.y) + 80.0;
    let (top, foot) = (f64::from(rect.y) + 2.0, f64::from(rect.y + rect.h) - 2.0);
    let mut g = Gestures::default();
    g.press(&mut host, &ctx, x(4000.0), y);
    g.tick(&mut host, &ctx, x(4000.0), y, 0.1);
    assert_eq!(seen(&host).at, 0.0, "a press scrolls nothing");
    g.drag_to(&mut host, &ctx, x(4000.0), foot);
    assert!(g.edge_scrolling((x(4000.0), foot)));
    g.tick(&mut host, &ctx, x(4000.0), foot, 0.1);
    let once = seen(&host);
    assert!(once.at > 0.0 && once.at < once.span.most());
    for _ in 0..40 {
        g.tick(&mut host, &ctx, x(4000.0), foot, 0.1);
    }
    assert_eq!(seen(&host).at, seen(&host).span.most(), "the last track");
    let still = g.tick(&mut host, &ctx, x(4000.0), foot, 0.1);
    assert!(still.is_empty(), "nowhere to go: {still:?}");
    let told = format!("{:?}", g.release(&mut host, &ctx, x(4000.0), foot));
    assert!(told.contains("four"), "the box is on it: {told}");
    // back to the top, then an edge pulled down the same way
    host.window_def_mut(1)
        .and_then(|t| t.find_mut(70))
        .and_then(|w| w.kind.as_element_mut())
        .unwrap()
        .set(
            "clips",
            &serde_json::json!(["a", "four", 2000, 4000, 0, "", -1]),
        );
    g.press(&mut host, &ctx, x(4000.0), foot - 60.0);
    g.drag_to(&mut host, &ctx, x(4000.0), top);
    g.tick(&mut host, &ctx, x(4000.0), top, 0.1);
    assert!(seen(&host).at < seen(&host).span.most(), "and back up");
    for _ in 0..40 {
        g.tick(&mut host, &ctx, x(4000.0), top, 0.1);
    }
    g.release(&mut host, &ctx, x(4000.0), top);
    assert_eq!(seen(&host).at, 0.0);
    g.press(&mut host, &ctx, x(6000.0) - 2.0, y);
    g.drag_to(&mut host, &ctx, x(7000.0), foot);
    g.tick(&mut host, &ctx, x(7000.0), foot, 0.1);
    assert_eq!(seen(&host).at, 0.0, "a trim is of its own row");
}

/// **The range swept on the ruler is what Delete, Copy and Cut act on**,
/// wherever the pointer is and whatever track is held: the owner is asked,
/// and the track stays.
#[test]
fn the_verbs_over_a_swept_range_reach_the_owner() {
    let mut host = host_from(
        r#"{"type":"window","status":0,"margin":0,"layout":"col","main":70,"children":[
            {"id":71,"type":"field","link":9,"sample_rate":48000},
            {"id":70,"type":"multitrack","link":9,"h":200,"sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,1000,0,"",-1, "b","one",9000,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut ctx = GestureCtx::new(1, 800, 400);
    let (stack, ruler) = (placed_rect(&host, &ctx, 70), placed_rect(&host, &ctx, 71));
    let on_ruler = (
        f64::from(ruler.x + ruler.w * 0.6),
        f64::from(ruler.y + ruler.h * 0.5),
    );
    let on_track = (on_ruler.0, f64::from(stack.y) + 80.0);
    let mut g = Gestures::default();
    let header = (f64::from(stack.x) + 4.0, f64::from(stack.y) + 60.0);
    g.press(&mut host, &ctx, header.0, header.1);
    g.release(&mut host, &ctx, header.0, header.1);
    ctx.shift = true;
    g.press(&mut host, &ctx, on_ruler.0, on_ruler.1);
    g.drag_to(&mut host, &ctx, on_ruler.0 + 90.0, on_ruler.1);
    g.release(&mut host, &ctx, on_ruler.0 + 90.0, on_ruler.1);
    ctx.shift = false;
    let key = host.timeline_key(70).unwrap();
    assert!(host.timelines().state(key).unwrap().sel_len > 0.0, "swept");
    for at in [on_ruler, on_track] {
        for (key, ctrl, tag) in [
            (Key::Char('c'), true, "copy"),
            (Key::Char('x'), true, "cut"),
            (Key::Delete, false, "delete"),
        ] {
            ctx.ctrl = ctrl;
            let effects = g
                .press_key(&mut host, &ctx, key, Some(at))
                .unwrap_or_default();
            assert_eq!(
                emitted_args(&effects, 70),
                Some(vec![OscType::String(tag.into())]),
                "{tag} at {at:?}: {effects:?}"
            );
            assert!(!has_emit_tag(&effects, 70, "tracks"));
        }
    }
}
