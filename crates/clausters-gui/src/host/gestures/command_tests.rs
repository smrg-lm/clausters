//! **Commands**: a tool's verb, a menu entry's, and an element's own context
//! menu -- each performed as the key bound to it would be, on the view the
//! window's focus or its `main` names.

use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

use clausters_editing::verbs::ActionTarget;

use super::super::Host;
use super::super::interact;
use super::super::menu::{Entry, EntryKind};
use super::super::popup::Owner;
use super::super::protocol::{ClientId, GUI_DEF};
use super::super::widget::WidgetKind;
use super::super::widget::element::Key;
use super::*;
use clausters_gui_draw::rect::Rect;

fn host_from(json: &str) -> Host {
    let mut host = Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(json.into())],
        }),
        client(),
    );
    host
}

/// Who defines the windows here, and answers for them.
fn client() -> ClientId {
    ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )))
}

fn ctx() -> GestureCtx {
    GestureCtx::new(1, 800, 400)
}

fn rect_of(host: &Host, ctx: &GestureCtx, id: i32) -> Rect {
    host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)
        .unwrap()
        .iter()
        .find(|p| p.widget.id == Some(id))
        .expect("the widget is placed")
        .rect
}

fn mid(r: Rect) -> (f64, f64) {
    ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64)
}

fn click(
    g: &mut Gestures,
    host: &mut Host,
    ctx: &GestureCtx,
    at: (f64, f64),
) -> Vec<GestureEffect> {
    let mut out = g.press(host, ctx, at.0, at.1);
    out.extend(g.release(host, ctx, at.0, at.1));
    out
}

fn emitted(effects: &[GestureEffect]) -> Vec<(i32, Vec<OscType>)> {
    effects
        .iter()
        .filter_map(|e| match e {
            GestureEffect::Emit {
                widget_id, args, ..
            } => Some((*widget_id, args.clone())),
            _ => None,
        })
        .collect()
}

fn selected_notes(host: &Host, id: i32) -> Vec<usize> {
    let WidgetKind::Custom(el) = &host.window_def(1).unwrap().find(id).unwrap().kind else {
        panic!("not an element")
    };
    el.as_any()
        .and_then(|a| a.downcast_ref::<crate::host::elements::notes::Notes>())
        .expect("a roll")
        .selected()
        .to_vec()
}

/// A roll the window names as its `main` view, a tool beside it, and a bar.
const ROLL: &str = r#"{"type":"window","margin":0,"flow":"col","main":90,
    "menu":[{"label":"Edit","menu":[{"label":"Select all","verb":"select_all"},
                                    {"label":"Save","verb":"save"}]}],
    "children":[
      {"id":5,"type":"button","flat":true,"verb":"select_all","label":"All"},
      {"id":90,"type":"notes","min":48.0,"max":72.0,"weight":1,
       "notes":[0.0,400.0,60.0,100,0, 6000.0,400.0,61.0,100,0]}]}"#;

/// **A tool performs its verb on the window's `main` view**, before a hand
/// has been in it, and says nothing of its own: no press, no click, and the
/// focus is not taken from what the tool acts on.
#[test]
fn a_tool_performs_its_verb_on_the_window_s_main_view() {
    let mut host = host_from(ROLL);
    let mut g = Gestures::default();
    let ctx = ctx();
    assert!(selected_notes(&host, 90).is_empty());
    let at = mid(rect_of(&host, &ctx, 5));
    let effects = click(&mut g, &mut host, &ctx, at);
    assert_eq!(selected_notes(&host, 90), vec![0, 1], "every note, held");
    assert!(
        emitted(&effects).iter().all(|(id, _)| *id != 5),
        "a tool reports nothing of its own: {effects:?}"
    );
    assert_ne!(host.focused(), Some((1, 5)), "a tool takes no focus");
}

/// ...and a press on it leaves the focus where it was: what it acts on is
/// what the focus is on.
#[test]
fn a_press_on_a_tool_leaves_the_focus_where_it_was() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","children":[
            {"id":5,"type":"button","flat":true,"verb":"select_all","label":"All"},
            {"id":6,"type":"text","h":32}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 6));
    click(&mut g, &mut host, &ctx, at);
    let focused = host.focused();
    assert_eq!(focused, Some((1, 6)));
    let at = mid(rect_of(&host, &ctx, 5));
    click(&mut g, &mut host, &ctx, at);
    assert_eq!(host.focused(), focused);
}

/// **Ctrl+wheel over code is the size of the text**, as Ctrl+plus is: the
/// code does not scroll, and the window's owner is told `zoom_in` for a
/// notch up and `zoom_out` for one down. A touchpad's small deltas gather
/// into a step rather than making one each.
#[test]
fn ctrl_and_the_wheel_over_code_size_its_text() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","children":[
            {"id":5,"type":"code","h":200,"text":"a\nb\nc"}]}"#,
    );
    let mut g = Gestures::default();
    let mut ctx = ctx();
    ctx.ctrl = true;
    let (x, y) = mid(rect_of(&host, &ctx, 5));
    let verbs = |effects: &[GestureEffect]| -> Vec<String> {
        emitted(effects)
            .into_iter()
            .filter_map(|(_, args)| match args.first() {
                Some(OscType::String(s)) => Some(s.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(verbs(&g.wheel(&mut host, &ctx, x, y, 1.0)), ["zoom_in"]);
    assert_eq!(verbs(&g.wheel(&mut host, &ctx, x, y, -1.0)), ["zoom_out"]);
    // a touchpad: a fifth of a notch at a time
    let steps: Vec<Vec<String>> = (0..4)
        .map(|_| verbs(&g.wheel(&mut host, &ctx, x, y, 0.2)))
        .collect();
    assert_eq!(
        steps.iter().filter(|v| !v.is_empty()).count(),
        1,
        "{steps:?}"
    );
}

/// **A window whose text has no size is asked for none**: Ctrl and the wheel
/// over one that publishes its actions, without the size's among them, does
/// nothing and says nothing.
#[test]
fn ctrl_and_the_wheel_ask_no_verb_the_window_has_not() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"actions":{
            "open":{"kind":"command","target":{"kind":"window"},"enabled":true}},"children":[
            {"id":5,"type":"label","text":"No file open"}]}"#,
    );
    let mut g = Gestures::default();
    let mut ctx = ctx();
    ctx.ctrl = true;
    let (x, y) = mid(rect_of(&host, &ctx, 5));
    assert!(host.has_no_verb(1, "zoom_in", &host.clipboard));
    assert!(emitted(&g.wheel(&mut host, &ctx, x, y, 1.0)).is_empty());
    assert!(host.statuses().get(&1).is_none_or(|s| s.last().is_none()));
}

/// **A window's header is its element's strip**: the post window's tools
/// stand in a band along the window's top, the post laid out under it, and
/// a press on the clear tool there reaches the post -- which clears and
/// says so.
#[test]
fn a_press_in_the_header_reaches_the_element_whose_strip_it_is() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"header":5,"children":[
            {"id":5,"type":"post","tools":1}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let header = host
        .header_place(1, ctx.fb_w, ctx.fb_h)
        .expect("the window has a header");
    assert_eq!(header.id, 5);
    assert_eq!(
        rect_of(&host, &ctx, 5).y,
        header.band.h,
        "the post under it"
    );
    // the clear tool is the strip's first, at its start
    let at = (
        f64::from(header.slot.x + 4.0),
        f64::from(header.slot.y + header.slot.h * 0.5),
    );
    let effects = click(&mut g, &mut host, &ctx, at);
    assert!(
        emitted(&effects)
            .iter()
            .any(|(id, args)| *id == 5 && args.first() == Some(&OscType::String("clear".into()))),
        "{effects:?}"
    );
}

/// **What a header does is its window's entries too**, for its panel's menu:
/// one picked there is performed by the element whose strip it is, and
/// reported as a press on the tool is; what it no longer offers does nothing.
#[test]
fn an_entry_of_a_header_is_performed_by_its_element() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"header":5,"children":[
            {"id":5,"type":"post","tools":1,"out":"a line"}]}"#,
    );
    let ctx = ctx();
    let labels = |host: &Host| -> Vec<(String, bool)> {
        let entries = host.header_entries(1);
        let state = |e: &Entry| e.kind == EntryKind::Check(true);
        entries
            .iter()
            .map(|e| (e.label.clone(), state(e)))
            .collect()
    };
    let told = |effects: &[GestureEffect], tag: &str| {
        (emitted(effects).iter())
            .any(|(id, args)| *id == 5 && args.first() == Some(&OscType::String(tag.into())))
    };
    assert_eq!(
        labels(&host),
        [
            ("Clear".to_string(), false),
            ("Autoscroll".to_string(), true)
        ]
    );
    let effects = header_command(&mut host, &ctx, "autoscroll");
    assert!(told(&effects, "autoscroll"), "{effects:?}");
    assert!(!labels(&host)[1].1, "read when the menu opens");
    let effects = header_command(&mut host, &ctx, "clear");
    assert!(told(&effects, "clear"), "{effects:?}");
    assert!(header_command(&mut host, &ctx, "close").is_empty());
    let plain = host_from(r#"{"type":"window","children":[{"id":5,"type":"post"}]}"#);
    assert!(
        plain.header_entries(1).is_empty(),
        "a window with no header"
    );
}

/// **The ring shows where the keyboard moved the focus, not where a hand
/// put it**: a press focuses a field with no ring, Tab rings the next stop,
/// and the next press hides it again.
#[test]
fn the_focus_ring_shows_after_tab_and_not_after_a_press() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","children":[
            {"id":5,"type":"text","h":32},
            {"id":6,"type":"text","h":32}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 5));
    click(&mut g, &mut host, &ctx, at);
    assert_eq!(host.focused(), Some((1, 5)));
    assert_eq!(host.focus_ring(1), None, "no ring after a press");
    g.press_key(&mut host, &ctx, Key::Tab, None);
    assert_eq!(host.focus_ring(1), Some(6), "the ring after Tab");
    let at = mid(rect_of(&host, &ctx, 5));
    click(&mut g, &mut host, &ctx, at);
    assert_eq!(host.focus_ring(1), None, "and gone at the next press");
}

/// A combobox picked by hand keeps the keys off it the same way, and Tab still
/// reaches it: a space bar after a pick plays instead of opening its list.
#[test]
fn a_press_on_a_combobox_leaves_the_focus_and_tab_reaches_it() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","children":[
            {"id":5,"type":"choice","options":["a","b"]},
            {"id":6,"type":"text","h":32}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 6));
    click(&mut g, &mut host, &ctx, at);
    let focused = host.focused();
    assert_eq!(focused, Some((1, 6)));
    let at = mid(rect_of(&host, &ctx, 5));
    click(&mut g, &mut host, &ctx, at);
    assert_eq!(host.focused(), focused);
    assert!(super::focus::ring(&host, &ctx).contains(&5));
}

/// **A button and a checkbox keep the keys in a dialog and leave them in a
/// panel**, where the space bar is the window's: a press again would do again
/// what the hand did once. What a field was typing is given first, and Tab
/// reaches them in both.
#[test]
fn a_press_on_a_button_keeps_the_keys_in_a_dialog_alone() {
    let controls = r#"{"id":5,"type":"button","label":"Remove"},
        {"id":6,"type":"toggle","label":"Safe"},
        {"id":7,"type":"number","h":32,"value":1}"#;
    let mut host = host_from(&format!(
        r#"{{"type":"window","margin":0,"flow":"col","children":[{controls}]}}"#
    ));
    let mut g = Gestures::default();
    let ctx = ctx();
    for id in [5, 6] {
        let at = mid(rect_of(&host, &ctx, id));
        click(&mut g, &mut host, &ctx, at);
        assert_eq!(host.focused(), None, "{id}: left to the window");
        assert!(super::focus::ring(&host, &ctx).contains(&id));
    }
    let at = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, at);
    assert_eq!(host.focused(), Some((1, 7)));
    let at = mid(rect_of(&host, &ctx, 5));
    click(&mut g, &mut host, &ctx, at);
    assert_eq!(host.focused(), None, "the field gave what it held");

    let mut host = host_from(&format!(
        r#"{{"type":"window","margin":0,"children":[
            {{"id":4,"type":"layout","modal":true,"flow":"col","children":[{controls}]}}]}}"#
    ));
    for id in [5, 6] {
        let at = mid(rect_of(&host, &ctx, id));
        click(&mut g, &mut host, &ctx, at);
        assert_eq!(host.focused(), Some((1, id)), "a form's");
    }
}

/// **A note its owner refuses is gone with the answer**, though the report
/// of the selection that followed it is not answered yet: that one is no edit,
/// and what the owner states is how things are.
#[test]
fn a_note_refused_is_gone_while_the_selection_waits_for_its_answer() {
    use crate::host::protocol::{GUI_ACK, GUI_SET};
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","answers":true,"children":[
            {"id":90,"type":"notes","min":48.0,"max":72.0,"weight":1,"tell_marks":true,"tool":"draw",
             "notes":[0.0,400.0,50.0,100,0],"note_ids":[7]}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let notes = |host: &Host| {
        let WidgetKind::Custom(el) = &host.window_def(1).unwrap().find(90).unwrap().kind else {
            panic!("not an element")
        };
        let roll = el
            .as_any()
            .and_then(|a| a.downcast_ref::<crate::host::elements::notes::Notes>());
        roll.expect("a roll").drawn_notes().len()
    };
    let at = mid(rect_of(&host, &ctx, 90));
    let effects = click(&mut g, &mut host, &ctx, at);
    assert_eq!(notes(&host), 2, "drawn as the hand made it");
    let seqs: Vec<(i32, OscType)> = effects
        .iter()
        .filter_map(|e| match e {
            GestureEffect::Emit { seq, args, .. } => Some((*seq, args[0].clone())),
            _ => None,
        })
        .collect();
    let of = |tag: &str| {
        let said = seqs.iter().find(|(_, t)| *t == OscType::String(tag.into()));
        said.expect("reported").0
    };
    assert!(of("notes") < of("marked"), "{seqs:?}");
    let mut say = |addr: &str, args: Vec<OscType>| {
        let msg = OscMessage {
            addr: addr.into(),
            args,
        };
        host.handle_packet(OscPacket::Message(msg), client());
    };
    let refused = OscType::String("two notes overlap".into());
    let ack = vec![OscType::Int(of("notes")), OscType::Int(1)];
    say(GUI_ACK, [ack, vec![refused]].concat());
    let stated = OscType::String("[0.0, 400.0, 50.0, 100, 0]".into());
    say(
        GUI_SET,
        vec![OscType::Int(90), OscType::String("notes".into()), stated],
    );
    say(GUI_ACK, vec![OscType::Int(of("marked")), OscType::Int(1)]);
    assert_eq!(notes(&host), 1, "as its owner has it");
}

/// **A bar entry is its verb performed**, the way its key performs it: Select
/// all holds every note and reports no pick. A verb the host does not perform
/// is still the owner's, reported as the pick it always was.
#[test]
fn a_bar_entry_is_its_verb_performed() {
    let mut host = host_from(ROLL);
    let mut g = Gestures::default();
    let ctx = ctx();
    let band = host.menu_bar_rect(1, ctx.fb_w, ctx.fb_h).unwrap();
    let title = {
        let tree = host.window_def(1).unwrap();
        crate::host::menubar::titles(
            crate::host::menubar::entries(tree).unwrap(),
            band,
            host.metrics_for(1),
        )[0]
        .1
    };
    click(&mut g, &mut host, &ctx, mid(title));
    let rows = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap()[0]
        .rows
        .clone();
    let effects = click(&mut g, &mut host, &ctx, mid(rows[0]));
    assert_eq!(selected_notes(&host, 90), vec![0, 1]);
    assert!(
        emitted(&effects)
            .iter()
            .all(|(_, args)| args.first() != Some(&OscType::String("menu".into()))),
        "performed, not reported: {effects:?}"
    );
    click(&mut g, &mut host, &ctx, mid(title));
    let rows = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap()[0]
        .rows
        .clone();
    let effects = click(&mut g, &mut host, &ctx, mid(rows[1]));
    assert!(
        emitted(&effects).contains(&(
            1,
            vec![
                OscType::String("menu".into()),
                OscType::String("save".into())
            ]
        )),
        "the owner's verb, reported: {effects:?}"
    );
}

/// A multitrack whose one track has two curves, one of them shown.
const STACK: &str = r#"{"type":"window","margin":0,"flow":"col","children":[
    {"id":70,"type":"multitrack","link":9,"snap":0,"h":300,"sample_rate":48000,
     "tracks":["10", "bass", 120, 1],
     "curves":["31","10","gain",0,1,40, "32","10","pan",0,1,40],
     "targets":["31","gain","32","pan"],
     "hidden":"32",
     "clips":["a","10",0,1000,0,"",-1, "b","10",4000,1000,0,"",-1]}]}"#;

/// **The context menu over a track lists its curves**, each a check that
/// shows or hides that one alone: the picture moves at once and the owner is
/// told in a `shown` report.
#[test]
fn a_track_s_context_menu_shows_its_curves_one_at_a_time() {
    let mut host = host_from(STACK);
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = ctx();
    let rect = rect_of(&host, &ctx, 70);
    let at = (f64::from(rect.x + rect.w * 0.5), f64::from(rect.y) + 30.0);
    g.context(&mut host, &ctx, at.0, at.1).expect("a menu");
    let stack = host.popup(1).unwrap();
    assert_eq!(stack.owner, Owner::Own(70));
    let labels: Vec<&str> = stack.levels[0]
        .entries
        .iter()
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "Rename",
            "New Track",
            "New Notes Track",
            "New Group",
            "New Folder",
            "",
            "Volume",
            "Pan",
            "Active Curves",
            "Remove Curve",
            "Add Width Curve",
            "Add Mute Curve"
        ],
        "the track's own entries, and nothing that is not about it"
    );
    assert!(stack.levels[0].entries[6].marked(), "gain is shown");
    assert!(!stack.levels[0].entries[7].marked(), "pan is not");
    let rows = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap()[0]
        .rows
        .clone();
    let effects = click(&mut g, &mut host, &ctx, mid(rows[7]));
    assert!(host.popup(1).is_none());
    assert!(
        emitted(&effects).contains(&(
            70,
            vec![
                OscType::String("shown".into()),
                OscType::String("32".into()),
                OscType::Int(1)
            ]
        )),
        "{effects:?}"
    );
    // ...and the menu opened again says so
    g.context(&mut host, &ctx, at.0, at.1).expect("a menu");
    assert!(host.popup(1).unwrap().levels[0].entries[7].marked());
}

/// **Over a clip, the clip's own curves**, in a list of their own -- and a
/// clip with none says so there, in a line nothing picks.
#[test]
fn a_clip_s_context_menu_names_its_own_curves() {
    let mut host = host_from(STACK);
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = ctx();
    let rect = rect_of(&host, &ctx, 70);
    let indent = interact::hit(
        &host,
        1,
        800,
        400,
        f64::from(rect.x) + 5.0,
        f64::from(rect.y) + 5.0,
        &|_, _| 1,
    )
    .map(|h| h.indent)
    .unwrap();
    // the clip stands at the start of the body
    let at = (f64::from(rect.x + indent) + 3.0, f64::from(rect.y) + 30.0);
    g.context(&mut host, &ctx, at.0, at.1).expect("a menu");
    let first = &host.popup(1).unwrap().levels[0].entries[0];
    assert_eq!(first.label, "Curves");
    let curves = first.submenu().expect("a list of its own");
    assert_eq!(curves[0].label, "No clip automation");
    assert!(!curves[0].pickable());
}

/// **A box dragged past the end lengthens the axis there and then**: the
/// multitrack reaches further, and the group's extent follows while the hand
/// is still down -- so the edge scroll carries on past the old end, and a zoom
/// out afterwards reaches the box. An owner that answers the drag with an
/// acknowledgement alone sends no set that would do it later.
#[test]
fn a_box_dragged_past_the_end_lengthens_the_axis() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","children":[
            {"id":70,"type":"multitrack","link":9,"snap":0,"h":300,"sample_rate":48000,
             "tracks":["10", "one", 120, 1],
             "clips":["a","10",0,48000,0,"",-1, "b","10",96000,48000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let mut g = Gestures::default();
    let ctx = ctx();
    let before = host.timelines().total_of(70);
    assert_eq!(before, 144_000);
    let rect = rect_of(&host, &ctx, 70);
    // the second box, at two thirds of the axis, pulled to the right edge
    let y = f64::from(rect.y) + 30.0;
    let indent = interact::hit(&host, 1, 800, 400, f64::from(rect.x) + 5.0, y, &|_, _| 1)
        .map(|h| h.indent)
        .unwrap();
    let body_x = |frac: f32| f64::from(rect.x + indent + (rect.w - indent) * frac);
    g.press(&mut host, &ctx, body_x(0.8), y);
    g.drag_to(&mut host, &ctx, body_x(0.9), y);
    g.drag_to(&mut host, &ctx, body_x(0.99), y);
    let during = host.timelines().total_of(70);
    assert!(during > before, "the axis follows the box: {during}");
    g.release(&mut host, &ctx, body_x(0.99), y);
    assert!(host.timelines().total_of(70) > before);
}

/// **A paste asked for by a verb is answered once it is made**: where the
/// platform gives its text later (a page), the front performs the verb twice,
/// and the asker hears after the second. A paste no script asked for answers
/// nobody.
#[test]
fn a_verb_whose_paste_waits_for_the_platforms_text_is_answered_when_it_is_made() {
    use super::super::HostEffect;
    struct Later;
    impl crate::host::clipboard::SystemClipboard for Later {
        fn read_text(&mut self) -> Option<String> {
            Some("text".into())
        }
        fn write_text(&mut self, _: &str) {}
        fn reads_later(&mut self) -> bool {
            true
        }
    }
    let mut host = host_from(ROLL);
    host.clipboard.attach(Box::new(Later));
    let from = ClientId::Web(0);
    let answers = |host: &mut Host| {
        let sent = std::mem::take(&mut host.pending_effects);
        let performed = |effect: &HostEffect| matches!(effect, HostEffect::Send { msg, .. } if msg.addr == crate::host::GUI_PERFORMED);
        sent.iter().filter(|effect| performed(effect)).count()
    };
    let perform = |host: &mut Host| {
        Gestures::default().command(host, &ctx(), "paste");
    };
    host.hear(1, "paste", from);
    perform(&mut host);
    host.performed(1);
    assert_eq!(answers(&mut host), 0, "its text is on the way");
    assert_eq!(host.clipboard.take_ask(), Some((1, "paste".into())));
    host.clipboard.mark_fresh();
    perform(&mut host);
    host.paste_landed(1);
    assert_eq!(answers(&mut host), 1, "made, and said once");

    // a hand's paste waits the same way, and holds no script's answer
    perform(&mut host);
    host.clipboard.mark_fresh();
    perform(&mut host);
    host.hear(1, "select_all", from);
    host.paste_landed(1);
    assert_eq!(answers(&mut host), 0, "another step's answer is its own");
    host.performed(1);
    assert_eq!(answers(&mut host), 1);
}

/// **A client's `/gui_verb` is the tool's verb with no tool**: the host checks
/// the window and hands the verb to the front, and the front performs it
/// through the same dispatch -- here, every note of the `main` roll held, as
/// the tool above holds them.
#[test]
fn a_verb_a_client_asks_for_is_the_one_a_tool_performs() {
    use super::super::HostEffect;
    use super::super::protocol::GUI_VERB;
    let mut host = host_from(ROLL);
    let from = ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )));
    let asked = |host: &mut Host, window: i32, verb: &str| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_VERB.into(),
                args: vec![OscType::Int(window), OscType::String(verb.into())],
            }),
            from,
        )
    };
    // a window that is not there is no one to ask, and the asker is told
    let missing = asked(&mut host, 99, "select_all");
    let [HostEffect::Reply(reply)] = &missing[..] else {
        panic!("the asker is answered: {missing:?}");
    };
    assert_eq!(reply.addr, crate::host::GUI_PERFORMED);
    assert_eq!(
        reply.args.get(2),
        Some(&OscType::String("no such window".into()))
    );
    let effects = asked(&mut host, 1, "select_all");
    let [HostEffect::Perform { window, verb, .. }] = &effects[..] else {
        panic!("the front is asked to perform it: {effects:?}");
    };
    assert_eq!((*window, verb.as_str()), (1, "select_all"));

    let ctx = ctx();
    Gestures::default().command(&mut host, &ctx, verb);
    assert_eq!(selected_notes(&host, 90), vec![0, 1], "every note, held");

    // a verb the host does not perform is the window's owner's, told as the
    // window would tell it
    let effects = Gestures::default().command(&mut host, &ctx, "make_coffee");
    assert!(
        emitted(&effects).iter().any(|(_, args)| args
            .iter()
            .any(|a| matches!(a, OscType::String(s) if s == "make_coffee"))),
        "the owner is told: {effects:?}"
    );
}

/// Writes a window's `actions` prop as its owner would, over the wire.
fn publish_actions(host: &mut Host, actions: serde_json::Value) {
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: super::super::protocol::GUI_SET.into(),
            args: vec![
                OscType::Int(1),
                OscType::String("actions".into()),
                OscType::String(actions.to_string()),
            ],
        }),
        ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            9000,
        ))),
    );
}

/// An action reading of `kind` over the document, available.
fn reading(kind: &str) -> serde_json::Value {
    serde_json::json!({"kind": kind, "enabled": true,
        "target": {"kind": "document", "member": 0, "object": 1}})
}

/// **A verb that names what it acts on reads its own state**, `verb:`, where
/// the owner gives one, and the verb's own where it does not.
#[test]
fn a_verb_that_names_its_subject_reads_the_state_given_for_it() {
    let mut host = host_from(ROLL);
    let mut refused = reading("command");
    refused["enabled"] = false.into();
    refused["reason"] = "no box is held".into();
    publish_actions(
        &mut host,
        serde_json::json!({"freeze": refused, "freeze:": reading("command"), "glue": refused}),
    );
    let enabled = |name: &str| host.action_state(1, name, &host.clipboard).unwrap().enabled;
    assert!(!enabled("freeze") && enabled("freeze:12"));
    assert!(!enabled("glue:12"));
}

/// **What is not the window's at all stays off its key sheet**, where what it
/// cannot do just now stays on: a key still says why for both.
#[test]
fn a_key_sheet_leaves_out_what_a_window_does_not_do() {
    let mut host = host_from(ROLL);
    let mut absent = reading("command");
    absent["enabled"] = false.into();
    absent["reason"] = "a page has no grid".into();
    absent["absent"] = true.into();
    let mut later = reading("command");
    later["enabled"] = false.into();
    later["reason"] = "there is nothing to undo".into();
    publish_actions(
        &mut host,
        serde_json::json!({"split": absent, "undo": later, "keys": reading("command")}),
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    g.press_key(&mut host, &ctx, Key::F(1), None).unwrap();
    let stack = host.popup(1).expect("the sheet is up");
    let labels: Vec<&str> = stack.levels[0]
        .entries
        .iter()
        .map(|e| e.label.as_str())
        .collect();
    assert!(!labels.contains(&"Split"), "{labels:?}");
    assert!(labels.contains(&"Undo"), "{labels:?}");
    assert!(host.lists(1, "undo") && !host.lists(1, "split"));
    assert!(host.offers(1, "split"), "a key still says why");
}

/// **A name an application's window has no verb for is said, not passed
/// on**: a window that publishes its actions answers those and no other, so
/// a script's `/gui_verb` naming none of them is refused on the status bar
/// instead of reaching an owner that would do nothing with it. A verb it
/// has still reaches the owner.
#[test]
fn a_name_an_application_s_window_has_no_verb_for_is_said() {
    let mut host = host_from(ROLL);
    publish_actions(
        &mut host,
        serde_json::json!({"toggle_panel": reading("toggle")}),
    );
    let ctx = ctx();
    let effects = Gestures::default().command(&mut host, &ctx, "show_nothing");
    assert!(
        emitted(&effects).is_empty(),
        "the owner is not told: {effects:?}"
    );
    assert!(
        said(&host)
            .iter()
            .any(|l| l.contains("show_nothing") && l.contains("no such verb")),
        "{:?}",
        said(&host)
    );
    let effects = Gestures::default().command(&mut host, &ctx, "toggle_panel:spectrogram_settings");
    assert!(
        emitted(&effects).iter().any(|(_, args)| args
            .iter()
            .any(|a| matches!(a, OscType::String(s) if s == "toggle_panel:spectrogram_settings"))),
        "a verb it has reaches the owner, its argument with it: {effects:?}"
    );
}

/// **An action that cannot be taken is refused alike** from a tool, a
/// client's command and a key, its entry is disabled, and the same verb runs
/// from all three once the owner says it can.
#[test]
fn an_unavailable_action_is_refused_by_a_tool_a_command_and_a_key() {
    let mut host = host_from(ROLL);
    let mut refused = reading("command");
    refused["enabled"] = false.into();
    refused["reason"] = "the file has pending work".into();
    publish_actions(&mut host, serde_json::json!({ "select_all": refused }));
    let mut gestures = Gestures::default();
    let mut ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 5));
    click(&mut gestures, &mut host, &ctx, at);
    gestures.command(&mut host, &ctx, "select_all");
    ctx.ctrl = true;
    gestures.press_key(&mut host, &ctx, Key::Char('a'), None);
    assert!(selected_notes(&host, 90).is_empty(), "nothing was selected");
    assert_eq!(
        said(&host).last().map(String::as_str),
        Some("refused: Select all: the file has pending work"),
        "and the refusal is said, with its reason"
    );
    let mut entries = host.window_def(1).unwrap().menu.clone().unwrap();
    host.action_entries(1, &mut entries);
    assert_eq!(
        crate::host::menu::find_verb(&entries, "select_all"),
        Some((vec![0, 0], false))
    );
    publish_actions(
        &mut host,
        serde_json::json!({ "select_all": reading("command") }),
    );
    gestures.press_key(&mut host, &ctx, Key::Char('a'), None);
    assert_eq!(selected_notes(&host, 90), [0, 1]);
}

/// **A menu shows a switch as a check and a choice as one of its group**,
/// in the state the owner reads now, without writing it into the window's
/// menu.
#[test]
fn a_menu_marks_switches_and_choices_from_their_readings() {
    let mut host = host_from(
        r#"{"type":"window","menu":[{"label":"View","menu":[
            {"label":"Loop","verb":"loop"},
            {"label":"Waveform","verb":"view_wave"},
            {"label":"Both","verb":"view_both"}]}],"children":[]}"#,
    );
    let mut on = reading("toggle");
    on["checked"] = true.into();
    let choice = |checked: bool| {
        let mut c = reading("choice");
        c["group"] = "views".into();
        c["value"] = "view_both".into();
        c["checked"] = checked.into();
        c
    };
    publish_actions(
        &mut host,
        serde_json::json!({"loop": on, "view_wave": choice(false), "view_both": choice(true)}),
    );
    let mut entries = host.window_def(1).unwrap().menu.clone().unwrap();
    host.action_entries(1, &mut entries);
    let EntryKind::Submenu(view) = &entries[0].kind else {
        panic!("a list")
    };
    assert_eq!(view[0].kind, EntryKind::Check(true));
    assert_eq!(
        view[1].kind,
        EntryKind::Radio {
            group: "views".into(),
            on: false
        }
    );
    assert_eq!(
        view[2].kind,
        EntryKind::Radio {
            group: "views".into(),
            on: true
        }
    );
    let EntryKind::Submenu(sent) = &host.window_def(1).unwrap().menu.as_ref().unwrap()[0].kind
    else {
        panic!("a list")
    };
    assert_eq!(
        sent[0].kind,
        EntryKind::Action,
        "the owner's menu is left as sent"
    );
}

/// **A paste is offered only where the clipboard fits**: samples of any
/// width, which the take fits to its own, at the same rate for a mix, and a
/// server copy on the destination's connection.
#[test]
fn a_paste_is_read_against_the_clipboard_and_its_destination() {
    use clausters_document::clipboard::{BufferLocation, Clipboard, Content};
    let mut host = host_from(r#"{"type":"window","children":[]}"#);
    let mut paste = reading("command");
    paste["paste"] = serde_json::json!({"kind": "samples", "rate": 48000.0,
            "connection": 7, "generation": 1});
    publish_actions(&mut host, serde_json::json!({"paste": paste, "mix": paste}));
    let enabled = |host: &Host, name: &str| host.action_state(1, name, &host.clipboard).unwrap();
    assert!(!enabled(&host, "paste").enabled, "an empty clipboard");
    let copy = |channels, rate, connection| {
        let mut doc = Clipboard::text("");
        doc.content = Content::Buffer {
            channels,
            frames: 10,
            sample_rate: rate,
            buffer: 3,
            location: Some(BufferLocation {
                connection,
                generation: 1,
                publication: 1,
            }),
        };
        doc
    };
    host.clipboard.put(copy(2, 44100.0, 7), Vec::new());
    assert!(
        enabled(&host, "paste").enabled,
        "a paste keeps its own rate"
    );
    let mix = enabled(&host, "mix");
    assert!(!mix.enabled && mix.reason.unwrap().contains("rate"));
    host.clipboard.put(copy(1, 48000.0, 7), Vec::new());
    assert!(enabled(&host, "paste").enabled, "another channel count");
    assert!(enabled(&host, "mix").enabled, "and mixed");
    host.clipboard.put(copy(2, 48000.0, 8), Vec::new());
    assert!(!enabled(&host, "paste").enabled, "another connection");
    // a copy of spans of files, which an audio editor's copy is
    let mut spans = Clipboard::text("");
    spans.content = Content::Segments {
        channels: 2,
        frames: 10,
        sample_rate: 48000.0,
        parts: Vec::new(),
        held: None,
        lead: 0,
    };
    host.clipboard.put(spans, Vec::new());
    assert!(enabled(&host, "paste").enabled, "segments paste");
    assert!(enabled(&host, "mix").enabled, "and mix");
    host.clipboard.set_text("words");
    assert!(!enabled(&host, "paste").enabled, "text is not samples");
}

/// **A paste is offered where what the clipboard holds lands**: boxes in a
/// multitrack, notes in a roll and a passage on a page, each refused with
/// what it holds instead, and with an empty clipboard everywhere.
#[test]
fn a_paste_is_offered_only_where_the_clipboard_lands() {
    use clausters_document::clipboard::Clipboard;
    let regions = Clipboard::parse(
        r#"{"content": {"kind": "regions", "rows": [{"track": 0, "regions": [
            {"id": 9, "position": 0.0, "length": 1.0, "content": {"kind": "window", "window": {"source": {"source": 1}, "start": 0.0, "duration": 1.0}}}]}]}}"#,
    );
    assert_eq!(regions.kind(), "regions");
    let notes = Clipboard::text("[0.0, 1.0, 60.0, 90.0, 0.0]");
    for (kind, fits) in [("regions", 0), ("notes", 1), ("score", 9)] {
        let mut host = host_from(r#"{"type":"window","children":[]}"#);
        let mut paste = reading("command");
        paste["paste"] = serde_json::json!({ "kind": kind });
        publish_actions(&mut host, serde_json::json!({ "paste": paste }));
        let enabled =
            |host: &Host, name: &str| host.action_state(1, name, &host.clipboard).unwrap();
        let empty = enabled(&host, "paste");
        assert_eq!(empty.reason.as_deref(), Some("the clipboard is empty"));
        for (i, held) in [&regions, &notes].into_iter().enumerate() {
            host.clipboard.put(held.clone(), Vec::new());
            let state = enabled(&host, "paste");
            assert_eq!(state.enabled, i == fits, "{kind}: {state:?}");
        }
    }
}

/// **A paste refused for what the clipboard holds says so**: text another
/// program copied over a take is not pasted, and the status line says why
/// rather than leaving a key that did nothing.
#[test]
fn a_paste_refused_for_the_clipboard_says_why() {
    let mut host = host_from(r#"{"type":"window","children":[]}"#);
    let mut paste = reading("command");
    paste["paste"] = serde_json::json!({"kind": "samples", "rate": 48000.0,
            "connection": 7, "generation": 1});
    publish_actions(&mut host, serde_json::json!({ "paste": paste }));
    host.clipboard.set_text("status()");
    let effects = Gestures::default().command(&mut host, &ctx(), "paste");
    assert!(emitted(&effects).is_empty(), "nothing is pasted");
    assert_eq!(
        said(&host).last().map(String::as_str),
        Some("refused: Paste: the clipboard holds no samples")
    );
}

/// **A focused field answers its own editing first**: an undo while typing
/// walks the field's history and never the document behind it, a run of
/// typing is one step, and a copy copies the field's text.
#[test]
fn a_focused_field_answers_its_editing_before_the_document() {
    let mut host =
        host_from(r#"{"type":"window","children":[{"type":"text","id":5,"value":"ab"}]}"#);
    publish_actions(&mut host, serde_json::json!({ "undo": reading("command") }));
    host.focus(1, 5);
    let mut gestures = Gestures::default();
    let ctx = ctx();
    let value = |host: &Host| match &host.window_def(1).unwrap().find(5).unwrap().kind {
        WidgetKind::Custom(el) => el.value(),
        _ => None,
    };
    let state = host.action_state(1, "undo", &host.clipboard).unwrap();
    assert_eq!(state.target, ActionTarget::Text { widget: 5 });
    assert!(!state.enabled, "nothing typed yet");
    assert!(emitted(&gestures.command(&mut host, &ctx, "undo")).is_empty());
    for c in ['c', 'd'] {
        gestures.press_key(&mut host, &ctx, Key::Char(c), None);
    }
    assert_eq!(value(&host), Some(OscType::String("cdab".into())));
    assert!(
        host.action_state(1, "undo", &host.clipboard)
            .unwrap()
            .enabled
    );
    let undone = gestures.command(&mut host, &ctx, "undo");
    assert_eq!(value(&host), Some(OscType::String("ab".into())), "one step");
    assert!(
        emitted(&undone).iter().all(|(id, _)| *id == 5),
        "only the field reports: {undone:?}"
    );
    let mut redo = super::GestureCtx::new(1, 800, 400);
    redo.ctrl = true;
    redo.shift = true;
    gestures.press_key(&mut host, &redo, Key::Char('Z'), None);
    assert_eq!(value(&host), Some(OscType::String("cdab".into())));
    gestures.command(&mut host, &ctx, "select_all");
    gestures.command(&mut host, &ctx, "copy");
    assert_eq!(host.clipboard.text(), "cdab");
}

/// **Nothing behind a dialog is reached by a verb**: with a dialog up and its
/// field not focused, an undo, a key or a menu entry reaches neither the
/// document nor the field; focused inside it, the field answers alone.
#[test]
fn a_dialog_up_keeps_verbs_from_what_is_behind_it() {
    let mut host = host_from(
        r#"{"type":"window","main":90,"menu":[{"label":"Edit","menu":[
            {"label":"Undo","verb":"undo"},{"label":"Select all","verb":"select_all"}]}],
          "children":[
            {"id":90,"type":"notes","min":48.0,"max":72.0,"weight":1,
             "notes":[0.0,400.0,60.0,100,0]},
            {"id":3,"type":"layout","modal":true,"w":240,"h":120,"children":[
              {"type":"text","id":5,"value":"name"}]}]}"#,
    );
    publish_actions(&mut host, serde_json::json!({ "undo": reading("command") }));
    let mut gestures = Gestures::default();
    let mut ctx = ctx();
    assert!(host.dialog(1).is_some());
    assert!(emitted(&gestures.command(&mut host, &ctx, "undo")).is_empty());
    gestures.command(&mut host, &ctx, "select_all");
    assert!(
        selected_notes(&host, 90).is_empty(),
        "the roll is behind it"
    );
    ctx.ctrl = true;
    assert!(
        emitted(
            &gestures
                .press_key(&mut host, &ctx, Key::Char('z'), None)
                .unwrap_or_default()
        )
        .is_empty()
    );
    let mut entries = host.window_def(1).unwrap().menu.clone().unwrap();
    host.action_entries(1, &mut entries);
    let EntryKind::Submenu(edit) = &entries[0].kind else {
        panic!("a list")
    };
    assert!(edit.iter().all(|e| !e.enabled), "the bar is behind it too");
    host.focus(1, 5);
    ctx.ctrl = false;
    gestures.command(&mut host, &ctx, "select_all");
    gestures.command(&mut host, &ctx, "copy");
    assert_eq!(host.clipboard.text(), "name", "the field inside answers");
}

/// ...and where the host cannot tell which view a reading addresses (no
/// `main`, two takes), a key still reaches the owner rather than being
/// refused on a reading that may predate the sweep.
#[test]
fn a_copy_the_host_cannot_place_is_left_to_the_owner() {
    let take = |id: i32| {
        serde_json::json!({"id": id, "type": "signal", "view": "trace",
            "data": vec![0.1; 1000], "base_bucket": 2, "copies": "owner"})
    };
    let mut host = host_from(
        &serde_json::json!({"type": "window", "flow": "col",
            "children": [take(50), take(51)]})
        .to_string(),
    );
    host.set_timeline_total(50, 1000);
    host.set_timeline_total(51, 1000);
    let mut unselected = reading("command");
    unselected["enabled"] = false.into();
    unselected["unselected"] = true.into();
    publish_actions(&mut host, serde_json::json!({ "copy": unselected }));
    assert_eq!(host.window_selected(1), None, "no view to read");
    let at = mid(rect_of(&host, &ctx(), 50));
    let mut g = Gestures::default();
    let mut ctx = ctx();
    g.press(&mut host, &ctx, at.0 - 100.0, at.1);
    g.drag_to(&mut host, &ctx, at.0 + 100.0, at.1);
    g.release(&mut host, &ctx, at.0 + 100.0, at.1);
    ctx.ctrl = true;
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('c'), Some(at))
        .unwrap_or_default();
    assert!(
        emitted(&effects)
            .iter()
            .any(|(id, args)| *id == 50 && args.first() == Some(&OscType::String("copy".into()))),
        "{effects:?}"
    );
}

/// The lines window 1's status bar holds, oldest first.
fn said(host: &Host) -> Vec<String> {
    host.statuses()
        .get(&1)
        .map(|s| s.lines().map(|l| l.text.clone()).collect())
        .unwrap_or_default()
}

/// **The loop switch is said when it moves**: an owner re-sends `looping` with
/// every correction of a view, and a line for a switch nobody turned reads as
/// if one had been.
#[test]
fn a_loop_switch_sent_again_says_nothing() {
    let mut host = host_from(
        r#"{"type":"window","children":[
            {"id":50,"type":"signal","view":"trace","data":[0.1,0.2]}]}"#,
    );
    let set = |host: &mut Host, on: i32| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: super::super::protocol::GUI_SET.into(),
                args: vec![
                    OscType::Int(50),
                    OscType::String("looping".into()),
                    OscType::Int(on),
                ],
            }),
            ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
    };
    set(&mut host, 0);
    assert!(said(&host).is_empty(), "off was already off");
    set(&mut host, 1);
    assert_eq!(said(&host).last().map(String::as_str), Some("loop on"));

    // **another window's switch is not this one's**: with its owner reading
    // it off all along, the off it sends again moved nothing here
    let mut off = reading("toggle");
    off["checked"] = false.into();
    publish_actions(&mut host, serde_json::json!({"loop": off}));
    let lines = said(&host).len();
    set(&mut host, 0);
    assert_eq!(said(&host).len(), lines);
}

/// A dialog held closed is not up until its `open` is set, as an
/// application's dialogs are held.
#[test]
fn a_dialog_held_closed_is_not_up() {
    let mut host = host_from(
        r#"{"type":"window","children":[
            {"id":3,"type":"layout","modal":true,"open":false,"children":[]}]}"#,
    );
    assert!(host.dialog(1).is_none());
    let mut effects = Vec::new();
    host.set_props(3, vec![("open".into(), serde_json::json!(1))], &mut effects);
    assert_eq!(host.dialog(1).and_then(|d| d.id), Some(3));
}

/// **A window that describes its actions offers no others of the host's
/// table**: a verb it gives no reading is not performed from its key and is
/// left off its key sheet, while a window with no readings offers them all.
#[test]
fn a_window_with_readings_offers_only_the_table_s_verbs_it_reads() {
    let mut host = host_from(ROLL);
    let sheet = |host: &Host| -> Vec<String> {
        host.keys
            .sheet_offered(&host.window_keys(1), &|verb| host.offers(1, verb))
            .into_iter()
            .flat_map(|section| section.rows.into_iter().map(|(words, _)| words))
            .collect()
    };
    assert!(
        sheet(&host).contains(&"Split".to_string()),
        "no readings: all"
    );
    publish_actions(&mut host, serde_json::json!({ "undo": reading("command") }));
    assert!(host.offers(1, "undo") && !host.offers(1, "split"));
    assert!(
        host.offers(1, "export"),
        "a verb outside the table is the owner's"
    );
    let words = sheet(&host);
    assert!(words.contains(&"Undo".to_string()) && !words.contains(&"Split".to_string()));
    let mut g = Gestures::default();
    let ctx = ctx();
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('e'), None)
        .unwrap_or_default();
    assert!(
        emitted(&effects).is_empty(),
        "split is not this window's: {effects:?}"
    );
}

/// **The selection an action reads is whatever the view holds**: a roll's
/// notes as much as a take's span, so a copy over notes just picked is
/// offered before the owner hears of the pick.
#[test]
fn an_element_s_own_selection_is_read_for_its_actions() {
    let mut host = host_from(ROLL);
    let mut unselected = reading("command");
    unselected["enabled"] = false.into();
    unselected["unselected"] = true.into();
    publish_actions(
        &mut host,
        serde_json::json!({"copy": unselected, "select_all": reading("command")}),
    );
    assert_eq!(host.window_selected(1).map(|h| h.things), Some(false));
    assert!(
        !host
            .action_state(1, "copy", &host.clipboard)
            .unwrap()
            .enabled
    );
    Gestures::default().command(&mut host, &ctx(), "select_all");
    assert_eq!(
        host.window_selected(1).map(|h| h.things),
        Some(true),
        "the roll holds its notes"
    );
    assert!(
        host.action_state(1, "copy", &host.clipboard)
            .unwrap()
            .enabled
    );
}

/// **The first menu over a box offers what acts on it**: the press holds the
/// box and opens the menu in one step, before the owner, whose readings say
/// nothing is held, hears of it. And a track in hand is something to delete
/// and nothing to split.
#[test]
fn a_menu_over_a_box_not_held_offers_its_verbs() {
    let made = || {
        let mut host = host_from(&STACK.replacen('{', r#"{"main":70,"#, 1));
        host.sync_track_totals();
        host
    };
    let mut host = made();
    let mut unselected = reading("command");
    unselected["enabled"] = false.into();
    unselected["unselected"] = true.into();
    publish_actions(
        &mut host,
        serde_json::json!({"split": unselected, "reverse": unselected, "delete": unselected}),
    );
    let enabled = |host: &Host, verb: &str| {
        let state = host.action_state(1, verb, &host.clipboard);
        state.unwrap().enabled
    };
    assert!(!enabled(&host, "split"));
    let ctx = ctx();
    let rect = rect_of(&host, &ctx, 70);
    // over the first box, just past the headers
    let at = (0..400)
        .map(|x| (f64::from(rect.x) + f64::from(x), f64::from(rect.y) + 30.0))
        .find(|at| {
            let mut fresh = made();
            Gestures::default().context(&mut fresh, &ctx, at.0, at.1);
            fresh.window_selected(1).is_some_and(|h| h.things)
        })
        .expect("a box under the pointer");
    Gestures::default().context(&mut host, &ctx, at.0, at.1);
    assert!(enabled(&host, "split") && enabled(&host, "reverse"));
    let track = crate::host::widget::element::Holding {
        track: true,
        ..Default::default()
    };
    assert!(track.serves("delete") && !track.serves("split"));
}

/// **With a list open nothing under it is read**: the pointer over an entry
/// is not over the button behind it.
#[test]
fn an_open_menu_s_pointer_reads_nothing_under_it() {
    use crate::host::frame::{FrameInputs, reading_under};
    use crate::host::world::World;
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"button","label":"Group",
             "context":[{"label":"One","verb":"one"},{"label":"Two","verb":"two"}]}]}"#,
    );
    let ctx = ctx();
    let rect = rect_of(&host, &ctx, 9);
    let at = (f64::from(rect.x + 10.0), f64::from(rect.y + 10.0));
    let read = |host: &Host| {
        let inputs = FrameInputs {
            metrics: host.metrics_for(1),
            popups: host.popups(1),
            world: World {
                cursor: Some(at),
                ..World::default()
            },
            ..FrameInputs::default()
        };
        let tree = host.window_def(1).unwrap();
        reading_under(tree, &inputs, &host.theme, (ctx.fb_w, ctx.fb_h))
    };
    assert_eq!(read(&host).as_deref(), Some("Group"));
    Gestures::default()
        .context(&mut host, &ctx, at.0, at.1)
        .expect("a menu");
    assert_eq!(read(&host), None);
}

/// **A delete takes the span out and copies nothing**: the key asks the owner
/// to remove the selection, as a cut does, but the clipboard keeps what it
/// held -- a cut is a copy and a delete, and a delete is only the second.
#[test]
fn a_delete_asks_for_the_span_and_leaves_the_clipboard_alone() {
    let mut host = host_from(
        r#"{"type":"window","children":[
            {"id":50,"type":"signal","view":"trace",
             "data":[0.0,0.1,0.2,0.3,0.4,0.5,0.6,0.7],"base_bucket":2}]}"#,
    );
    host.set_timeline_total(50, 8);
    host.select_timeline(50, 2.0, 5.0);
    let at = mid(rect_of(&host, &ctx(), 50));
    let mut g = Gestures::default();
    let effects = g
        .press_key(&mut host, &ctx(), Key::Delete, Some(at))
        .expect("the view answers");
    let args = emitted(&effects)
        .into_iter()
        .find(|(id, _)| *id == 50)
        .map(|(_, args)| args)
        .expect("a delete reports");
    assert_eq!(args[0], OscType::String("delete".into()));
    assert_eq!(args.len(), 3, "the span it names: {args:?}");
    assert!(host.clipboard.is_empty(), "nothing was copied");

    // Backspace is the same verb, and a cut is the one that copies.
    let effects = g
        .press_key(&mut host, &ctx(), Key::Backspace, Some(at))
        .expect("the view answers");
    assert!(
        emitted(&effects)
            .iter()
            .any(|(id, a)| *id == 50 && a.first() == Some(&OscType::String("delete".into())))
    );
    assert!(host.clipboard.is_empty());
    let mut ctrl = ctx();
    ctrl.ctrl = true;
    g.press_key(&mut host, &ctrl, Key::Char('x'), Some(at))
        .expect("the view answers");
    assert!(!host.clipboard.is_empty(), "a cut copies");
}

/// **A selection a script set on a take's pane addresses the take**: the pane
/// carries the time axis and the band, its picture the samples, so a cut, a
/// copy or a delete with no pointer -- a script's verb, a menu entry -- is
/// asked of the picture, not refused by the pane that has nothing to read.
#[test]
fn a_selection_set_on_a_pane_cuts_its_take_with_no_pointer() {
    let mut host = host_from(
        &serde_json::json!({"type": "window", "main": 50, "children": [
            {"id": 40, "type": "pane", "children": [
                {"id": 50, "type": "signal", "view": "trace", "copies": "owner"}]}]})
        .to_string(),
    );
    // no samples have reached the host: the owner copies them
    host.set_timeline_total(50, 1000);
    for (prop, value) in [("sel_start", 100.0), ("sel_len", 200.0)] {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: super::super::protocol::GUI_SET.into(),
                args: vec![
                    OscType::Int(40),
                    OscType::String(prop.into()),
                    OscType::Double(value),
                ],
            }),
            ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
    }
    let mut g = Gestures::default();
    for verb in ["copy", "cut", "delete"] {
        let effects = g.command(&mut host, &ctx(), verb);
        assert!(
            emitted(&effects).iter().any(|(id, args)| *id == 50
                && args.first() == Some(&OscType::String(verb.into()))
                && args.get(1) == Some(&OscType::Long(100))),
            "{verb}: {:?}",
            emitted(&effects)
        );
    }
}

/// **A paste with no pointer and no selection lands in the window's one
/// take** even before its samples reach the host: its owner copies, so the
/// take is a take whether or not the host has read it -- as in a page whose
/// window is out of view, where nothing is fetched.
#[test]
fn a_paste_reaches_the_one_take_its_owner_holds_before_any_samples_arrive() {
    let mut host = host_from(
        &serde_json::json!({"type": "window", "main": 50, "children": [
            {"id": 40, "type": "pane", "children": [
                {"id": 50, "type": "signal", "view": "trace", "copies": "owner"}]}]})
        .to_string(),
    );
    host.set_timeline_total(50, 1000);
    host.clipboard.put_samples(vec![0.25; 8].into(), 1, 48000.0);
    let effects = Gestures::default().command(&mut host, &ctx(), "paste");
    assert!(
        emitted(&effects)
            .iter()
            .any(|(id, args)| *id == 50 && args.first() == Some(&OscType::String("paste".into()))),
        "{:?}",
        emitted(&effects)
    );
}

/// **The loop switch flips from where its window has it.** The host's own
/// switch is one for every window, and a window whose owner reads its own
/// loop flipped that one: a press after another window turned it on set it
/// to what this window already had, and only the second press worked. A
/// play beside it carries the window's switch too.
#[test]
fn the_loop_switch_flips_from_its_window_s_reading() {
    let mut host = host_from(ROLL);
    let mut on = reading("toggle");
    on["checked"] = true.into();
    publish_actions(
        &mut host,
        serde_json::json!({"loop": on, "play": reading("command")}),
    );
    assert!(!host.monitor_loops(), "the host's own switch is off");
    let told = |effects: &[GestureEffect], verb: &str| {
        emitted(effects)
            .into_iter()
            .find(|(_, args)| args.first() == Some(&OscType::String(verb.into())))
            .map(|(_, args)| args[1].clone())
    };
    let ctx = ctx();
    let effects = Gestures::default().command(&mut host, &ctx, "play");
    assert_eq!(told(&effects, "play"), Some(OscType::Int(1)), "it loops");
    let effects = Gestures::default().command(&mut host, &ctx, "loop");
    assert_eq!(
        told(&effects, "loop"),
        Some(OscType::Int(0)),
        "on goes off at the first press"
    );
}

/// **A menu open over what a press held says it as it is held**: the press
/// that opens it also makes the hold, and the owner's answer, which says what
/// can be done with it, comes after the list is up. Both ways, and in a
/// submenu that is open.
#[test]
fn an_open_menu_reads_the_actions_that_arrive_under_it() {
    let mut host = host_from(
        r#"{"type":"window","children":[
            {"id":5,"type":"label","text":"a header","context":[
                {"label":"Freeze","verb":"freeze"},
                {"label":"Never","verb":"unfreeze","enabled":false},
                {"label":"More","menu":[{"label":"Mute","verb":"mute"}]}]}]}"#,
    );
    let state = |on: bool| {
        let mut said = reading("command");
        said["enabled"] = on.into();
        let mut never = reading("command");
        never["enabled"] = true.into();
        serde_json::json!({"freeze": said, "mute": said, "unfreeze": never})
    };
    publish_actions(&mut host, state(false));
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 5));
    let mut gestures = Gestures::default();
    gestures
        .context(&mut host, &ctx, at.0, at.1)
        .expect("a menu");
    let shown = |host: &Host| -> Vec<Vec<bool>> {
        let levels = &host.popup(1).expect("an open list").levels;
        let enabled = |level: &crate::host::popup::Level| {
            level.entries.iter().map(|entry| entry.enabled).collect()
        };
        levels.iter().map(enabled).collect()
    };
    assert_eq!(shown(&host), [vec![false, false, true]]);
    let stack = host.popups.get_mut(&1).unwrap().stack.as_mut().unwrap();
    stack.open_child(0, 2);
    assert_eq!(shown(&host), [vec![false, false, true], vec![false]]);

    publish_actions(&mut host, state(true));
    assert_eq!(
        shown(&host),
        [vec![true, false, true], vec![true]],
        "what its owner sent as off stays off"
    );
    publish_actions(&mut host, state(false));
    assert_eq!(shown(&host), [vec![false, false, true], vec![false]]);
}
