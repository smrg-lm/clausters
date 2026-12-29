//! The status bar (`crate::host::status`): the band it takes, the press it
//! consumes, and the two things that write to it.
//!
//! It is here rather than beside the model because everything worth checking
//! about it is a *host* fact -- the area the tree is laid out in, an emitted
//! event, an acknowledgement -- and none of it is reachable from a `Status`
//! alone.

use super::*;
use crate::host::status::{Kind, Line, Performing, Player};

/// A window with a bar and one widget in it. Deliberately not through
/// `host_from`, which turns the bar off for every other test in this file.
fn barred_host() -> Host {
    let mut host = Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(1),
                OscType::String(
                    r#"{"type":"window","children":[
                            {"id":9,"type":"toggle","label":"Mute","value":0}]}"#
                        .into(),
                ),
            ],
        }),
        from(),
    );
    host
}

#[test]
fn the_band_comes_off_the_bottom_and_the_tree_gets_the_rest() {
    let host = barred_host();
    let full = Rect::new(0.0, 0.0, 800.0, 400.0);
    let band = host
        .status_bar_rect(1, 800, 400)
        .expect("the window has one");
    let content = host.content_area(1, 800, 400);
    assert_eq!(band.h, host.metrics_for(1).status_h, "one line, closed");
    assert_eq!(band.y + band.h, full.h, "along the bottom edge");
    assert_eq!(content.h + band.h, full.h, "and the tree gets the rest");
    assert_eq!(content.w, full.w);
}

#[test]
fn a_window_that_declines_the_bar_keeps_every_pixel() {
    let mut host = barred_host();
    no_status_bar(&mut host, 1);
    assert_eq!(host.status_bar_rect(1, 800, 400), None);
    assert_eq!(
        host.content_area(1, 800, 400),
        Rect::new(0.0, 0.0, 800.0, 400.0)
    );
}

/// A window with a bar holding a section at each side, one of them a button.
fn sectioned_host() -> Host {
    let mut host = Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(1),
                OscType::String(
                    r#"{"type":"window","status_items":[
                            {"key":"place","text":"Ln 4, Col 1","side":"left"},
                            {"key":"rate","text":"48 kHz","tip":"Sample rate"},
                            {"key":"restart","icon":"rotate-ccw","verb":"restart","tip":"Restart"}],
                        "children":[
                            {"id":9,"type":"toggle","label":"Mute","value":0}]}"#
                        .into(),
                ),
            ],
        }),
        from(),
    );
    host.say(
        1,
        crate::host::status::Line::of_note("one", "first line".into()),
    );
    host.say(
        1,
        crate::host::status::Line::of_note("two", "second line".into()),
    );
    host
}

/// The part of window 1's bar named `part`, at 800 by 400.
fn part_rect(host: &Host, part: crate::host::status::Part) -> Rect {
    host.status_parts(1, 800, 400)
        .into_iter()
        .find(|(p, _)| *p == part)
        .map(|(_, r)| r)
        .unwrap_or_else(|| panic!("no {part:?} on the bar"))
}

/// **The row is one line in two groups**: the owner's left sections from the
/// left edge, its right ones against the right edge in the order given, and
/// the last thing done between them.
#[test]
fn the_row_stands_in_two_groups_with_the_last_act_between() {
    use crate::host::status::Part;
    let host = sectioned_host();
    let band = host.status_bar_rect(1, 800, 400).unwrap();
    assert_eq!(band.h, host.metrics_for(1).status_h, "one line");
    let place = part_rect(&host, Part::Section(0));
    let history = part_rect(&host, Part::History);
    let rate = part_rect(&host, Part::Section(1));
    let look = part_rect(&host, Part::Section(2));
    assert!(place.x < band.x + 8.0, "the left group starts at the left");
    assert!(place.x + place.w <= history.x + 0.5);
    assert!(
        history.x + history.w <= rate.x + 0.5,
        "the last act between"
    );
    assert!(
        rate.x + rate.w <= look.x + 0.5,
        "the right group in its order"
    );
    assert!(look.x + look.w > band.w - 8.0, "against the right edge");
    for (_, r) in host.status_parts(1, 800, 400) {
        assert_eq!((r.y, r.h), (band.y, band.h), "every part on the one line");
    }
}

/// **A press on the last thing done opens the window's lines over the
/// bar**: the band keeps its height, the work under it does not move, and
/// nothing under it was pressed.
#[test]
fn a_press_on_the_last_act_opens_the_lines_over_the_bar() {
    use crate::host::status::Part;
    let mut host = sectioned_host();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let band = host.status_bar_rect(1, 800, 400).unwrap();
    let content = host.content_area(1, 800, 400);
    let history = part_rect(&host, Part::History);
    let (px, py) = ((history.x + 4.0) as f64, (band.y + band.h * 0.5) as f64);
    let effects = g.press(&mut host, &ctx, px, py);
    g.release(&mut host, &ctx, px, py);
    assert!(!g.dragging(), "no gesture started");
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, GestureEffect::Emit { .. })),
        "the band is chrome: nothing under it was pressed"
    );
    let stack = host.popup(1).expect("the lines opened");
    assert_eq!(stack.owner, crate::host::popup::Owner::Status);
    let rows: Vec<&str> = stack.levels[0]
        .entries
        .iter()
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(rows, ["first line", "second line"], "oldest first");
    assert_eq!(
        host.status_bar_rect(1, 800, 400),
        Some(band),
        "the bar did not grow"
    );
    assert_eq!(host.content_area(1, 800, 400), content, "nor the work move");
    let placed = host.popup_placed(1, 800, 400).expect("placed");
    assert!(
        placed[0].rect.y + placed[0].rect.h <= band.y + 0.5,
        "over the bar"
    );
}

/// **A section that names a verb performs it**, as the window's menu entry
/// naming it would: a verb nothing in the window takes goes to its owner.
#[test]
fn a_section_with_a_verb_performs_it() {
    use crate::host::status::Part;
    let mut host = sectioned_host();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let look = part_rect(&host, Part::Section(2));
    let (px, py) = (
        (look.x + look.w * 0.5) as f64,
        (look.y + look.h * 0.5) as f64,
    );
    let effects = g.press(&mut host, &ctx, px, py);
    assert_eq!(
        emitted_args(&effects, 1),
        Some(vec![OscType::String("restart".into())])
    );
    // a section that says something and names no verb does nothing
    let rate = part_rect(&host, Part::Section(1));
    let effects = g.press(&mut host, &ctx, (rate.x + 2.0) as f64, py);
    assert_eq!(emitted_args(&effects, 1), None);
    assert!(host.popup(1).is_none());
}

/// **A right press on the bar lists its sections with a check each**, and a
/// pick hides one on every bar, kept by the host: a window defined after it
/// does not show it either.
#[test]
fn a_section_hidden_from_the_list_stays_hidden() {
    use crate::host::status::Part;
    let mut host = sectioned_host();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let band = host.status_bar_rect(1, 800, 400).unwrap();
    let (px, py) = (
        (band.x + band.w * 0.5) as f64,
        (band.y + band.h * 0.5) as f64,
    );
    g.context(&mut host, &ctx, px, py).expect("a list opened");
    let stack = host.popup(1).expect("the list");
    assert_eq!(stack.owner, crate::host::popup::Owner::StatusSections);
    let names: Vec<(&str, bool)> = stack.levels[0]
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            crate::host::menu::EntryKind::Check(on) => Some((e.label.as_str(), on)),
            _ => None,
        })
        .collect();
    assert_eq!(
        names,
        [
            ("Ln 4, Col 1", true),
            ("Sample rate", true),
            ("Restart", true),
            ("Last action", true),
            ("Under the pointer", true),
            ("Server", true)
        ]
    );
    // pick "Sample rate", the second row, as a hand would
    let placed = host.popup_placed(1, 800, 400).expect("placed");
    let row = placed[0].rows[1];
    let (rx, ry) = ((row.x + 8.0) as f64, (row.y + row.h * 0.5) as f64);
    g.press(&mut host, &ctx, rx, ry);
    g.release(&mut host, &ctx, rx, ry);
    assert!(host.status_hidden().contains("rate"));
    assert!(
        !host
            .status_parts(1, 800, 400)
            .iter()
            .any(|(p, _)| *p == Part::Section(1)),
        "hidden on this bar"
    );
    // and on a window defined after it, which shows the same key
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(2),
                OscType::String(
                    r#"{"type":"window","status_items":[{"key":"rate","text":"44.1 kHz"}]}"#.into(),
                ),
            ],
        }),
        from(),
    );
    assert!(
        host.status_parts(2, 800, 400).is_empty(),
        "hidden there too"
    );
    // the last thing done is one of them
    host.toggle_status_section("history");
    assert!(
        !host
            .status_parts(1, 800, 400)
            .iter()
            .any(|(p, _)| *p == Part::History)
    );
}

#[test]
fn what_the_host_emits_is_what_the_bar_says() {
    let mut host = barred_host();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let toggle = placed_rect(&host, &ctx, 9);
    g.press(
        &mut host,
        &ctx,
        (toggle.x + 4.0) as f64,
        (toggle.y + toggle.h * 0.5) as f64,
    );
    let statuses = host.statuses();
    let line = statuses.get(&1).and_then(|s| s.last()).expect("a line");
    assert_eq!(line.kind, Kind::Did);
    assert_eq!(line.widget, Some(9));
    assert_eq!(
        line.text, "Mute on",
        "the toggle's own value, said in its own words"
    );
}

/// **A dialog's answer that is refused says why**, and the verb it was for is
/// said only where nothing was: a report that says nothing of itself waits for
/// what its owner did, and a refusal is that.
#[test]
fn a_dialog_s_answer_refused_is_not_covered_by_its_verb() {
    let mut host = barred_host();
    let dialog = r#"{"type":"window","children":[
        {"id":20,"type":"file_dialog","mode":"folder","path":"/"}]}"#;
    host.define(
        1,
        crate::host::guidef::GuiNode::parse(dialog.as_bytes()).unwrap(),
    );
    let last = |host: &Host| {
        let statuses = host.statuses();
        let line = statuses.get(&1).and_then(|s| s.last()).expect("a line");
        line.text.clone()
    };
    let owner = crate::host::ack::Owner::Apps;
    let chosen = [OscType::String("chosen".into()), OscType::String("".into())];
    let mut effects = Vec::new();

    host.say_report(1, None, &chosen);
    let seq = host.outbox.borrow_mut().stamp(owner, 1, 20);
    let refused = crate::host::ack::Acked {
        seq,
        reason: Some("bass.wav is a sound this multitrack plays".into()),
        ..Default::default()
    };
    host.settle(owner, refused, &mut effects);
    host.say_did(1, "Render", None, &mut effects);
    assert!(last(&host).contains("bass.wav"), "{}", last(&host));

    host.say_report(1, None, &chosen);
    host.say_did(1, "Render", None, &mut effects);
    assert_eq!(last(&host), "Render");
}

/// **An undo and a redo say what they stepped over**, once the owner has:
/// each one's line is of its own entry, and an edit's is left as it is.
#[test]
fn an_undo_says_what_it_took_back() {
    let host = barred_host();
    let last = |host: &Host| {
        let statuses = host.statuses();
        let line = statuses.get(&1).and_then(|s| s.last()).expect("a line");
        line.text.clone()
    };
    let none = serde_json::Map::new();
    // as a key and a menu's entry tell it to the owner
    let told = |name: &str| ["menu", name].map(|s| OscType::String(s.into()));
    let verb = |name: &str| Line::of_event(1, "window", &none, &told(name), None);
    let mut effects = Vec::new();
    for (name, step, said) in [
        ("undo", "Cut", "Undo: Cut"),
        ("undo", "Apply echo", "Undo: Apply echo"),
        ("redo", "Apply echo", "Redo: Apply echo"),
        ("reverse", "Apply echo", "Reverse"),
    ] {
        host.say_report(1, verb(name), &told(name));
        host.say_did(1, "History: a state", Some(step), &mut effects);
        host.say_did(1, "History: a state", Some(step), &mut effects);
        assert_eq!(last(&host), said);
    }
}

#[test]
fn an_owners_reason_lands_on_the_window_of_the_edit_it_answered() {
    let mut host = barred_host();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let toggle = placed_rect(&host, &ctx, 9);
    g.press(
        &mut host,
        &ctx,
        (toggle.x + 4.0) as f64,
        (toggle.y + toggle.h * 0.5) as f64,
    );
    let seq = host.outbox.borrow().pending().last().unwrap().seq;
    let owner = host.owner_of(1);
    assert!(host.settle(
        owner,
        crate::host::ack::Acked {
            seq,
            reason: Some("this toggle is the rendering, not the thing".into()),
            ..Default::default()
        },
        &mut Vec::new()
    ));
    let statuses = host.statuses();
    let line = statuses.get(&1).and_then(|s| s.last()).expect("a line");
    assert_eq!(line.kind, Kind::Refused);
    assert_eq!(
        line.text, "refused: this toggle is the rendering, not the thing",
        "the `/gui_ack` reason, which nothing used to read"
    );
}

/// **A verb nothing claimed says so**, on the bar and as the machine's own
/// note rather than as something the hand did -- and then goes on to the
/// window's owner, since a verb the host did not perform is the
/// application's to answer.
///
/// The defect this holds is the one reported twice on 2026-09-12: a verb
/// that refused correctly and a letter no element answers to were the same
/// silence at the window. The element's refusals were given words that day;
/// this is the other case.
#[test]
fn a_key_no_element_took_leaves_a_note_and_reaches_the_owner() {
    let mut host = barred_host();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let toggle = placed_rect(&host, &ctx, 9);
    let pointer = ((toggle.x + 4.0) as f64, (toggle.y + toggle.h * 0.5) as f64);
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('q'), Some(pointer))
        .expect("a bound key is consumed");
    assert_eq!(
        emitted_args(&effects, 1),
        Some(vec![OscType::String("quantize".into())]),
        "a toggle has no quantize, so the window's owner is told"
    );
    let statuses = host.statuses();
    let line = statuses
        .get(&1)
        .and_then(|s| s.lines().find(|l| l.kind == Kind::Note))
        .expect("a note");
    assert_eq!(line.widget, None, "a note is the window's");
    assert!(
        line.text.contains("did not take it"),
        "and it names what happened: {}",
        line.text
    );
}

/// **A bound value has a history too.** It leaves by the one road that
/// never passes through `emit`, which is why the bar used to go quiet for
/// the most direct control in the window.
#[test]
fn a_bound_widget_says_what_it_did() {
    let mut host = Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(1),
                OscType::String(
                    r#"{"type":"window","children":[
                            {"id":9,"type":"toggle","value":0,
                             "bind":["server","/node_set",1000,"gate"]}]}"#
                        .into(),
                ),
            ],
        }),
        from(),
    );
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    let toggle = placed_rect(&host, &ctx, 9);
    let effects = g.press(
        &mut host,
        &ctx,
        (toggle.x + 4.0) as f64,
        (toggle.y + toggle.h * 0.5) as f64,
    );
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, GestureEffect::Emit { .. })),
        "bound: nothing was reported to a script"
    );
    let statuses = host.statuses();
    let line = statuses.get(&1).and_then(|s| s.last()).expect("a line");
    assert_eq!(line.kind, Kind::Did);
    assert_eq!(line.widget, Some(9));
    assert_eq!(line.text, "value 1 (bound)");
}

/// **What a file dialog's own widgets report is no line of the window's**:
/// the host answers it and no owner hears it, while the window's widgets are
/// said as ever.
#[test]
fn a_file_dialog_s_own_widgets_say_nothing() {
    let mut host = barred_host();
    let dialog = r#"{"type":"window","children":[
        {"id":20,"type":"file_dialog","mode":"open","path":"/"},
        {"id":21,"type":"toggle","label":"Mute"}]}"#;
    host.define(
        1,
        crate::host::guidef::GuiNode::parse(dialog.as_bytes()).unwrap(),
    );
    let mut widgets = Vec::new();
    if let Some(tree) = host.window_def_mut(1) {
        tree.walk_mut(&mut |w| widgets.extend(w.id));
    }
    let before = host.statuses().get(&1).map_or(0, |s| s.len());
    let mut out = Vec::new();
    for id in widgets.into_iter().filter(|id| *id != 1 && *id != 21) {
        crate::host::gestures::effects::emit(&host, &mut out, 1, id, vec![OscType::Int(0)]);
    }
    assert!(out.len() > 5, "the dialog's widgets report");
    assert_eq!(host.statuses().get(&1).map_or(0, |s| s.len()), before);
    crate::host::gestures::effects::emit(&host, &mut out, 1, 21, vec![OscType::Int(0)]);
    assert_eq!(host.statuses().get(&1).map_or(0, |s| s.len()), before + 1);
}

/// **What the bar has no room for is read whole somewhere**: a refusal longer
/// than its place has a tip that says all of it, and its reason goes on in the
/// rows of the list a press opens.
#[test]
fn a_line_cut_by_the_bar_is_read_whole() {
    use crate::host::status::Part;
    let host = sectioned_host();
    let long = "Reverse: this acts on a stretch of time and what is selected is a \
                region of the spectrum, so select a stretch of time across every \
                frequency and ask for it again, or let go of the region selected";
    host.say(1, crate::host::status::Line::of_note("one", long.into()));
    let r = part_rect(&host, Part::History);
    let (x, y) = ((r.x + 4.0) as f64, (r.y + r.h * 0.5) as f64);
    let tip = host.status_tip(1, 800, 400, x, y).expect("on the bar");
    assert_eq!(tip.map(|t| t.text), Some(long.to_string()));
    let rows: Vec<String> = host.status_lines(1).into_iter().map(|e| e.label).collect();
    assert!(rows.len() > 2, "in more rows than lines: {rows:?}");
    assert_eq!(rows[2..].join(" "), long);
}

/// **A section says what it is under a resting pointer**, as a tool does:
/// its tip, and the part of the bar that names none says nothing.
#[test]
fn a_section_s_tip_is_its_own() {
    use crate::host::status::Part;
    let host = sectioned_host();
    let look = part_rect(&host, Part::Section(2));
    let at = |r: Rect| ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64);
    let (x, y) = at(look);
    let tip = host.status_tip(1, 800, 400, x, y).expect("on the bar");
    assert_eq!(tip.map(|t| t.text), Some("Restart".to_string()));
    let (x, y) = at(part_rect(&host, Part::History));
    assert_eq!(host.status_tip(1, 800, 400, x, y), Some(None));
    assert_eq!(
        host.status_tip(1, 800, 400, 10.0, 10.0),
        None,
        "off the bar"
    );
}

/// A pane and a dock's footer over it: window 1 the pane, with its own
/// sections and lines, and window 2 the footer, holding nothing but its bar.
fn footed_host() -> Host {
    let mut host = sectioned_host();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(2),
                OscType::String(
                    r#"{"type":"window","dock_edge":"bottom","status_items":[
                            {"key":"py","text":"Python | ready","dot":"success","side":"left"},
                            {"key":"theme","icon":"check","verb":"theme_toggle","tip":"Theme"}]}"#
                        .into(),
                ),
            ],
        }),
        from(),
    );
    host.set_status_away(1, true);
    host.set_status_voice(2, Some(1));
    host
}

/// **In a dock the bar is the footer's**: the pane carves none and its tree
/// gets the pixels, and the footer says what the pane would have -- its
/// lines and its sections, inside the footer's own at both ends.
#[test]
fn a_dock_s_footer_speaks_for_the_pane_with_the_keys() {
    let host = footed_host();
    assert_eq!(
        host.status_bar_rect(1, 800, 400),
        None,
        "the pane carves none"
    );
    assert_eq!(
        host.content_area(1, 800, 400),
        Rect::new(0.0, 0.0, 800.0, 400.0)
    );
    let keys: Vec<(i32, String)> = host
        .status_sections(2)
        .into_iter()
        .map(|(w, s)| (w, s.key))
        .collect();
    let keys: Vec<(i32, &str)> = keys.iter().map(|(w, k)| (*w, k.as_str())).collect();
    assert_eq!(
        keys,
        [
            (2, "py"),
            (1, "place"),
            (1, "rate"),
            (1, "restart"),
            (2, "theme")
        ],
        "the footer's at the edges, the pane's beside them"
    );
    let lines: Vec<String> = host.status_lines(2).into_iter().map(|e| e.label).collect();
    assert_eq!(lines, ["first line", "second line"], "the pane's lines");
    // a footer that holds nothing is as tall as its bar
    let (_, h) = host.window_dock_edge(2).expect("an edge");
    assert_eq!(h as f32, host.metrics.status_h.ceil());
    // ...and with no pane to speak for, it says its own alone
    let mut host = host;
    host.set_status_voice(2, None);
    assert_eq!(host.status_sections(2).len(), 2);
}

/// **A bar's height is a length**: the size role it names is as tall as the
/// table says, not the height of a window that says none.
#[test]
fn a_window_along_an_edge_is_as_tall_as_its_role() {
    let mut host = Host::new();
    let bar = r#"{"type":"window","dock_edge":"top","h":"bar_h","children":[
        {"id":2,"type":"label","text":"File"}]}"#;
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(bar.into())],
        }),
        from(),
    );
    let (_, h) = host.window_dock_edge(1).expect("an edge");
    assert_eq!(h, host.metrics.bar_h.round() as u32);
}

/// **A section of the pane's, pressed on the footer, is the pane's verb**:
/// performed on the pane's window, as its own section would be.
#[test]
fn a_pane_s_section_on_the_footer_performs_on_the_pane() {
    use crate::host::status::Part;
    let mut host = footed_host();
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(2, 800, 24);
    let (i, _) = host
        .status_sections(2)
        .iter()
        .enumerate()
        .find(|(_, (_, s))| s.key == "restart")
        .map(|(i, (w, s))| (i, (*w, s.clone())))
        .unwrap();
    let look = host
        .status_parts(2, 800, 24)
        .into_iter()
        .find(|(p, _)| *p == Part::Section(i))
        .map(|(_, r)| r)
        .expect("drawn");
    let effects = g.press(
        &mut host,
        &ctx,
        (look.x + look.w * 0.5) as f64,
        (look.y + look.h * 0.5) as f64,
    );
    assert!(
        effects.iter().any(|e| matches!(
            e,
            GestureEffect::Perform { window: 1, verb } if verb == "restart"
        )),
        "{effects:?}"
    );
}

/// **An element says its own on the bar**: a code view, the window's
/// `main`, says the caret's line and column, counted from one.
#[test]
fn a_code_view_says_its_line_and_column() {
    let mut host = Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(1),
                OscType::String(
                    r#"{"type":"window","main":5,"children":[
                            {"id":5,"type":"code","text":"one\ntwo"}]}"#
                        .into(),
                ),
            ],
        }),
        from(),
    );
    let said: Vec<(String, String)> = host
        .status_sections(1)
        .into_iter()
        .map(|(_, s)| (s.key, s.text))
        .collect();
    assert_eq!(said, [("caret".to_string(), "Ln 1, Col 1".to_string())]);
}

/// **The look is the host's, from any window**: a verb of it chooses light
/// or dark for every window, kept by the host and heard by no owner; the
/// switch turns from what is drawn, and the system's choice follows what the
/// platform says.
#[test]
fn the_look_is_chosen_from_any_window_and_kept() {
    use crate::host::graphics::controls::dark;
    let mut host = sectioned_host();
    let ctx = GestureCtx::new(1, 800, 400);
    let started_dark = dark(&host.theme);
    let effects = Gestures::default().command(&mut host, &ctx, "theme_toggle");
    assert_ne!(dark(&host.theme), started_dark, "the switch turned it");
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, GestureEffect::Emit { .. })),
        "no owner hears it"
    );
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, GestureEffect::Redraw(1))),
        "every window is drawn again"
    );
    Gestures::default().command(&mut host, &ctx, "theme_light");
    assert!(!dark(&host.theme));
    assert_eq!(
        host.remembered.host("look"),
        Some(serde_json::json!("light")),
        "kept by the host"
    );
    // the system's follows the platform, once it says
    Gestures::default().command(&mut host, &ctx, "theme_system");
    assert!(!dark(&host.theme), "nothing said yet: the look stays");
    assert_eq!(host.set_system_dark(true), vec![1]);
    assert!(dark(&host.theme));
}

/// **A menu's choices of the look show the one in force**, written by the
/// host as the list opens, and a pick of one is performed by the host
/// rather than reported as an owner's group.
#[test]
fn a_theme_menu_shows_and_picks_the_host_s_choice() {
    use crate::host::menu::EntryKind;
    use crate::host::popup::{Anchor, Owner, Stack};
    let mut host = sectioned_host();
    let ctx = GestureCtx::new(1, 800, 400);
    Gestures::default().command(&mut host, &ctx, "theme_dark");
    let entries = crate::host::menu::parse(&serde_json::json!([
        {"label": "Light", "verb": "theme_light"},
        {"label": "Dark", "verb": "theme_dark"},
        {"label": "System", "verb": "theme_system"}
    ]));
    let _ = host.open_popup(
        1,
        Stack::new(Owner::Context(9), entries, Anchor::At(10.0, 10.0), 1.0),
    );
    let on: Vec<bool> = host.popup(1).unwrap().levels[0]
        .entries
        .iter()
        .map(|e| matches!(e.kind, EntryKind::Radio { on: true, .. }))
        .collect();
    assert_eq!(on, [false, true, false]);
}

/// **What the server says moves the bars that say it**, once per change:
/// the same reply again draws nothing, and a host with no server asks it
/// nothing.
#[test]
fn the_server_s_reply_moves_the_bars_once() {
    let mut host = sectioned_host();
    let reply = vec![
        OscType::Int(40),
        OscType::Int(3),
        OscType::Int(2),
        OscType::Int(9),
        OscType::Float(2.0),
        OscType::Float(4.0),
        OscType::Double(48000.0),
        OscType::Double(48000.0),
        OscType::Int(0),
        OscType::Long(0),
    ];
    assert_eq!(
        host.heard_server(Player::Attached, &reply),
        vec![(1, false)],
        "the bar says it now, on its live layer"
    );
    assert!(
        host.heard_server(Player::Attached, &reply).is_empty(),
        "nothing moved"
    );
    assert!(!host.says_server(&[1]), "no server, nothing asked");
}

/// **A press on the server's section opens its figures over the bar**, a
/// list that is read, and a later reply says them again while it is open.
#[test]
fn a_press_on_the_server_opens_its_figures() {
    use crate::host::status::{Part, SERVER};
    let fake_server = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let leg = crate::host::ServerLeg::connect(fake_server.local_addr().unwrap()).unwrap();
    let mut host = Host::new().with_server(leg);
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(1),
                OscType::String(
                    r#"{"type":"window","children":[
                            {"id":9,"type":"toggle","label":"Mute","value":0}]}"#
                        .into(),
                ),
            ],
        }),
        from(),
    );
    let reply = |synths: i32| {
        vec![
            OscType::Int(40),
            OscType::Int(synths),
            OscType::Int(2),
            OscType::Int(9),
            OscType::Float(2.0),
            OscType::Float(4.0),
            OscType::Double(48000.0),
            OscType::Double(48000.0),
            OscType::Int(0),
            OscType::Long(0),
        ]
    };
    assert_eq!(
        host.heard_server(Player::Attached, &reply(3)),
        vec![(1, false)]
    );
    let i = host
        .status_sections(1)
        .iter()
        .position(|(_, s)| s.key == SERVER)
        .expect("the bar says the server");
    let rect = part_rect(&host, Part::Section(i));
    let (px, py) = ((rect.x + 4.0) as f64, (rect.y + rect.h * 0.5) as f64);
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 800, 400);
    g.press(&mut host, &ctx, px, py);
    g.release(&mut host, &ctx, px, py);
    let synths = |host: &Host| -> (String, Option<String>) {
        let stack = host.popup(1).expect("the figures opened");
        assert_eq!(stack.owner, crate::host::popup::Owner::Server);
        let row = &stack.levels[0].entries[0];
        (row.label.clone(), row.key.clone())
    };
    assert_eq!(synths(&host), ("Synths".into(), Some("3".into())));
    assert_eq!(
        host.heard_server(Player::Attached, &reply(5)),
        vec![(1, true)],
        "the open list is in the picture"
    );
    assert_eq!(
        synths(&host),
        ("Synths".into(), Some("5".into())),
        "said again while open"
    );
}

/// **A bar says the server its window plays on**: an application's the
/// applications' engine, attached server or none, and any other window's the
/// attached one; a dock's footer says the one of the pane it speaks for.
#[test]
fn a_bar_says_the_server_its_window_plays_on() {
    use crate::host::status::SERVER;
    struct Own;
    impl crate::host::seams::BusSource for Own {
        fn control(&self, _index: usize) -> f32 {
            0.0
        }
    }
    let fake_server = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let leg = crate::host::ServerLeg::connect(fake_server.local_addr().unwrap()).unwrap();
    let with_windows = |mut host: Host| {
        for id in [1, 2, 3] {
            host.handle_packet(
                OscPacket::Message(OscMessage {
                    addr: GUI_DEF.into(),
                    args: vec![
                        OscType::Int(id),
                        OscType::String(r#"{"type":"window","children":[]}"#.into()),
                    ],
                }),
                from(),
            );
        }
        host.window_sources.insert(2, std::sync::Arc::new(Own));
        host
    };
    let mut host = with_windows(Host::new().with_server(leg));
    let reply = |rate: f64| {
        let mut args = vec![OscType::Int(0); 4];
        args.extend([OscType::Float(2.0), OscType::Float(4.0)]);
        args.extend([OscType::Double(rate), OscType::Double(rate)]);
        args
    };
    let says = |host: &Host, id: i32| {
        (host.status_sections(id).into_iter())
            .find(|(_, s)| s.key == SERVER)
            .map(|(_, s)| s.text.split(" |").next().unwrap().to_string())
    };
    let mut moved = host.heard_server(Player::Attached, &reply(48_000.0));
    moved.sort_unstable();
    assert_eq!(moved, [(1, false), (3, false)], "the others stand");
    assert_eq!(says(&host, 2), None, "never the other server's figures");
    assert_eq!(
        host.heard_server(Player::Applications, &reply(96_000.0)),
        [(2, false)]
    );
    assert_eq!(says(&host, 1).as_deref(), Some("48 kHz"));
    assert_eq!(says(&host, 2).as_deref(), Some("96 kHz"));
    // the figures a press opens are the same server's
    let rate = |host: &Host, id: i32| {
        (host.server_rows(id).into_iter())
            .find(|e| e.label == "Sample rate")
            .and_then(|e| e.key)
    };
    assert_eq!(rate(&host, 1).as_deref(), Some("48000 Hz"));
    assert_eq!(rate(&host, 2).as_deref(), Some("96000 Hz"));
    // a footer speaking for the application's pane
    host.set_status_away(2, true);
    host.set_status_voice(3, Some(2));
    assert_eq!(says(&host, 3).as_deref(), Some("96 kHz"));
    host.set_status_voice(3, Some(1));
    assert_eq!(says(&host, 3).as_deref(), Some("48 kHz"));
    // and with no server attached an application's still says its engine
    let alone = with_windows(Host::new());
    assert!(alone.says_server(&[2]) && !alone.says_server(&[1]));
}

/// **An edit is said by what made it, over whatever was said before**: a
/// verb's by its label, the hand's own in words, and a refusal before either
/// is no longer the last thing said.
#[test]
fn every_edit_leaves_its_line() {
    let mut host = Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(1),
                OscType::String(
                    r#"{"type":"window","children":[
            {"id":70,"type":"multitrack","snap":0,"h":200,
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,1000,0,"",-1]}]}"#
                        .into(),
                ),
            ],
        }),
        from(),
    );
    let ctx = GestureCtx::new(1, 800, 400);
    let mut g = Gestures::default();
    let last = |host: &Host| {
        let statuses = host.statuses();
        let line = statuses.get(&1).and_then(|s| s.last()).expect("a line");
        (line.kind, line.text.clone())
    };
    let refuse = |host: &Host| host.say(1, crate::host::status::Line::of_reason(None, "no"));
    host.set_focused(70, true, &mut Vec::new());
    g.command(&mut host, &ctx, "select_all");
    refuse(&host);
    let effects = g.command(&mut host, &ctx, "delete");
    assert!(!emitted(&effects, 70).is_empty(), "{effects:?}");
    assert_eq!(last(&host), (Kind::Did, "Delete".into()));
    refuse(&host);
    let effects = g.context_command(&mut host, &ctx, 70, "add_track:1");
    assert!(!emitted(&effects, 70).is_empty(), "{effects:?}");
    assert_eq!(last(&host), (Kind::Did, "Add track".into()));
    refuse(&host);
    let marked = vec![
        OscType::String("markers".into()),
        OscType::Double(0.0),
        OscType::String("a".into()),
        OscType::String(String::new()),
    ];
    host.report(1, 70, marked, &mut Vec::new());
    assert_eq!(last(&host), (Kind::Did, "Markers edited".into()));
}

/// **An entry picked is said by what it says**, one verb standing under two:
/// a track put in a group and taken out of it, the first after the list the
/// group's name was picked in.
#[test]
fn an_entry_picked_is_said_by_its_own_words() {
    let mut host = Host::new();
    let tree = r#"{"type":"window","children":[
        {"id":70,"type":"multitrack","snap":0,"h":300,"sample_rate":48000,
         "tracks":["g","Drums",80,1, "a","Kick",80,1, "b","Voice",80,1],
         "folders":["a","g"],
         "clips":["one","a",0,1000,0,"",-1]}]}"#;
    let msg = OscMessage {
        addr: GUI_DEF.into(),
        args: vec![OscType::Int(1), OscType::String(tree.into())],
    };
    host.handle_packet(OscPacket::Message(msg), from());
    let ctx = GestureCtx::new(1, 800, 400);
    let said = |host: &Host| {
        let statuses = host.statuses();
        let line = statuses.get(&1).and_then(|s| s.last()).expect("a line");
        line.text.clone()
    };
    // the menu of the track called `label`, its header found by what its
    // menu offers, and the entry `path` leads to clicked in it
    let pick = |host: &mut Host, path: &[&str]| {
        for y in (10..300).step_by(10) {
            let mut g = Gestures::default();
            if g.context(host, &ctx, 12.0, f64::from(y)).is_none() {
                continue;
            }
            for (level, label) in path.iter().enumerate() {
                let stack = host.popup(1).expect("open");
                let entries = &stack.levels.get(level).expect("the list").entries;
                let Some(row) = entries.iter().position(|e| e.label == *label && e.enabled) else {
                    break;
                };
                let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
                let r = placed[level].rows[row];
                let (x, y) = (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5));
                g.press(host, &ctx, x, y);
                g.release(host, &ctx, x, y);
            }
            if host.popup(1).is_none() {
                return;
            }
            host.close_popup(1);
        }
        panic!("no track offers {path:?}");
    };
    pick(&mut host, &["Take Out of Drums"]);
    assert_eq!(said(&host), "Take Out of Drums");
    pick(&mut host, &["Put in Group", "Drums"]);
    assert_eq!(said(&host), "Put in Group: Drums");
}

/// **A verb that changes only the window is said too**, over a refusal: it
/// reports nothing, and is no less the last thing done.
#[test]
fn a_verb_with_nothing_to_report_is_said() {
    let def = r#"{"type":"window","w":800,"h":300,"menu":[
        {"label":"View","menu":[{"label":"Compact Tracks","verb":"compact_tracks"}]}],
        "main": 60, "children":[{"id":60,"type":"multitrack","tracks":["a","A",100,1]}]}"#;
    let mut host = host_from(def);
    host.say(1, crate::host::status::Line::of_reason(None, "no"));
    let ctx = GestureCtx::new(1, 800, 300);
    Gestures::default().command(&mut host, &ctx, "compact_tracks");
    let last = |host: &Host| host.statuses().get(&1)?.last().map(|l| l.text.clone());
    assert_eq!(last(&host).as_deref(), Some("Compact Tracks"));
}

/// **A marker's verb is said by the name its menu gives it**, from the
/// ruler's strip and from the list of its markers.
#[test]
fn a_markers_verb_is_said_as_its_menu_names_it() {
    use crate::host::markers;
    let line = |verb: &str| {
        let args = [OscType::String("markers".into())];
        let none = serde_json::Map::new();
        let verb = Performing {
            verb: verb.to_string(),
            picked: None,
        };
        crate::host::status::Line::of_edit(60, &verb, &none, &args).map(|l| l.text)
    };
    let entries = markers::menu(0, 0.0);
    let labels: Vec<_> = entries.iter().map(|e| e.label.clone()).collect();
    assert_eq!(labels[1], "Remove Marker");
    for entry in &entries {
        let verb = entry.verb.as_deref().expect("a verb");
        assert_eq!(line(verb).as_ref(), Some(&entry.label));
    }
    let several = markers::entry(markers::REMOVE_LISTED, "");
    assert_eq!(line(markers::REMOVE_LISTED), Some(several.label));
}

/// **A verb with nothing held to act on is refused with why**, and never
/// said as done: the window's reading of it is what says it, once nothing it
/// was offered to took it.
#[test]
fn a_verb_with_nothing_held_is_refused() {
    let mut host = host_from(
        r#"{"type":"window","children":[{"id":70,"type":"multitrack","h":200,
             "tracks":["one", "", 120, 1],"clips":["a","one",0,1000,0,"",-1]}]}"#,
    );
    let split = clausters_editing::verbs::find(clausters_editing::verbs::WINDOW, "split");
    let target = clausters_editing::verbs::ActionTarget::Window;
    let mut state = clausters_editing::verbs::ActionState::new(&split.expect("a verb"), target);
    state.refuse_unheld("no box is held");
    let reading = serde_json::json!({ "split": state }).to_string();
    set_prop(&mut host, 1, "actions", &reading);
    assert!(!host.window_def(1).expect("a window").actions.is_empty());
    let ctx = GestureCtx::new(1, 800, 400);
    let effects = Gestures::default().command(&mut host, &ctx, "split");
    assert!(emitted(&effects, 1).is_empty(), "{effects:?}");
    let statuses = host.statuses();
    let line = statuses.get(&1).and_then(|s| s.last()).expect("a line");
    assert_eq!(line.kind, Kind::Refused);
    assert!(
        line.text.ends_with("Split: no box is held"),
        "{}",
        line.text
    );
}
