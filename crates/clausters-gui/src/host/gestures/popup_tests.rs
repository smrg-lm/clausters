//! The popup layer through the gesture machine: a chooser's list, a menu in
//! its three places, and what the wheel, the keys and pointer motion do while
//! one is open.

use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

use super::super::Host;
use super::super::pointer::Pointer;
use super::super::popup::Owner;
use super::super::protocol::{ClientId, GUI_DEF};
use super::super::widget::element::Key;
use super::*;
use clausters_gui_draw::rect::Rect;

fn from() -> ClientId {
    ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )))
}

/// A host with window 1 defined from `json` -- status bar and all, since where
/// a list goes relative to the bar is half of what is tested here.
fn host_from(json: &str) -> Host {
    let mut host = Host::new();
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(json.into())],
        }),
        from(),
    );
    host
}

/// The `verbs` a score editor's window brings, the part of them these tests
/// press: its scopes are the application's, so a window that names them
/// declares them.
const SCORE_VERBS: &str = r#""verbs":{
    "score":{"entry":{"keys":"N","label":"Note entry on or off"},"deselect":"Escape"},
    "note_entry":{"entry":"N","entry_off":"Escape","pitch_e":"E"}}"#;

/// The window `json` defines, bringing [`SCORE_VERBS`].
fn scoped(json: &str) -> String {
    format!("{{{SCORE_VERBS},{}", &json[1..])
}

fn ctx() -> GestureCtx {
    GestureCtx::new(1, 600, 400)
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

/// A click: a press and the release after it, where the hand never moved.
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

fn value_of(host: &Host, id: i32) -> Option<OscType> {
    host.window_def(1)?.find(id)?.kind.event_value()
}

fn emitted(effects: &[GestureEffect], id: i32) -> Vec<Vec<OscType>> {
    effects
        .iter()
        .filter_map(|e| match e {
            GestureEffect::Emit {
                widget_id, args, ..
            } if *widget_id == id => Some(args.clone()),
            _ => None,
        })
        .collect()
}

fn redraws(effects: &[GestureEffect]) -> bool {
    effects
        .iter()
        .any(|e| matches!(e, GestureEffect::Redraw(1) | GestureEffect::Parts(1)))
}

const CHOOSER: &str = r#"{"type":"window","margin":0,"flow":"col","children":[
    {"id":6,"type":"label","text":"filler","weight":1},
    {"id":7,"type":"choice","label":"View","w":200,"h":48,
     "options":["ruler: shown","ruler: hidden","ruler: locked"]}]}"#;

/// The pitch of a tree's rows, in the default table.
fn tree_row() -> f64 {
    let m = clausters_gui_draw::metrics::Metrics::default();
    f64::from(crate::host::graphics::table::row_h(m.text_scale, &m))
}

/// **The entry the secondary button selects is told**, as a press tells it:
/// whoever deletes or chooses what is selected acts on what is seen, and not
/// on the entry selected before.
#[test]
fn the_menu_over_a_file_tells_the_selection_it_moved() {
    use crate::host::files::{DirEntry, Listing};
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":7,"type":"files","path":"/a","parent":false,"tools":["rename","delete"]}]}"#,
    );
    let entries = ["one", "two"].map(|name| DirEntry {
        name: name.into(),
        dir: true,
        size: 0,
        modified: None,
    });
    for (def, widget, ask) in host.pending_listings() {
        let listing = Listing::ordered("/a".into(), entries.to_vec());
        assert!(host.deliver_listing(def, widget, ask.ticket, Ok(listing)));
    }
    let (mut g, ctx) = (Gestures::default(), ctx());
    let r = rect_of(&host, &ctx, 7);
    let mut told = Vec::new();
    for y in (0..120).step_by(4) {
        let at = (f64::from(r.x) + 20.0, f64::from(r.y) + f64::from(y));
        // over no entry there is no menu here (no tool acts on the folder
        // shown), and a selection let go is still told
        let out = g.context(&mut host, &ctx, at.0, at.1).unwrap_or_default();
        told.extend(
            emitted(&out, 7)
                .into_iter()
                .filter(|args| args[0] == OscType::String("entry".into())),
        );
    }
    let entry = |path: &str| ["entry", path].map(|s| OscType::String(s.into())).to_vec();
    assert_eq!(told, [entry("/a/one"), entry("/a/two"), entry("")]);
    let removed = host.pending_changes();
    assert!(removed.is_empty(), "nothing is done by selecting");
}

/// **A tree's tools are its keys and its drags** while it holds the focus:
/// Delete asks its owner, the window's copy and paste copy the entry into
/// the folder selected, and an entry dragged onto a folder moves there.
#[test]
fn a_tree_is_worked_by_keys_and_drags() {
    use crate::host::files::{Change, DirEntry, Listing};
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":7,"type":"files","path":"/a","tree":1,
             "tools":["cut","copy","paste","delete"]}]}"#,
    );
    let entry = |name: &str, dir: bool| DirEntry {
        name: name.into(),
        dir,
        size: 0,
        modified: None,
    };
    for (def, widget, ask) in host.pending_listings() {
        let listing = Listing::ordered(
            "/a".into(),
            vec![entry("dir", true), entry("one.py", false)],
        );
        assert!(host.deliver_listing(def, widget, ask.ticket, Ok(listing)));
    }
    let (mut g, mut ctx) = (Gestures::default(), ctx());
    let r = rect_of(&host, &ctx, 7);
    let row = |k: usize| {
        (
            f64::from(r.x) + 40.0,
            f64::from(r.y) + tree_row() * (k as f64 + 0.5),
        )
    };
    // the file selected, and Delete asks for it
    let picked = click(&mut g, &mut host, &ctx, row(1));
    let entry_of = |out: &[GestureEffect]| {
        emitted(out, 7)
            .into_iter()
            .find(|args| args[0] == OscType::String("entry".into()))
    };
    assert_eq!(
        entry_of(&picked).map(|a| a[1].clone()),
        Some(OscType::String("/a/one.py".into())),
        "the second row is the file"
    );
    assert_eq!(host.focused(), Some((1, 7)));
    let asked = emitted(
        &g.press_key(&mut host, &ctx, Key::Delete, None)
            .unwrap_or_default(),
        7,
    );
    assert!(asked.contains(&vec![
        OscType::String("delete".into()),
        OscType::String("/a/one.py".into())
    ]));
    assert!(host.pending_changes().is_empty(), "nothing is removed");
    // copied, and pasted beside itself under a name of its own
    ctx.ctrl = true;
    g.press_key(&mut host, &ctx, Key::Char('c'), None);
    g.press_key(&mut host, &ctx, Key::Char('v'), None);
    ctx.ctrl = false;
    let changes = host.pending_changes();
    assert_eq!(
        changes
            .into_iter()
            .map(|(_, _, a)| a.change)
            .collect::<Vec<_>>(),
        [Change::Copy("/a/one.py".into(), "/a/one copy.py".into())]
    );
    // dragged onto the folder
    let mut out = g.press(&mut host, &ctx, row(1).0, row(1).1);
    let (x, y) = row(0);
    out.extend(g.drag_to(&mut host, &ctx, x, y + 4.0));
    out.extend(g.drag_to(&mut host, &ctx, x, y));
    out.extend(g.release(&mut host, &ctx, x, y));
    let changes = host.pending_changes();
    assert_eq!(
        changes
            .into_iter()
            .map(|(_, _, a)| a.change)
            .collect::<Vec<_>>(),
        [Change::Rename("/a/one.py".into(), "/a/dir/one.py".into())]
    );
}

/// **A list that selects several is worked as a file explorer**, through
/// the machine: a sweep from below the rows selects what it crosses, Ctrl+A
/// selects every entry, and Delete asks for all of them at once.
#[test]
fn a_list_of_several_is_swept_and_deleted_whole() {
    use crate::host::files::{DirEntry, Listing};
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":7,"type":"files","path":"/a","parent":false,"multiple":true,
             "tools":["delete"]}]}"#,
    );
    let entry = |name: &str, dir: bool| DirEntry {
        name: name.into(),
        dir,
        size: 0,
        modified: None,
    };
    for (def, widget, ask) in host.pending_listings() {
        let listing = Listing::ordered(
            "/a".into(),
            vec![
                entry("dir", true),
                entry("one.py", false),
                entry("two.py", false),
            ],
        );
        assert!(host.deliver_listing(def, widget, ask.ticket, Ok(listing)));
    }
    let (mut g, mut ctx) = (Gestures::default(), ctx());
    let r = rect_of(&host, &ctx, 7);
    let below = (f64::from(r.x) + 40.0, f64::from(r.y + r.h) - 30.0);
    let entries = |out: &[GestureEffect]| {
        emitted(out, 7)
            .into_iter()
            .rfind(|args| args[0] == OscType::String("entry".into()))
    };
    let words = |paths: &[&str]| -> Vec<OscType> {
        paths.iter().map(|p| OscType::String((*p).into())).collect()
    };
    // swept up from the empty rows to the middle of the second entry
    let mut out = g.press(&mut host, &ctx, below.0, below.1);
    out.extend(g.drag_to(&mut host, &ctx, below.0, f64::from(r.y) + 30.0));
    out.extend(g.release(&mut host, &ctx, below.0, f64::from(r.y) + 30.0));
    assert_eq!(
        entries(&out),
        Some(words(&["entry", "/a/two.py", "/a/dir", "/a/one.py"])),
        "every entry crossed, the last first"
    );
    // a press on no entry lets them go, and Ctrl+A takes them all back
    let out = click(&mut g, &mut host, &ctx, below);
    assert_eq!(entries(&out), Some(words(&["entry", ""])));
    ctx.ctrl = true;
    g.press_key(&mut host, &ctx, Key::Char('a'), None);
    ctx.ctrl = false;
    let asked = emitted(
        &g.press_key(&mut host, &ctx, Key::Delete, None)
            .unwrap_or_default(),
        7,
    );
    assert!(asked.contains(&words(&["delete", "/a/dir", "/a/one.py", "/a/two.py"])));
    assert!(host.pending_changes().is_empty(), "nothing is removed");
}

/// **A carry goes from one element to another**: a file dragged out of one
/// tree is shown beside the pointer, refused over what takes nothing, taken
/// by the other tree's folder and moved there; and Escape lets go of one
/// with nothing done.
#[test]
fn a_file_is_carried_from_one_tree_to_another() {
    use crate::host::files::{Change, DirEntry, Listing};
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"row","children":[
            {"id":7,"type":"files","path":"/a","tree":1},
            {"id":8,"type":"label","text":"nothing","w":60},
            {"id":9,"type":"files","path":"/a","tree":1,"tools":["cut"]}]}"#,
    );
    let entry = |name: &str, dir: bool| DirEntry {
        name: name.into(),
        dir,
        size: 0,
        modified: None,
    };
    for (def, widget, ask) in host.pending_listings() {
        let listing = Listing::ordered(
            "/a".into(),
            vec![entry("dir", true), entry("one.py", false)],
        );
        assert!(host.deliver_listing(def, widget, ask.ticket, Ok(listing)));
    }
    let (mut g, ctx) = (Gestures::default(), ctx());
    let row = |r: Rect, k: usize| {
        (
            f64::from(r.x) + 20.0,
            f64::from(r.y) + tree_row() * (k as f64 + 0.5),
        )
    };
    let (first, second) = (rect_of(&host, &ctx, 7), rect_of(&host, &ctx, 9));
    let (from, label, into) = (row(first, 1), mid(rect_of(&host, &ctx, 8)), row(second, 0));
    let own_folder = row(first, 0);
    let carried = |host: &Host| host.popups(1).and_then(|p| p.carried.clone());
    g.press(&mut host, &ctx, from.0, from.1);
    g.drag_to(&mut host, &ctx, from.0 + 10.0, from.1);
    assert!(g.carrying(), "past the slop, the file is carried");
    let proxy = carried(&host).expect("shown beside the pointer").proxy;
    assert_eq!((proxy.label.as_str(), proxy.count), ("one.py", 1));
    assert_eq!(proxy.icon.as_deref(), Some("file-text"));
    // a label takes nothing, and the first tree has no cut to move with
    g.drag_to(&mut host, &ctx, label.0, label.1);
    assert_eq!(g.pointer(), Pointer::NoDrop);
    g.drag_to(&mut host, &ctx, own_folder.0, own_folder.1);
    assert_eq!(g.pointer(), Pointer::NoDrop);
    // the other tree's folder takes it
    g.drag_to(&mut host, &ctx, into.0, into.1);
    assert_eq!(g.pointer(), Pointer::Grabbing);
    g.release(&mut host, &ctx, into.0, into.1);
    assert!(!g.carrying() && carried(&host).is_none());
    let asked: Vec<(i32, Change)> = host
        .pending_changes()
        .into_iter()
        .map(|(_, widget, a)| (widget, a.change))
        .collect();
    assert_eq!(
        asked,
        [(
            9,
            Change::Rename("/a/one.py".into(), "/a/dir/one.py".into())
        )],
        "asked of the tree it was let go over"
    );
    // Escape: nothing is moved, nothing is shown
    g.press(&mut host, &ctx, from.0, from.1);
    g.drag_to(&mut host, &ctx, into.0, into.1);
    assert!(g.carrying());
    g.press_key(&mut host, &ctx, Key::Escape, None);
    assert!(!g.carrying() && carried(&host).is_none());
    g.release(&mut host, &ctx, into.0, into.1);
    assert!(host.pending_changes().is_empty());
}

#[test]
fn a_press_opens_the_choosers_list_and_changes_nothing_yet() {
    let mut host = host_from(CHOOSER);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 7));
    let effects = click(&mut g, &mut host, &ctx, (at.0, at.1 + 10.0));
    let stack = host.popup(1).expect("the list is open");
    assert_eq!(stack.owner, Owner::Element(7));
    assert_eq!(stack.levels[0].entries.len(), 3);
    assert_eq!(
        value_of(&host, 7),
        Some(OscType::Int(0)),
        "opening picks nothing"
    );
    assert!(emitted(&effects, 7).is_empty(), "and emits nothing");
}

/// The list is placed inside the work area: clear of the status bar, which is
/// drawn after it and used to cover its last rows.
#[test]
fn a_list_at_the_bottom_of_the_window_opens_clear_of_the_status_bar() {
    let mut host = host_from(CHOOSER);
    let mut g = Gestures::default();
    let ctx = ctx();
    let field = rect_of(&host, &ctx, 7);
    let at = mid(field);
    click(&mut g, &mut host, &ctx, (at.0, at.1 + 10.0));
    let band = host
        .status_bar_rect(1, ctx.fb_w, ctx.fb_h)
        .expect("the window has its bar");
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let list = placed[0].rect;
    assert!(
        list.y + list.h <= band.y,
        "the list {list:?} stops above the bar {band:?}"
    );
    assert!(
        list.y + list.h <= field.y + field.h,
        "there is no room under the field, so it opens over it"
    );
}

#[test]
fn a_press_on_a_row_picks_that_option_and_closes() {
    let mut host = host_from(CHOOSER);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, (at.0, at.1 + 10.0));
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let effects = click(&mut g, &mut host, &ctx, mid(placed[0].rows[1]));
    assert!(host.popup(1).is_none(), "the list closes");
    assert_eq!(value_of(&host, 7), Some(OscType::Int(1)));
    assert_eq!(emitted(&effects, 7), vec![vec![OscType::Int(1)]]);
}

#[test]
fn a_press_off_the_list_closes_it_and_reaches_nothing_under_it() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","children":[
            {"id":7,"type":"choice","w":200,"h":32,"options":["a","b"]},
            {"id":6,"type":"label","text":"filler","h":200},
            {"id":8,"type":"toggle","label":"under","h":32}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, at);
    assert!(host.popup(1).is_some());
    let toggle = rect_of(&host, &ctx, 8);
    // Off the list, on the toggle's box: the press dismisses and stops there.
    let on_the_box = (toggle.x as f64 + 6.0, mid(toggle).1);
    let effects = click(&mut g, &mut host, &ctx, on_the_box);
    assert!(host.popup(1).is_none());
    assert!(
        emitted(&effects, 7).is_empty() && emitted(&effects, 8).is_empty(),
        "{effects:?}"
    );
    assert_eq!(
        value_of(&host, 8),
        Some(OscType::Int(0)),
        "the toggle stayed"
    );
}

/// The row under the pointer lights up on motion alone, and the window is
/// asked to repaint -- which is what a static window never did for it.
#[test]
fn pointer_motion_lights_the_row_and_asks_for_a_repaint() {
    let mut host = host_from(CHOOSER);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, (at.0, at.1 + 10.0));
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let (x, y) = mid(placed[0].rows[2]);
    let effects = g.motion(&mut host, &ctx, x, y);
    assert!(redraws(&effects));
    assert_eq!(host.popup(1).unwrap().levels[0].hover, Some(2));
    assert!(
        !redraws(&g.motion(&mut host, &ctx, x + 1.0, y)),
        "the same row again is nothing new to draw"
    );
}

#[test]
fn the_keys_walk_the_list_enter_picks_and_escape_closes() {
    let mut host = host_from(CHOOSER);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, (at.0, at.1 + 10.0));
    assert!(g.key(&mut host, &ctx, Key::Down).is_some());
    g.key(&mut host, &ctx, Key::Down);
    assert_eq!(host.popup(1).unwrap().levels[0].hover, Some(1));
    let effects = g.key(&mut host, &ctx, Key::Enter).unwrap();
    assert!(host.popup(1).is_none());
    assert_eq!(emitted(&effects, 7), vec![vec![OscType::Int(1)]]);

    click(&mut g, &mut host, &ctx, (at.0, at.1 + 10.0));
    assert!(host.popup(1).is_some());
    assert!(g.key(&mut host, &ctx, Key::Escape).is_some());
    assert!(host.popup(1).is_none());
    assert_eq!(
        value_of(&host, 7),
        Some(OscType::Int(1)),
        "Escape picks nothing"
    );
    // With nothing open Escape is not the machine's: the front keeps it.
    assert!(g.key(&mut host, &ctx, Key::Escape).is_none());
}

/// A list longer than the window scrolls under the wheel, and the wheel stops
/// there -- it used to reach whatever lay under the list.
#[test]
fn the_wheel_scrolls_a_long_list_and_goes_no_further() {
    let options: Vec<String> = (0..60).map(|i| format!("\"option {i}\"")).collect();
    let mut host = host_from(&format!(
        r#"{{"type":"window","margin":0,"flow":"col","children":[
            {{"id":7,"type":"choice","w":200,"h":32,"options":[{}]}},
            {{"id":8,"type":"slider","h":40,"min":0,"max":1,"value":0.5}}]}}"#,
        options.join(",")
    ));
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, at);
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert!(placed[0].max_scroll > 0.0, "it does not fit");
    let work = host.content_area(1, ctx.fb_w, ctx.fb_h);
    assert!(placed[0].rect.y + placed[0].rect.h <= work.y + work.h);
    let (x, y) = mid(placed[0].rect);
    let effects = g.wheel(&mut host, &ctx, x, y, -3.0);
    assert!(redraws(&effects));
    let after = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert!(after[0].scroll > 0.0);
    assert_eq!(value_of(&host, 8), Some(OscType::Float(0.5)));
}

/// **A notch of the wheel scrolls a list three rows**, as it scrolls every
/// list and document: a list in a popup is a list.
#[test]
fn a_notch_scrolls_a_long_list_three_rows() {
    let options: Vec<String> = (0..60).map(|i| format!("\"option {i}\"")).collect();
    let mut host = host_from(&format!(
        r#"{{"type":"window","margin":0,"flow":"col","children":[
            {{"id":7,"type":"choice","w":200,"h":32,"options":[{}]}}]}}"#,
        options.join(",")
    ));
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, at);
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let row = placed[0].rows[1].y - placed[0].rows[0].y;
    let (x, y) = mid(placed[0].rect);
    g.wheel(&mut host, &ctx, x, y, -1.0);
    let after = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert!(
        (after[0].scroll - (placed[0].scroll + 3.0 * row)).abs() < 1e-3,
        "{} after {} by rows of {row}",
        after[0].scroll,
        placed[0].scroll
    );
}

/// **Ctrl and the wheel over an open list is no scroll**: the list keeps
/// the wheel from what is under it, and does not move.
#[test]
fn ctrl_and_the_wheel_leaves_an_open_list_where_it_is() {
    let options: Vec<String> = (0..60).map(|i| format!("\"option {i}\"")).collect();
    let mut host = host_from(&format!(
        r#"{{"type":"window","margin":0,"flow":"col","children":[
            {{"id":7,"type":"choice","w":200,"h":32,"options":[{}]}}]}}"#,
        options.join(",")
    ));
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, at);
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let (x, y) = mid(placed[0].rect);
    ctx.ctrl = true;
    g.wheel(&mut host, &ctx, x, y, -1.0);
    let after = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert_eq!(after[0].scroll, placed[0].scroll);
    assert!(host.popup(1).is_some(), "and it stays open");
}

const BAR: &str = r#"{"type":"window","margin":0,"flow":"col",
    "menu":[
        {"label":"File","menu":[
            {"label":"Open","verb":"open"},
            "-",
            {"label":"Loop","verb":"loop","checked":false},
            {"label":"Recent","menu":["a.wav","b.wav"]},
            {"label":"Export","verb":"export","enabled":false}]},
        {"label":"View","menu":[
            {"label":"Waveform","verb":"wave","group":"view","checked":true},
            {"label":"Spectrogram","verb":"spec","group":"view"}]},
        {"label":"Help","verb":"help"}],
    "children":[
        {"id":5,"type":"toggle","label":"under the bar","h":32,
         "context":[{"label":"Reset","verb":"reset"}]},
        {"id":6,"type":"button","label":"Tools","h":32,
         "menu":["Split","Join"]},
        {"id":9,"type":"label","text":"no menu here"}]}"#;

fn bar_title(host: &Host, ctx: &GestureCtx, n: usize) -> (f64, f64) {
    let tree = host.window_def(1).unwrap();
    let band = host.menu_bar_rect(1, ctx.fb_w, ctx.fb_h).unwrap();
    let titles = crate::host::menubar::titles(
        crate::host::menubar::entries(tree).unwrap(),
        band,
        host.metrics_for(1),
    );
    mid(titles[n].1)
}

/// The bar is chrome along the top: the tree starts under it, so a widget is
/// hit on the pixels it was drawn on and a press on the band reaches no widget.
#[test]
fn the_menu_bar_takes_its_band_out_of_the_layout() {
    let host = host_from(BAR);
    let ctx = ctx();
    let band = host.menu_bar_rect(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert!(band.h > 0.0 && band.y == 0.0);
    assert_eq!(rect_of(&host, &ctx, 5).y, band.h);
    let work = host.content_area(1, ctx.fb_w, ctx.fb_h);
    assert_eq!(work.y, band.h);
}

#[test]
fn a_press_on_a_title_opens_its_menu_and_a_pick_reports_the_verb() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = bar_title(&host, &ctx, 0);
    click(&mut g, &mut host, &ctx, at);
    assert!(matches!(host.popup(1).unwrap().owner, Owner::Bar(_)));
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let band = host.menu_bar_rect(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert_eq!(placed[0].rect.y, band.y + band.h, "it hangs under the bar");
    let effects = click(&mut g, &mut host, &ctx, mid(placed[0].rows[0]));
    assert!(host.popup(1).is_none());
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("open".into())
        ]],
        "the window reports its menu's pick"
    );
}

/// **A key bound to a verb the bar names is that entry's pick**: it reports
/// what a click on the entry reports, and a disabled entry's key does nothing
/// -- but is still consumed, as the click on it is.
#[test]
fn a_key_bound_to_a_bar_entry_reports_its_pick() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    assert!(host.keys.bind("open", &["Ctrl+O"]).is_empty());
    assert!(host.keys.bind("export", &["F2"]).is_empty());
    ctx.ctrl = true;
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('o'), None)
        .expect("consumed");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("open".into())
        ]],
        "the same message a pick sends"
    );
    ctx.ctrl = false;
    let effects = g
        .press_key(&mut host, &ctx, Key::F(2), None)
        .expect("consumed");
    assert!(
        emitted(&effects, 1).is_empty(),
        "a disabled entry: {effects:?}"
    );
}

/// **A command chord goes through an open menu**: the list closes and the
/// command runs, as a key equivalent does during a platform's menu tracking --
/// while a bare letter stays the open list's.
#[test]
fn a_command_chord_closes_an_open_menu_and_runs() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    host.keys.bind("open", &["Ctrl+O"]);
    host.keys.bind("help", &["H"]);
    let at = bar_title(&host, &ctx, 1);
    click(&mut g, &mut host, &ctx, at);
    assert!(host.popup(1).is_some(), "View is open");
    // A bare letter bound to a verb is still the list's, and does nothing.
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('h'), None)
        .expect("the open list takes it");
    assert!(emitted(&effects, 1).is_empty());
    assert!(host.popup(1).is_some());
    ctx.ctrl = true;
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('o'), None)
        .expect("consumed");
    assert!(host.popup(1).is_none(), "the list closed");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("open".into())
        ]],
        "and File > Open ran, from another menu"
    );
}

/// **A field keeps its editing chords and lets the program's through**, as
/// every platform's text field does: Ctrl+V pastes into it, Ctrl+O is the
/// window's.
#[test]
fn a_focused_field_lets_a_command_chord_through() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col",
        "menu":[{"label":"File","menu":[{"label":"Open","verb":"open"}]}],
        "children":[{"id":5,"type":"text","h":32}]}"#,
    );
    let mut g = Gestures::default();
    let mut ctx = ctx();
    host.keys.bind("open", &["Ctrl+O"]);
    g.press_key(&mut host, &ctx, Key::Tab, None);
    assert_eq!(host.focused(), Some((1, 5)));
    ctx.ctrl = true;
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('o'), None)
        .expect("consumed");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("open".into())
        ]]
    );
    // Ctrl+Z is the field's while it is typed in, even with nothing to undo.
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('z'), None)
        .expect("the field took it");
    assert!(
        emitted(&effects, 1).is_empty(),
        "no document undo: {effects:?}"
    );
}

/// **A window with no chrome still has commands**: a verb the host does not
/// perform and no menu names is reported bare, from the window.
#[test]
fn a_verb_no_menu_names_reaches_the_window_owner_bare() {
    let mut host = host_from(PANEL);
    let mut g = Gestures::default();
    let ctx = ctx();
    assert!(host.keys.bind("about", &["F1"]).is_empty());
    let effects = g
        .press_key(&mut host, &ctx, Key::F(1), None)
        .expect("consumed");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![OscType::String("about".into())]]
    );
    // A key bound to nothing is nobody's.
    assert!(g.press_key(&mut host, &ctx, Key::F(3), None).is_none());
}

/// **An open list shows the chord bound to each entry's verb**, at every
/// depth, and is as wide as that needs.
#[test]
fn an_open_menu_shows_the_chord_beside_an_entry_bound_to_one() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = bar_title(&host, &ctx, 0);
    click(&mut g, &mut host, &ctx, at);
    let bare = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap()[0].rect.w;
    host.close_popup(1);
    host.keys.bind("open", &["Ctrl+Shift+O"]);
    click(&mut g, &mut host, &ctx, at);
    let stack = host.popup(1).unwrap();
    let entries = &stack.levels[0].entries;
    assert_eq!(entries[0].key.as_deref(), Some("Ctrl+Shift+O"));
    assert_eq!(entries[2].key.as_deref(), Some("L"), "loop's default");
    assert_eq!(entries[4].key, None, "export is bound to nothing");
    let wide = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap()[0].rect.w;
    assert!(
        wide > bare,
        "the list widened for the chords: {bare} -> {wide}"
    );
}

#[test]
fn a_check_flips_and_reports_its_state_and_reads_back_as_a_prop() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = bar_title(&host, &ctx, 0);
    click(&mut g, &mut host, &ctx, at);
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let effects = click(&mut g, &mut host, &ctx, mid(placed[0].rows[2]));
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("loop".into()),
            OscType::Int(1)
        ]]
    );
    // The state is the prop's: the tree holds it, and a query reads it back.
    let info = host.window_def(1).unwrap().info();
    let menu = info.iter().find(|(k, _)| k == "menu").unwrap().1.clone();
    let menu: serde_json::Value = serde_json::from_str(menu.as_str().unwrap()).unwrap();
    assert_eq!(menu[0]["menu"][2]["checked"], serde_json::json!(true));
}

#[test]
fn one_of_several_turns_its_group_over_and_a_disabled_entry_does_nothing() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = bar_title(&host, &ctx, 1);
    click(&mut g, &mut host, &ctx, at);
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let effects = click(&mut g, &mut host, &ctx, mid(placed[0].rows[1]));
    assert_eq!(emitted(&effects, 1)[0][1], OscType::String("spec".into()));
    let view = host.window_def(1).unwrap().menu.as_ref().unwrap()[1]
        .submenu()
        .unwrap()
        .to_vec();
    assert!(!view[0].marked() && view[1].marked());

    let at = bar_title(&host, &ctx, 0);

    click(&mut g, &mut host, &ctx, at);
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let effects = click(&mut g, &mut host, &ctx, mid(placed[0].rows[4]));
    assert!(
        emitted(&effects, 1).is_empty(),
        "a disabled entry is not picked"
    );
    assert!(host.popup(1).is_some(), "and the menu stays up");
}

#[test]
fn a_submenu_opens_beside_its_row_and_picks_by_its_own_path() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = bar_title(&host, &ctx, 0);
    click(&mut g, &mut host, &ctx, at);
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let (x, y) = mid(placed[0].rows[3]);
    assert!(redraws(&g.motion(&mut host, &ctx, x, y)));
    assert_eq!(host.popup(1).unwrap().levels.len(), 2, "pointing opens it");
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert!(placed[1].rect.x >= placed[0].rect.x + placed[0].rect.w);
    let effects = click(&mut g, &mut host, &ctx, mid(placed[1].rows[1]));
    assert_eq!(emitted(&effects, 1)[0][1], OscType::String("b.wav".into()));
}

/// **A list of the MIDI ports looks for them as it opens**, and not the menu
/// it is in; what it says of them it says again while it is open, and one
/// opened after a refusal looks again.
#[test]
fn a_list_of_the_midi_ports_asks_for_them_and_follows_the_answer() {
    use crate::host::midi_ports::{NoPorts, PortNames};
    let mut host = host_from(
        r#"{"type":"window","actions":{
              "midi_input":{"kind":"choice","target":{"kind":"window"},"enabled":true,"value":""}},
            "menu":[{"label":"Track","menu":[{"label":"Arm","verb":"arm"},
              {"label":"MIDI Input","verb":"midi_input","midi_inputs":true}]}],
            "children":[]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let open = |host: &mut Host, g: &mut Gestures| {
        let at = bar_title(host, &ctx, 0);
        click(g, host, &ctx, at);
        host.note_midi_lists();
        assert!(!host.midi_looked_for(), "the menu alone looks for nothing");
        let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
        let (x, y) = mid(placed[0].rows[1]);
        g.motion(host, &ctx, x, y);
        host.note_midi_lists();
        assert!(host.midi_looked_for());
    };
    let said = |host: &Host| -> Vec<String> {
        let list = &host.popup(1).unwrap().levels[1].entries;
        let rows = list.iter().filter(|entry| !entry.is_separator());
        rows.map(|entry| entry.label.clone()).collect()
    };
    open(&mut host, &mut g);
    assert_eq!(said(&host), ["All Inputs", NoPorts::Closed.said()]);
    assert_eq!(host.midi_ports_are(Err(NoPorts::Asked)), [1]);
    assert_eq!(said(&host), ["All Inputs", NoPorts::Asked.said()]);
    assert_eq!(host.midi_ports_are(Err(NoPorts::Refused)), [1]);
    assert_eq!(said(&host), ["All Inputs", NoPorts::Refused.said()]);
    host.note_midi_lists();
    assert!(!host.midi_looked_for(), "the list still open asks no more");

    g.key(&mut host, &ctx, Key::Escape);
    g.key(&mut host, &ctx, Key::Escape);
    assert!(host.popup(1).is_none());
    host.note_midi_lists();
    open(&mut host, &mut g);
    let keys = PortNames {
        inputs: vec!["Keys".into()],
        outputs: Vec::new(),
    };
    assert_eq!(host.midi_ports_are(Ok(keys.clone())), [1]);
    assert_eq!(said(&host), ["All Inputs", "Keys"]);
    assert!(host.midi_ports_are(Ok(keys)).is_empty(), "nothing changed");
}

#[test]
fn with_a_menu_open_the_pointer_crossing_another_title_moves_it_there() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = bar_title(&host, &ctx, 0);
    click(&mut g, &mut host, &ctx, at);
    let (x, y) = bar_title(&host, &ctx, 1);
    g.motion(&mut host, &ctx, x, y);
    let stack = host.popup(1).unwrap();
    assert_eq!(stack.levels[0].entries[0].label, "Waveform");
    // And the arrows walk the titles from the keyboard.
    g.key(&mut host, &ctx, Key::Left);
    assert_eq!(host.popup(1).unwrap().levels[0].entries[0].label, "Open");
}

/// **Only the title under the pointer is lit**: a title pressed and then
/// left for another, the list following, does not stay lit beside it.
#[test]
fn with_a_menu_open_the_title_left_behind_is_not_lit() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let (x, y) = bar_title(&host, &ctx, 0);
    g.motion(&mut host, &ctx, x, y);
    click(&mut g, &mut host, &ctx, (x, y));
    let (x, y) = bar_title(&host, &ctx, 1);
    g.motion(&mut host, &ctx, x, y);
    let lit = host.popups(1).and_then(|p| p.bar_hover);
    let open = match host.popup(1).unwrap().owner {
        Owner::Bar(title) => title,
        _ => panic!("a bar's list"),
    };
    assert_eq!(lit, Some(open), "the lit title is the open one");
}

#[test]
fn with_a_menu_open_crossing_a_plain_title_closes_it_and_picks_nothing() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = bar_title(&host, &ctx, 0);
    click(&mut g, &mut host, &ctx, at);
    let (x, y) = bar_title(&host, &ctx, 2);
    let effects = g.motion(&mut host, &ctx, x, y);
    assert!(host.popup(1).is_none(), "the list closes");
    assert!(emitted(&effects, 1).is_empty(), "and nothing is picked");
}

#[test]
fn a_title_that_is_a_plain_entry_is_picked_by_the_press() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = bar_title(&host, &ctx, 2);
    let effects = click(&mut g, &mut host, &ctx, at);
    assert!(host.popup(1).is_none());
    assert_eq!(emitted(&effects, 1)[0][1], OscType::String("help".into()));
}

/// **A context menu's entry that is an action of the window's is that
/// action**: checked as it reads now, and performed by a pick rather than
/// reported as the widget's own.
#[test]
fn a_context_menu_performs_the_window_s_actions() {
    let mut host = host_from(
        r#"{"type":"window","actions":{
              "size:4":{"kind":"toggle","target":{"kind":"window"},"enabled":true,"checked":false},
              "size:8":{"kind":"toggle","target":{"kind":"window"},"enabled":true,"checked":true}},
            "children":[{"id":2,"type":"button","icon":"brush","w":40,"h":30,
              "context":[{"label":"4 px","verb":"size:4"},{"label":"8 px","verb":"size:8"}]}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 2));
    g.context(&mut host, &ctx, at.0, at.1).expect("it has one");
    let entries = &host.popup(1).unwrap().levels[0].entries;
    use crate::host::menu::EntryKind;
    let on = entries.iter().map(|e| {
        matches!(
            e.kind,
            EntryKind::Check(true) | EntryKind::Radio { on: true, .. }
        )
    });
    assert_eq!(on.collect::<Vec<_>>(), [false, true]);
    let row = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap()[0].rows[0];
    let effects = click(&mut g, &mut host, &ctx, mid(row));
    assert!(emitted(&effects, 2).is_empty(), "{effects:?}");
    let said = OscType::String("size:4".into());
    assert!(emitted(&effects, 1).iter().any(|args| args.contains(&said)));
}

/// **A verb the window behind a dialog has disabled is not refused there**: it
/// was not asked of it, and once the dialog is gone it is.
#[test]
fn a_disabled_verb_behind_a_dialog_says_nothing() {
    for (open, said) in [(1, false), (0, true)] {
        let mut host = host_from(&format!(
            r#"{{"type":"window","actions":{{
                  "save":{{"kind":"command","target":{{"kind":"window"}},"enabled":false,
                         "reason":"no file is open"}}}},
                "children":[
                {{"id":10,"type":"layout","modal":1,"open":{open},"w":300,"h":200,"children":[
                    {{"id":11,"type":"button","label":"OK","default":1}}]}}]}}"#
        ));
        let mut g = Gestures::default();
        let mut ctx = ctx();
        ctx.ctrl = true;
        g.press_key(&mut host, &ctx, Key::Char('s'), None);
        let statuses = host.statuses();
        let refused = statuses
            .get(&1)
            .is_some_and(|s| s.lines().any(|l| l.text.contains("no file is open")));
        assert_eq!(refused, said, "a dialog up: {open}");
    }
}

/// **An icon with more to choose from says so**, whichever button opens it:
/// a word needs no mark, nor does an icon with nothing behind it. In a build
/// that cannot stroke a path there are no icons, and the button is a word.
#[cfg(feature = "notation")]
#[test]
fn an_icon_with_options_is_marked() {
    let host = host_from(
        r#"{"type":"window","children":[
            {"id":2,"type":"button","icon":"brush","context":[{"label":"4 px","verb":"size:4"}]},
            {"id":3,"type":"button","icon":"brush","menu":[{"label":"4 px","verb":"size:4"}]},
            {"id":4,"type":"button","icon":"brush"},
            {"id":5,"type":"button","icon":"brush","context":[]},
            {"id":6,"type":"button","label":"Grid","menu":[{"label":"1/4","verb":"grid:4"}]}]}"#,
    );
    let tree = host.window_def(1).unwrap();
    let marked: Vec<i32> = tree
        .descendants()
        .filter(|w| w.has_more())
        .filter_map(|w| w.id)
        .collect();
    assert_eq!(marked, [2, 3]);
}

#[test]
fn the_secondary_button_opens_the_context_menu_at_the_pointer() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 5));
    let effects = g.context(&mut host, &ctx, at.0, at.1).expect("it has one");
    assert!(redraws(&effects));
    assert_eq!(host.popup(1).unwrap().owner, Owner::Context(5));
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert_eq!(
        (placed[0].rect.x as f64, placed[0].rect.y as f64),
        (at.0 as f32 as f64, at.1 as f32 as f64)
    );
    let effects = click(&mut g, &mut host, &ctx, mid(placed[0].rows[0]));
    assert_eq!(
        emitted(&effects, 5),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("reset".into())
        ]]
    );
    // Where nothing under the pointer carries one, there is no request.
    let nowhere = mid(rect_of(&host, &ctx, 9));
    assert!(g.context(&mut host, &ctx, nowhere.0, nowhere.1).is_none());
}

#[test]
fn a_button_that_carries_a_menu_opens_it_instead_of_firing() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let ctx = ctx();
    let button = rect_of(&host, &ctx, 6);
    let effects = click(&mut g, &mut host, &ctx, mid(button));
    assert!(emitted(&effects, 6).is_empty(), "the press is the menu's");
    assert_eq!(host.popup(1).unwrap().owner, Owner::Button(6));
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert_eq!(placed[0].rect.y, button.y + button.h);
    let effects = click(&mut g, &mut host, &ctx, mid(placed[0].rows[1]));
    assert_eq!(emitted(&effects, 6)[0][1], OscType::String("Join".into()));
}

/// **A button's list shows the window's actions as the bar does**, the choice
/// in force checked, and a pick of one performs it: the window's verb is what
/// its owner hears, and not a report of the button's.
#[test]
fn a_buttons_list_performs_the_windows_actions() {
    let mut host = host_from(
        r#"{"type":"window","actions":{
             "beat":{"kind":"choice","group":"grid","target":{"kind":"window"},
                     "enabled":true,"checked":true},
             "bar":{"kind":"choice","group":"grid","target":{"kind":"window"},
                    "enabled":true,"checked":false}},
            "children":[{"id":6,"type":"button","label":"Grid","menu":[
              {"label":"Beat","verb":"beat"},{"label":"Bar","verb":"bar"},
              {"label":"Other","verb":"other"}]}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    let button = mid(rect_of(&host, &ctx, 6));
    click(&mut g, &mut host, &ctx, button);
    let list = &host.popup(1).expect("a list").levels[0].entries;
    let marked: Vec<bool> = list.iter().map(crate::host::menu::Entry::marked).collect();
    assert_eq!(marked, [true, false, false]);
    let row = |host: &Host, i: usize| {
        let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
        mid(placed[0].rows[i])
    };
    let at = row(&host, 1);
    let effects = click(&mut g, &mut host, &ctx, at);
    assert!(emitted(&effects, 6).is_empty());
    assert_eq!(emitted(&effects, 1), [[OscType::String("bar".into())]]);
    click(&mut g, &mut host, &ctx, button);
    let at = row(&host, 2);
    let effects = click(&mut g, &mut host, &ctx, at);
    assert_eq!(emitted(&effects, 6)[0][1], OscType::String("other".into()));
}

/// A finger held still is the context request a finger has no second button
/// for; the press it grew out of is let go of without a click.
#[test]
fn a_press_held_still_by_a_finger_asks_for_the_context_menu() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    ctx.touch = true;
    ctx.now_ms = 1000.0;
    let at = mid(rect_of(&host, &ctx, 5));
    // On the toggle's box, at its left.
    let at = (rect_of(&host, &ctx, 5).x as f64 + 6.0, at.1);
    g.press(&mut host, &ctx, at.0, at.1);
    assert!(g.pending(), "the hold is armed");
    ctx.now_ms = 1200.0;
    assert!(g.elapsed(&mut host, &ctx).is_empty(), "not long enough yet");
    ctx.now_ms = 1600.0;
    let effects = g.elapsed(&mut host, &ctx);
    assert!(redraws(&effects));
    assert_eq!(host.popup(1).unwrap().owner, Owner::Context(5));
    assert!(!g.pending() && !g.dragging());
}

#[test]
fn a_hold_that_moved_is_a_drag_and_asks_for_nothing() {
    let mut host = host_from(BAR);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    ctx.touch = true;
    ctx.now_ms = 1000.0;
    let r = rect_of(&host, &ctx, 5);
    g.press(&mut host, &ctx, r.x as f64 + 6.0, mid(r).1);
    g.drag_to(&mut host, &ctx, r.x as f64 + 80.0, mid(r).1);
    ctx.now_ms = 2000.0;
    g.elapsed(&mut host, &ctx);
    assert!(host.popup(1).is_none());
}

const TIPS: &str = r#"{"type":"window","margin":0,"flow":"row","children":[
    {"id":5,"type":"button","label":"A","w":60,"tip":"the first tool"},
    {"id":6,"type":"button","label":"B","w":60,"tip":"the second tool"},
    {"id":7,"type":"button","label":"C","w":60}]}"#;

fn tip_of(host: &Host) -> Option<String> {
    host.popups(1)?.tip.as_ref().map(|t| t.text.clone())
}

#[test]
fn a_tip_shows_once_the_pointer_has_rested_and_goes_when_it_leaves() {
    let mut host = host_from(TIPS);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    ctx.now_ms = 1000.0;
    let a = mid(rect_of(&host, &ctx, 5));
    g.motion(&mut host, &ctx, a.0, a.1);
    assert!(g.pending(), "the wait started");
    assert_eq!(tip_of(&host), None);
    ctx.now_ms = 1300.0;
    g.elapsed(&mut host, &ctx);
    assert_eq!(tip_of(&host), None, "it has not rested long enough");
    ctx.now_ms = 1700.0;
    assert!(redraws(&g.elapsed(&mut host, &ctx)));
    assert_eq!(tip_of(&host).as_deref(), Some("the first tool"));
    assert!(!g.pending());
    // Onto the next tool while one is up: its tip shows at once.
    let b = mid(rect_of(&host, &ctx, 6));
    g.motion(&mut host, &ctx, b.0, b.1);
    assert_eq!(tip_of(&host).as_deref(), Some("the second tool"));
    // Onto a widget with none: it goes.
    let c = mid(rect_of(&host, &ctx, 7));
    assert!(redraws(&g.motion(&mut host, &ctx, c.0, c.1)));
    assert_eq!(tip_of(&host), None);
}

/// **A tool's tip shows the key of its verb**, read from the key table as the
/// tip comes up: the chord the table binds, the one a rebinding left, and
/// nothing for a verb no key performs or a button that is no tool.
#[test]
fn a_tool_s_tip_shows_the_key_of_its_verb() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"row","children":[
            {"id":5,"type":"button","label":"L","w":60,"verb":"loop","tip":"Loop"},
            {"id":6,"type":"button","label":"X","w":60,"verb":"export","tip":"Export"},
            {"id":7,"type":"button","label":"B","w":60,"tip":"a plain button"},
            {"id":8,"type":"toggle","label":"T","w":60,"tip":"Loop the score","shortcut":"loop"}]}"#,
    );
    let ctx = ctx();
    let tip = |host: &Host, id: i32| {
        let at = mid(rect_of(host, &ctx, id));
        host.tip_at(1, ctx.fb_w, ctx.fb_h, at.0, at.1)
            .map(|t| (t.text, t.key))
    };
    let pair = |text: &str, key: Option<&str>| Some((text.to_string(), key.map(str::to_string)));
    assert_eq!(tip(&host, 5), pair("Loop", Some("L")));
    assert_eq!(tip(&host, 6), pair("Export", None), "no key performs it");
    assert_eq!(tip(&host, 7), pair("a plain button", None));
    // a latch is no tool: it names the verb whose key presses it
    assert_eq!(tip(&host, 8), pair("Loop the score", Some("L")));
    let table = serde_json::json!({"loop": "Ctrl+L", "export": "F9"});
    host.keys.overlay_json(table.as_object().unwrap());
    assert_eq!(tip(&host, 5), pair("Loop", Some("Ctrl+L")));
    assert_eq!(tip(&host, 6), pair("Export", Some("F9")));
}

#[test]
fn a_press_a_key_and_the_wheel_take_a_tip_down() {
    let mut host = host_from(TIPS);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    ctx.now_ms = 1000.0;
    let a = mid(rect_of(&host, &ctx, 5));
    g.motion(&mut host, &ctx, a.0, a.1);
    ctx.now_ms = 2000.0;
    g.elapsed(&mut host, &ctx);
    assert!(tip_of(&host).is_some());
    assert!(redraws(&g.key_began(&mut host, &ctx)));
    assert_eq!(tip_of(&host), None);

    g.motion(&mut host, &ctx, a.0 + 1.0, a.1);
    ctx.now_ms = 3000.0;
    g.elapsed(&mut host, &ctx);
    assert!(tip_of(&host).is_some());
    g.press(&mut host, &ctx, a.0, a.1);
    assert_eq!(tip_of(&host), None);
    g.release(&mut host, &ctx, a.0, a.1);

    // and the wheel, which may scroll what it was of from under the pointer
    g.motion(&mut host, &ctx, a.0, a.1);
    ctx.now_ms = 5000.0;
    g.elapsed(&mut host, &ctx);
    assert!(tip_of(&host).is_some());
    assert!(redraws(&g.wheel(&mut host, &ctx, a.0, a.1, 1.0)));
    assert_eq!(tip_of(&host), None);
}

/// The control under the pointer is the hovered one, and the window repaints
/// when that **changes** -- not at every pixel of the way across it.
#[test]
fn the_hovered_control_changes_on_entering_and_leaving_only() {
    let mut host = host_from(TIPS);
    let mut g = Gestures::default();
    let ctx = ctx();
    let c = mid(rect_of(&host, &ctx, 7));
    assert!(redraws(&g.motion(&mut host, &ctx, c.0, c.1)));
    assert_eq!(host.popups(1).unwrap().hover, Some(7));
    assert!(!redraws(&g.motion(&mut host, &ctx, c.0 + 2.0, c.1)));
    assert!(redraws(&g.hover(&mut host, &ctx, None)));
    assert_eq!(host.popups(1).unwrap().hover, None);
}

/// A disabled widget is out of the hand's reach, and so is everything inside a
/// disabled container.
#[test]
fn a_disabled_widget_takes_no_press_and_no_focus() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","children":[
            {"id":5,"type":"toggle","label":"off","h":32,"enabled":false},
            {"id":6,"type":"layout","flow":"col","h":40,"enabled":false,"children":[
                {"id":7,"type":"toggle","label":"inside","h":32}]},
            {"id":8,"type":"toggle","label":"on","h":32}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    for id in [5, 7] {
        let r = rect_of(&host, &ctx, id);
        click(&mut g, &mut host, &ctx, (r.x as f64 + 6.0, mid(r).1));
        assert_eq!(value_of(&host, id), Some(OscType::Int(0)), "widget {id}");
    }
    let r = rect_of(&host, &ctx, 8);
    click(&mut g, &mut host, &ctx, (r.x as f64 + 6.0, mid(r).1));
    assert_eq!(value_of(&host, 8), Some(OscType::Int(1)));
}

const PANEL: &str = r#"{"type":"window","margin":0,"flow":"col","children":[
    {"id":5,"type":"button","label":"fire","h":32},
    {"id":6,"type":"toggle","label":"on","h":32},
    {"id":7,"type":"slider","h":40,"min":0,"max":10,"step":1,"value":5},
    {"id":8,"type":"choice","h":32,"options":["a","b","c"]}]}"#;

fn press_key(g: &mut Gestures, host: &mut Host, ctx: &GestureCtx, k: Key) -> Vec<GestureEffect> {
    g.key(host, ctx, k).unwrap_or_default()
}

/// Every control is a stop on the ring and is worked from the keyboard, by the
/// standard keys -- and none of them reports the focus it took, since its
/// event stream is its value.
#[test]
fn every_control_takes_the_focus_and_answers_the_standard_keys() {
    let mut host = host_from(PANEL);
    let mut g = Gestures::default();
    let ctx = ctx();
    // Tab enters the ring at the button; nothing is said about the focus.
    let e = press_key(&mut g, &mut host, &ctx, Key::Tab);
    assert_eq!(host.focused(), Some((1, 5)));
    assert!(
        emitted(&e, 5).is_empty(),
        "a control's focus is silent: {e:?}"
    );
    // Space is a click: the gate opens and closes, and the command fires.
    let e = emitted(&press_key(&mut g, &mut host, &ctx, Key::Char(' ')), 5);
    assert!(e.contains(&vec![OscType::String("press".into())]));
    assert!(e.contains(&vec![OscType::String("click".into())]));
    assert!(e.contains(&vec![OscType::Int(1)]) && e.contains(&vec![OscType::Int(0)]));
    // Enter flips the toggle.
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    press_key(&mut g, &mut host, &ctx, Key::Enter);
    assert_eq!(value_of(&host, 6), Some(OscType::Int(1)));
    // The arrows step the slider on its own grid.
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    press_key(&mut g, &mut host, &ctx, Key::Right);
    assert_eq!(value_of(&host, 7), Some(OscType::Float(6.0)));
    // ...and move the choice; Enter opens its list.
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    let e = press_key(&mut g, &mut host, &ctx, Key::Down);
    assert_eq!(emitted(&e, 8), vec![vec![OscType::Int(1)]]);
    press_key(&mut g, &mut host, &ctx, Key::Enter);
    assert_eq!(
        host.popup(1).map(|s| s.owner.clone()),
        Some(Owner::Element(8))
    );
}

#[test]
fn a_press_on_a_control_gives_it_the_focus_without_saying_so() {
    let mut host = host_from(PANEL);
    let mut g = Gestures::default();
    let ctx = ctx();
    let r = rect_of(&host, &ctx, 7);
    let effects = click(&mut g, &mut host, &ctx, mid(r));
    assert_eq!(host.focused(), Some((1, 7)));
    let said = emitted(&effects, 7);
    let focus = OscType::String("focus".into());
    assert!(said.iter().all(|args| args[0] != focus), "{said:?}");
}

/// **`Home` after a fader is turned by hand is the window's**, which nothing
/// on the screen denies: the arrows still step it, and one the keyboard
/// reached goes to its ends.
#[test]
fn a_control_a_press_turned_leaves_home_and_end_to_the_window() {
    let mut host = host_from(PANEL);
    let mut g = Gestures::default();
    let ctx = ctx();
    let r = rect_of(&host, &ctx, 7);
    click(&mut g, &mut host, &ctx, mid(r));
    press_key(&mut g, &mut host, &ctx, Key::Right);
    let turned = value_of(&host, 7);
    for key in [Key::Home, Key::End] {
        press_key(&mut g, &mut host, &ctx, key);
        assert_eq!(value_of(&host, 7), turned);
    }
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    host.focus(1, 7);
    press_key(&mut g, &mut host, &ctx, Key::Home);
    assert_ne!(value_of(&host, 7), turned, "reached by the keyboard");
}

/// **A copy and a paste after a control is turned by hand are the
/// window's**, where the window offers them: nothing on the screen says the
/// control has them. One the keyboard reached, and one in a window that
/// offers none, copies its value.
#[test]
fn a_control_a_press_turned_leaves_the_clipboard_to_the_window() {
    let window = |actions: &str| {
        host_from(&format!(
            r#"{{"type":"window","margin":0,{actions}"children":[
                {{"id":7,"type":"slider","min":0.0,"max":10.0,"value":2.5}},
                {{"id":8,"type":"number","min":0.0,"max":10.0,"value":2.5}}]}}"#
        ))
    };
    let offers = r#""actions":{"copy":
        {"kind":"command","target":{"kind":"window"},"enabled":true}},"#;
    let ctx = ctx();
    let copied = |host: &mut Host, id: i32, pressed: bool| {
        let mut g = Gestures::default();
        let (x, y) = mid(rect_of(host, &ctx, id));
        if pressed {
            g.press(host, &ctx, x, y);
            g.drag_to(host, &ctx, x, y - 12.0);
            g.release(host, &ctx, x, y - 12.0);
        } else {
            press_key(&mut g, host, &ctx, Key::Tab);
            host.focus(1, id);
        }
        host.clipboard.set_text("before");
        let effects = g.command(host, &ctx, "copy");
        let copy = OscType::String("copy".into());
        let asked = (emitted(&effects, 1).iter()).any(|args| args.first() == Some(&copy));
        (host.clipboard.text() != "before", asked)
    };
    for id in [7, 8] {
        assert_eq!(copied(&mut window(offers), id, true), (false, true), "{id}");
        assert_eq!(
            copied(&mut window(offers), id, false),
            (true, false),
            "{id}"
        );
        assert_eq!(copied(&mut window(""), id, true), (true, false), "{id}");
    }
}

// ---- what a container shows of itself ----

const SECTION: &str = r#"{"type":"window","margin":0,"flow":"col","status":false,"children":[
    {"id":2,"type":"layout","title":"Filter","collapsed":false,"flow":"col","children":[
        {"id":3,"type":"toggle","label":"inside","h":32}]},
    {"id":4,"type":"label","text":"after","weight":1}]}"#;

#[test]
fn a_press_on_a_sections_title_folds_it_and_reports_the_change() {
    let mut host = host_from(SECTION);
    let mut g = Gestures::default();
    let ctx = ctx();
    let strip = rect_of(&host, &ctx, 2);
    let at = (strip.x as f64 + 20.0, strip.y as f64 + 4.0);
    let effects = click(&mut g, &mut host, &ctx, at);
    assert_eq!(
        emitted(&effects, 2),
        vec![vec![OscType::String("collapsed".into()), OscType::Int(1)]]
    );
    let placed = host.layout_window(1, ctx.fb_w, ctx.fb_h).unwrap();
    assert!(
        placed.iter().all(|p| p.widget.id != Some(3)),
        "its content is no longer placed"
    );
    drop(placed);
    // The state is the prop: a query reads it back.
    let info = host.window_def(1).unwrap().find(2).unwrap().info();
    assert!(info.contains(&("collapsed".into(), serde_json::json!(true))));
    // The same press again unfolds it.
    let effects = click(&mut g, &mut host, &ctx, at);
    assert_eq!(emitted(&effects, 2)[0][1], OscType::Int(0));
    assert_eq!(value_of(&host, 3), Some(OscType::Int(0)), "it is back");
}

const SPLIT_ROW: &str = r#"{"type":"window","margin":0,"gap":6,"flow":"row","split":true,
    "status":false,"children":[
    {"id":2,"type":"layout","children":[]},
    {"id":3,"type":"layout","children":[]},
    {"id":4,"type":"layout","children":[]}]}"#;

#[test]
fn dragging_a_divider_trades_room_between_its_two_neighbours() {
    let mut host = host_from(SPLIT_ROW);
    let mut g = Gestures::default();
    let ctx = ctx();
    let widths =
        |host: &Host| -> Vec<f32> { [2, 3, 4].map(|id| rect_of(host, &ctx, id).w).to_vec() };
    let before = widths(&host);
    assert!(before.iter().all(|w| (*w - before[0]).abs() < 0.01), "even");
    let gap = rect_of(&host, &ctx, 2);
    let at = ((gap.x + gap.w + 3.0) as f64, 100.0);
    g.press(&mut host, &ctx, at.0, at.1);
    assert!(g.dragging(), "the gap is a divider");
    g.drag_to(&mut host, &ctx, at.0 + 50.0, at.1);
    let during = widths(&host);
    assert!((during[0] - before[0] - 50.0).abs() < 0.5, "{during:?}");
    assert!((during[1] - before[1] + 50.0).abs() < 0.5, "{during:?}");
    assert!(
        (during[2] - before[2]).abs() < 0.5,
        "the third is not touched"
    );
    let effects = g.release(&mut host, &ctx, at.0 + 50.0, at.1);
    let report = &emitted(&effects, 1)[0];
    assert_eq!(report[0], OscType::String("split".into()));
    assert_eq!(report.len(), 4, "a size per child");
    // What it wrote reads back as the props they are.
    let info = host.window_def(1).unwrap().find(2).unwrap().info();
    assert!(info.iter().any(|(k, _)| k == "weight"), "{info:?}");
    // And it stops at the least a neighbour is left with.
    g.press(&mut host, &ctx, at.0 + 50.0, at.1);
    g.drag_to(&mut host, &ctx, at.0 + 5000.0, at.1);
    let squeezed = widths(&host);
    assert!(
        squeezed[1] >= host.metrics_for(1).control_h - 0.5,
        "{squeezed:?}"
    );
}

const SCROLLED: &str = r#"{"type":"window","margin":0,"status":false,"children":[
    {"id":2,"type":"plane","bars":true,"zoom":false,"axis":"y","margin":0,
     "content_w":600,"content_h":2000,"children":[
        {"id":3,"type":"label","text":"far down","x":0,"y":1500,"w":100,"h":30}]}]}"#;

fn view_y(host: &Host) -> f64 {
    match &host.window_def(1).unwrap().find(2).unwrap().kind {
        crate::host::widget::WidgetKind::Scroll { view, .. } => view.view_y,
        other => panic!("not a plane: {other:?}"),
    }
}

/// **Tab brings what it reaches into view**: a field past the edge of the
/// plane that holds it is scrolled to, and back to the first one.
#[test]
fn tab_scrolls_a_plane_to_the_field_it_reaches() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"status":false,"children":[
        {"id":2,"type":"plane","zoom":false,"axis":"y","margin":0,"content_h":2000,"children":[
            {"id":3,"type":"text","value":"a","x":0,"y":0,"w":100,"h":30},
            {"id":4,"type":"text","value":"b","x":0,"y":1500,"w":100,"h":30}]}]}"#,
    );
    let mut g = Gestures::default();
    let ctx = ctx();
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    assert_eq!(view_y(&host), 0.0, "the first is seen already");
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    let seen = view_y(&host);
    assert!((1130.0..=1500.0).contains(&seen), "{seen}");
    let mut back = ctx;
    back.shift = true;
    press_key(&mut g, &mut host, &back, Key::Tab);
    assert_eq!(view_y(&host), 0.0);
}

#[test]
fn dragging_a_scroll_bars_thumb_pans_the_plane() {
    let mut host = host_from(SCROLLED);
    let mut g = Gestures::default();
    let ctx = ctx();
    // The thumb stands at the top of the bar along the right edge.
    g.press(&mut host, &ctx, 597.0, 10.0);
    assert!(g.dragging());
    let effects = g.drag_to(&mut host, &ctx, 597.0, 110.0);
    assert!(view_y(&host) > 300.0, "it moved: {}", view_y(&host));
    assert!(
        emitted(&effects, 2)
            .iter()
            .any(|a| a[0] == OscType::String("view".into()))
    );
    g.release(&mut host, &ctx, 597.0, 110.0);
    // A press on the groove, off the thumb, brings the thumb there.
    g.press(&mut host, &ctx, 597.0, 395.0);
    g.release(&mut host, &ctx, 597.0, 395.0);
    assert!(
        (view_y(&host) - 1600.0).abs() < 1.0,
        "the end: {}",
        view_y(&host)
    );
}

const DIALOG: &str = r#"{"type":"window","margin":0,"flow":"col","status":false,"children":[
    {"id":2,"type":"toggle","label":"behind","h":32},
    {"id":3,"type":"layout","modal":true,"w":240,"h":120,"flow":"col","children":[
        {"id":4,"type":"label","text":"Discard the take?"},
        {"id":5,"type":"toggle","label":"in the dialog","h":32}]}]}"#;

/// A dialog takes every press while it exists: what is behind it is out of
/// reach of the pointer and of the keyboard alike.
#[test]
fn nothing_behind_a_dialog_can_be_reached() {
    let mut host = host_from(DIALOG);
    let mut g = Gestures::default();
    let ctx = ctx();
    let behind = rect_of(&host, &ctx, 2);
    click(
        &mut g,
        &mut host,
        &ctx,
        (behind.x as f64 + 6.0, mid(behind).1),
    );
    assert_eq!(
        value_of(&host, 2),
        Some(OscType::Int(0)),
        "the press went nowhere"
    );
    let inside = rect_of(&host, &ctx, 5);
    click(
        &mut g,
        &mut host,
        &ctx,
        (inside.x as f64 + 6.0, mid(inside).1),
    );
    assert_eq!(value_of(&host, 5), Some(OscType::Int(1)));
    // The ring is the dialog's: Tab cannot walk behind it.
    host.clear_focus();
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    assert_eq!(host.focused(), Some((1, 5)));
    // Freed, the window is in reach again.
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_FREE.into(),
            args: vec![OscType::Int(3)],
        }),
        from(),
    );
    click(
        &mut g,
        &mut host,
        &ctx,
        (behind.x as f64 + 6.0, mid(behind).1),
    );
    assert_eq!(value_of(&host, 2), Some(OscType::Int(1)));
}

/// A dialog defined into a holder, the way an application opens one, is freed
/// by its own id -- and the holder takes another the next time. Both went
/// nowhere when a redefined widget was cut off from its window.
#[test]
fn a_dialog_defined_into_a_holder_closes_when_freed_and_opens_again() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","status":false,"children":[
            {"id":2,"type":"toggle","label":"behind","h":32},
            {"id":3,"type":"layout","h":0}]}"#,
    );
    let ctx = ctx();
    let open = |host: &mut Host, n: i32| {
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_DEF.into(),
                args: vec![
                    OscType::Int(3),
                    OscType::String(format!(
                        r#"{{"type":"layout","h":0,"children":[
                            {{"id":{n},"type":"layout","modal":1,"w":200,"h":100,"children":[
                                {{"id":{},"type":"button","label":"OK"}}]}}]}}"#,
                        n + 1
                    )),
                ],
            }),
            from(),
        );
    };
    let up = |host: &Host| {
        let placed = host.layout_window(1, ctx.fb_w, ctx.fb_h).unwrap();
        crate::host::chrome::modal_start(&placed).and_then(|i| placed[i].widget.id)
    };
    open(&mut host, 10);
    assert_eq!(up(&host), Some(10));
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_FREE.into(),
            args: vec![OscType::Int(10)],
        }),
        from(),
    );
    assert_eq!(up(&host), None, "freed, it is gone from the window");
    open(&mut host, 20);
    assert_eq!(up(&host), Some(20), "and the holder takes the next one");
    // Escape asks it to go, and closes nothing else.
    let mut g = Gestures::default();
    let e = press_key(&mut g, &mut host, &ctx, Key::Escape);
    assert_eq!(
        emitted(&e, 20),
        vec![vec![OscType::String("cancel".into())]]
    );
}

/// A titled dialog ends its strip in a close mark, which asks it to go the
/// way Escape does.
#[test]
fn a_dialogs_close_mark_asks_it_to_go() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","status":false,"children":[
            {"id":5,"type":"layout","modal":1,"title":"About","w":200,"h":100,"children":[
                {"id":6,"type":"label","text":"x"}]}]}"#,
    );
    let ctx = ctx();
    let mark = {
        let placed = host.layout_window(1, ctx.fb_w, ctx.fb_h).unwrap();
        let p = placed.iter().find(|p| p.widget.id == Some(5)).unwrap();
        crate::host::chrome::close_mark(p).expect("a titled dialog has one")
    };
    let mut g = Gestures::default();
    let e = click(&mut g, &mut host, &ctx, mid(mark));
    assert_eq!(emitted(&e, 5), vec![vec![OscType::String("cancel".into())]]);
}

/// A widget defined into an open window inherits the window's theme group --
/// the dialog an application opens draws in the window's colors.
#[test]
fn a_subtree_defined_into_a_window_takes_the_windows_theme() {
    let mut host = host_from(
        r##"{"type":"window","theme":{"popup":"#ff0000"},"status":false,"children":[
            {"id":3,"type":"layout","h":0}]}"##,
    );
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(3),
                OscType::String(
                    r#"{"type":"layout","children":[{"id":4,"type":"layout","modal":1}]}"#.into(),
                ),
            ],
        }),
        from(),
    );
    let dialog = host.window_def(1).unwrap().find(4).unwrap();
    let theme = dialog.theme.as_deref().expect("resolved");
    assert_eq!(theme.popup, [1.0, 0.0, 0.0, 1.0]);
}

const FIELD: &str = r#"{"type":"window","margin":0,"flow":"col","children":[
    {"id":5,"type":"text","h":32,"value":"hello world"},
    {"id":6,"type":"text","h":32,"context":[{"label":"Mine","verb":"mine"}]}]}"#;

/// **A field's secondary button opens the standard edit menu** -- the host's,
/// where the field carries no `context` of its own -- and a pick is the edit
/// itself: Cut puts the selection on the clipboard and takes it out.
#[test]
fn a_field_has_the_standard_edit_menu_and_a_pick_edits() {
    let mut host = host_from(FIELD);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let at = mid(rect_of(&host, &ctx, 5));
    // A triple click selects the line, which turns Cut, Copy and Delete on.
    for t in [1_000.0, 1_100.0, 1_200.0] {
        ctx.now_ms = t;
        click(&mut g, &mut host, &ctx, at);
    }
    g.context(&mut host, &ctx, at.0, at.1)
        .expect("a menu opened");
    let stack = host.popup(1).expect("open");
    assert_eq!(stack.owner, Owner::Edit(5));
    let labels: Vec<(&str, bool)> = stack.levels[0]
        .entries
        .iter()
        .filter(|e| !e.is_separator())
        .map(|e| (e.label.as_str(), e.enabled))
        .collect();
    assert_eq!(
        labels,
        [
            ("Cut", true),
            ("Copy", true),
            ("Paste", true),
            ("Delete", true),
            ("Select All", true)
        ]
    );
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    ctx.now_ms = 5_000.0;
    let effects = click(&mut g, &mut host, &ctx, mid(placed[0].rows[0]));
    assert!(host.popup(1).is_none());
    assert_eq!(
        host.clipboard.text(),
        "hello world",
        "cut onto the clipboard"
    );
    assert_eq!(
        emitted(&effects, 5),
        vec![vec![OscType::String(String::new())]],
        "and out of the field"
    );
    // A field with a `context` of its own opens that one instead.
    let other = mid(rect_of(&host, &ctx, 6));
    g.context(&mut host, &ctx, other.0, other.1);
    assert_eq!(host.popup(1).unwrap().owner, Owner::Context(6));
}

/// **The middle button pastes the primary selection at the pointer**: a word
/// selected in one field goes into the other where the button was pressed.
#[test]
fn the_middle_button_pastes_the_selection_where_it_is_pressed() {
    let mut host = host_from(FIELD);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let from = rect_of(&host, &ctx, 5);
    let word = (from.x as f64 + 8.0, mid(from).1);
    for t in [1_000.0, 1_100.0] {
        ctx.now_ms = t;
        click(&mut g, &mut host, &ctx, word);
    }
    assert_eq!(host.clipboard.primary().as_deref(), Some("hello"));
    let into = rect_of(&host, &ctx, 6);
    let effects = g.middle(&mut host, &ctx, mid(into).0, mid(into).1);
    assert_eq!(host.focused(), Some((1, 6)), "the field takes the focus");
    assert!(
        emitted(&effects, 6).contains(&vec![OscType::String("hello".into())]),
        "{effects:?}"
    );
}

/// **A dialog is as tall as the sizes its rows declare**, heavy views
/// included. A spectrogram or a canvas wants no height of its own, so a dialog
/// that measured only what its rows wanted took half the window instead, and
/// the button under them was drawn outside its frame -- where a press is a
/// press behind the dialog, and goes nowhere.
#[test]
fn a_dialog_holding_heavy_views_reaches_its_last_row() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","status":false,"children":[
            {"id":2,"type":"spectrogram","data":[0.0,0.5,0.0,-0.5],"weight":1},
            {"id":5,"type":"layout","modal":1,"title":"T","flow":"col","w":520,"hug":1,"frame":1,"children":[
                {"id":6,"type":"label","text":"x"},
                {"id":7,"type":"spectrogram","data":[0.0,0.5,0.0,-0.5],"h":160},
                {"id":8,"type":"canvas","h":120},
                {"id":9,"type":"button","label":"Close"}]}]}"#,
    );
    let ctx = ctx();
    let dialog = rect_of(&host, &ctx, 5);
    let close = rect_of(&host, &ctx, 9);
    assert!(
        close.y >= dialog.y && close.y + close.h <= dialog.y + dialog.h,
        "the last row {close:?} is inside the dialog {dialog:?}"
    );
    let mut g = Gestures::default();
    let e = click(&mut g, &mut host, &ctx, mid(close));
    assert!(
        emitted(&e, 9).contains(&vec![OscType::String("click".into())]),
        "the press reached the button: {:?}",
        emitted(&e, 9)
    );
}

/// **A window's scopes are read before the table**: in a window whose `keys`
/// name note entry, `E` is that scope's pitch where everywhere else it is the
/// host's `split`, and Escape -- with no dialog up and no element that takes
/// it -- is the scope's to bind rather than the front's close.
#[test]
fn a_windows_key_scopes_are_read_before_the_table() {
    let mut host = host_from(&scoped(
        r#"{"type":"window","keys":["score","note_entry"],"children":[
            {"id":5,"type":"label","text":"x"}]}"#,
    ));
    let mut g = Gestures::default();
    let ctx = ctx();
    let effects = g
        .press_key(&mut host, &ctx, Key::Char('e'), None)
        .expect("consumed");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![OscType::String("pitch_e".into())]]
    );
    let effects = g
        .press_key(&mut host, &ctx, Key::Escape, None)
        .expect("the scope's, not the front's");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![OscType::String("entry_off".into())]]
    );
    // a list rides a scalar wire as its JSON string
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_SET.into(),
            args: vec![
                OscType::Int(1),
                OscType::String("keys".into()),
                OscType::String(r#"["note_entry"]"#.into()),
            ],
        }),
        from(),
    );
    assert_eq!(host.window_keys(1), vec!["note_entry".to_string()]);
    // the scopes go with the prop, and Escape is the front's again
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_SET.into(),
            args: vec![
                OscType::Int(1),
                OscType::String("keys".into()),
                OscType::String("score".into()),
            ],
        }),
        from(),
    );
    assert_eq!(host.window_keys(1), vec!["score".to_string()]);
    // one key, another verb: outside note entry Escape lets the selection go
    let effects = g
        .press_key(&mut host, &ctx, Key::Escape, None)
        .expect("the score's own");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![OscType::String("deselect".into())]]
    );
    // and with no scope named it is the front's again
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_SET.into(),
            args: vec![
                OscType::Int(1),
                OscType::String("keys".into()),
                OscType::String("[]".into()),
            ],
        }),
        from(),
    );
    assert!(host.window_keys(1).is_empty());
    assert!(g.press_key(&mut host, &ctx, Key::Escape, None).is_none());
}

/// **F1 shows the window's keys**, in the middle of the window: a section
/// per scope in force and the table's own, read and never picked. A press
/// anywhere but its close mark is swallowed; the close mark and Escape take
/// it down.
#[test]
fn f1_shows_the_windows_keys_until_its_close_mark_or_escape() {
    let mut host = host_from(&scoped(
        r#"{"type":"window","margin":0,"flow":"col","keys":["score"],"children":[
            {"id":6,"type":"button","label":"under","weight":1}]}"#,
    ));
    let mut g = Gestures::default();
    let ctx = ctx();
    let effects = g
        .press_key(&mut host, &ctx, Key::F(1), None)
        .expect("consumed");
    assert!(
        emitted(&effects, 1).is_empty(),
        "the host's, not the owner's"
    );
    let stack = host.popup(1).expect("the sheet is up");
    assert_eq!(stack.owner, Owner::Keys);
    let labels: Vec<&str> = stack.levels[0]
        .entries
        .iter()
        .map(|e| e.label.as_str())
        .collect();
    assert!(labels.contains(&"Score") && labels.contains(&"Window"));
    assert!(labels.contains(&"Note entry on or off"));
    assert!(stack.levels[0].entries.iter().all(|e| !e.pickable()));
    // centred, with a strip that ends in the close mark
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let sheet = &placed[0];
    let mark = sheet.close().expect("the sheet has a close mark");
    let work = host.content_area(1, ctx.fb_w, ctx.fb_h);
    let mid_of = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let (sx, sy) = mid_of(sheet.rect);
    let (wx, wy) = mid_of(work);
    assert!(
        (sx - wx).abs() < 1.0 && (sy - wy).abs() < 1.0,
        "{:?} stands in the middle of {work:?}",
        sheet.rect
    );
    // a press on a row, and one off the sheet, leave it up and reach nothing
    let row = sheet.rows[1];
    let effects = click(&mut g, &mut host, &ctx, mid(row));
    assert!(emitted(&effects, 6).is_empty());
    assert!(host.popup(1).is_some(), "a row does not take it down");
    let effects = click(&mut g, &mut host, &ctx, (2.0, 2.0));
    assert!(
        emitted(&effects, 6).is_empty(),
        "the button under it is not reached"
    );
    assert!(host.popup(1).is_some(), "a press off it does not either");
    click(&mut g, &mut host, &ctx, mid(mark));
    assert!(host.popup(1).is_none(), "its close mark does");
    g.press_key(&mut host, &ctx, Key::F(1), None);
    assert!(host.popup(1).is_some());
    g.press_key(&mut host, &ctx, Key::Escape, None);
    assert!(host.popup(1).is_none(), "and so does Escape");
}

/// **A sheet taller than the window scrolls**: the arrows a row at a time,
/// Home and End to its ends, and never past them.
#[test]
fn the_key_sheet_scrolls_by_the_arrows_and_the_ends() {
    let mut host = host_from(&scoped(
        r#"{"type":"window","margin":0,"flow":"col","keys":["score","note_entry"],
            "children":[{"id":6,"type":"label","text":"x","weight":1}]}"#,
    ));
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 600, 240);
    g.press_key(&mut host, &ctx, Key::F(1), None);
    let placed = |host: &Host| host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap()[0].clone();
    let first = placed(&host);
    assert!(
        first.max_scroll > 0.0,
        "the sheet is longer than the window"
    );
    let work = host.content_area(1, ctx.fb_w, ctx.fb_h);
    assert!(
        first.rect.h <= work.h * crate::host::popup::CENTRE_FILL + 0.5,
        "and stands over it, not as tall as it: {:?} in {work:?}",
        first.rect
    );
    assert!(
        first.rows[0].y >= first.body().y,
        "the rows start under the strip"
    );
    g.press_key(&mut host, &ctx, Key::Down, None);
    assert!(placed(&host).scroll > 0.0);
    g.press_key(&mut host, &ctx, Key::End, None);
    assert_eq!(placed(&host).scroll, first.max_scroll);
    g.press_key(&mut host, &ctx, Key::Down, None);
    assert_eq!(placed(&host).scroll, first.max_scroll, "no further");
    g.press_key(&mut host, &ctx, Key::Up, None);
    assert!(placed(&host).scroll < first.max_scroll);
    g.press_key(&mut host, &ctx, Key::Home, None);
    assert_eq!(placed(&host).scroll, 0.0);
    assert!(host.popup(1).is_some(), "walking it never takes it down");
}

/// **A list that scrolls has the host's one bar**: a thumb no shorter than
/// a grip, room of its own beside the rows, and a drag of its thumb scrolls
/// the list as far as the thumb moves, picking nothing and closing nothing.
#[test]
fn a_list_that_scrolls_is_dragged_by_its_bar() {
    let mut host = host_from(&scoped(
        r#"{"type":"window","margin":0,"flow":"col","keys":["score","note_entry"],
            "children":[{"id":6,"type":"label","text":"x","weight":1}]}"#,
    ));
    let mut g = Gestures::default();
    let ctx = GestureCtx::new(1, 600, 240);
    g.press_key(&mut host, &ctx, Key::F(1), None);
    let placed = |host: &Host| host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap()[0].clone();
    let m = *host.metrics_for(1);
    let list = placed(&host);
    let bar = list.bar(&m).expect("a list that scrolls has a bar");
    assert!(bar.thumb.h >= m.handle_grip.min(bar.track.h));
    assert!(
        list.rows.iter().all(|r| r.x + r.w <= bar.track.x + 0.5),
        "the rows stop short of the bar"
    );
    let thumb = (f64::from(bar.thumb.x + 1.0), f64::from(bar.thumb.y + 2.0));
    g.press(&mut host, &ctx, thumb.0, thumb.1);
    assert!(g.dragging(), "the thumb is held");
    g.drag_to(&mut host, &ctx, thumb.0, thumb.1 + 40.0);
    g.release(&mut host, &ctx, thumb.0, thumb.1 + 40.0);
    assert!(placed(&host).scroll > 0.0, "it scrolled");
    assert!(host.popup(1).is_some(), "and the list stays");
}

/// **A window whose owner asks first is not closed by its close mark**: the
/// window reports `close` -- its bar's entry, where it has one -- and stays
/// until the owner frees it. A second request the owner has not answered
/// closes it; a window that does not ask closes at once.
#[test]
fn a_window_that_asks_first_reports_its_close_to_the_owner() {
    let mut g = Gestures::default();
    let ctx = ctx();
    let mut host = host_from(r#"{"type":"window","ask_close":true,"children":[]}"#);
    let effects = g.close(&mut host, &ctx).expect("the owner is asked");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![OscType::String("close".into())]]
    );
    assert!(
        g.close(&mut host, &ctx).is_none(),
        "asked again with no answer, it closes"
    );
    // an owner that answered is asked again
    g.close(&mut host, &ctx).expect("asked");
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: super::super::protocol::GUI_ACK.into(),
            args: vec![OscType::Int(1), OscType::Int(0)],
        }),
        from(),
    );
    assert!(g.close(&mut host, &ctx).is_some(), "asked, not closed");
    // a bar with a Close entry: the mark is that entry's pick
    let mut host = host_from(
        r#"{"type":"window","ask_close":true,
            "menu":[{"label":"File","menu":[{"label":"Close","verb":"close"}]}],"children":[]}"#,
    );
    let effects = g.close(&mut host, &ctx).expect("asked");
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("close".into())
        ]]
    );
    let mut host = host_from(r#"{"type":"window","children":[]}"#);
    assert!(g.close(&mut host, &ctx).is_none(), "it does not ask");
}

/// **A window that asks is told when it is activated and put away**, as its
/// `activated` verb, and one that does not ask hears nothing; neither says
/// anything on the status bar.
#[test]
fn a_window_that_asks_is_told_when_it_is_activated() {
    let mut g = Gestures::default();
    let ctx = ctx();
    let mut host = host_from(r#"{"type":"window","activation":true,"children":[]}"#);
    let came = g.activated(&mut host, &ctx, true).expect("told");
    assert_eq!(
        emitted(&came, 1),
        vec![vec![OscType::String("activated".into()), OscType::Int(1)]]
    );
    let went = g.activated(&mut host, &ctx, false).expect("told");
    assert_eq!(
        emitted(&went, 1),
        vec![vec![OscType::String("activated".into()), OscType::Int(0)]]
    );
    assert!(
        host.statuses().get(&1).is_none_or(|s| s.is_empty()),
        "no line said"
    );
    let mut quiet = host_from(r#"{"type":"window","children":[]}"#);
    assert!(g.activated(&mut quiet, &ctx, true).is_none());
}

/// **A row of tools is read across its gaps**: just after a tip went for
/// the pointer leaving its tool, the next tool's shows at once; later, it
/// waits again.
#[test]
fn tips_show_at_once_just_after_one_went() {
    let mut host = host_from(TIPS);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let (a, b, c) = (
        mid(rect_of(&host, &ctx, 5)),
        mid(rect_of(&host, &ctx, 6)),
        mid(rect_of(&host, &ctx, 7)),
    );
    ctx.now_ms = 1000.0;
    g.motion(&mut host, &ctx, a.0, a.1);
    ctx.now_ms = 1700.0;
    g.elapsed(&mut host, &ctx);
    assert_eq!(tip_of(&host).as_deref(), Some("the first tool"));
    // off it, onto a widget with none: it goes
    g.motion(&mut host, &ctx, c.0, c.1);
    assert_eq!(tip_of(&host), None);
    // back within the moment: at once
    ctx.now_ms = 1900.0;
    g.motion(&mut host, &ctx, b.0, b.1);
    assert_eq!(tip_of(&host).as_deref(), Some("the second tool"));
    g.motion(&mut host, &ctx, c.0, c.1);
    // long after: it waits
    ctx.now_ms = 2500.0;
    g.motion(&mut host, &ctx, a.0, a.1);
    assert_eq!(tip_of(&host), None);
    assert!(g.pending());
}

/// **No tip while a list is open**: the list is what is read.
#[test]
fn no_tip_shows_while_a_list_is_open() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","children":[
        {"id":5,"type":"button","label":"A","w":60,"tip":"the first tool"},
        {"id":6,"type":"label","text":"filler","weight":1},
        {"id":7,"type":"choice","label":"View","w":200,"h":48,
         "options":["one","two","three"]}]}"#,
    );
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let chooser = mid(rect_of(&host, &ctx, 7));
    click(&mut g, &mut host, &ctx, chooser);
    assert!(host.popup(1).is_some(), "the list is open");
    let a = mid(rect_of(&host, &ctx, 5));
    ctx.now_ms = 1000.0;
    g.motion(&mut host, &ctx, a.0, a.1);
    ctx.now_ms = 3000.0;
    g.elapsed(&mut host, &ctx);
    assert_eq!(tip_of(&host), None);
}

const CODE: &str = r#"{"type":"window","margin":0,"flow":"col","children":[
    {"id":9,"type":"code","weight":1,"text":"import math\nmath.sqrt(2)\n"}]}"#;

/// **Rests the pointer on a name of the code** and has the owner answer
/// what it is with `doc`: the point it rested at.
fn rest_on_a_name(
    g: &mut Gestures,
    host: &mut Host,
    ctx: &mut GestureCtx,
    doc: &str,
) -> (f64, f64) {
    let r = rect_of(host, ctx, 9);
    let mut found = None;
    'scan: for dy in (2..60).step_by(4) {
        for dx in (2..300).step_by(4) {
            let at = (f64::from(r.x) + dx as f64, f64::from(r.y) + dy as f64);
            ctx.now_ms += 1000.0;
            g.motion(host, ctx, at.0, at.1);
            ctx.now_ms += 400.0;
            let out = g.elapsed(host, ctx);
            if emitted(&out, 9)
                .iter()
                .any(|a| a.first() == Some(&OscType::String("inspect".into())))
            {
                found = Some(at);
                break 'scan;
            }
        }
    }
    let at = found.expect("a name to rest on");
    let answer = serde_json::json!({
        "name": "sqrt", "kind": "function", "signature": "sqrt(x, /)", "doc": doc,
    });
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: super::super::protocol::GUI_SET.into(),
            args: vec![
                OscType::Int(9),
                OscType::String("inspected".into()),
                OscType::String(answer.to_string()),
            ],
        }),
        from(),
    );
    at
}

fn card_rect(host: &Host, ctx: &GestureCtx) -> Option<Rect> {
    host.card_place(ctx.def_id, ctx.fb_w, ctx.fb_h)
        .map(|(.., place)| place.rect)
}

/// **The code's help on a name is a hover card**: the pointer can cross into
/// it and it stays; it goes a moment after the pointer leaves both, and
/// Escape takes it down at once.
#[test]
fn a_hover_card_stays_while_the_pointer_is_on_it_and_goes_after_it_leaves() {
    let mut host = host_from(CODE);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let at = rest_on_a_name(&mut g, &mut host, &mut ctx, "Return the square root of x.");
    let card = card_rect(&host, &ctx).expect("the card is up");
    // into the card: it stays, however long
    let inside = mid(card);
    g.motion(&mut host, &ctx, inside.0, inside.1);
    ctx.now_ms += 5000.0;
    g.elapsed(&mut host, &ctx);
    assert!(card_rect(&host, &ctx).is_some(), "on the card it stays");
    // back on the name: it stays
    g.motion(&mut host, &ctx, at.0, at.1);
    ctx.now_ms += 5000.0;
    g.elapsed(&mut host, &ctx);
    assert!(card_rect(&host, &ctx).is_some(), "on the name it stays");
    // off both: a moment, then it goes
    let away = (f64::from(card.x + card.w) + 40.0, at.1 + 120.0);
    g.motion(&mut host, &ctx, away.0, away.1);
    assert!(card_rect(&host, &ctx).is_some(), "not at once");
    assert!(g.pending(), "the leave is timed");
    ctx.now_ms += 100.0;
    g.elapsed(&mut host, &ctx);
    assert!(card_rect(&host, &ctx).is_some());
    ctx.now_ms += 300.0;
    assert!(redraws(&g.elapsed(&mut host, &ctx)));
    assert!(card_rect(&host, &ctx).is_none(), "gone after it left both");
    // Escape takes it down at once, and is spent on it
    rest_on_a_name(&mut g, &mut host, &mut ctx, "Return the square root of x.");
    assert!(card_rect(&host, &ctx).is_some());
    g.key_began(&mut host, &ctx);
    assert!(
        card_rect(&host, &ctx).is_some(),
        "a key is the card's to answer"
    );
    assert!(g.press_key(&mut host, &ctx, Key::Escape, None).is_some());
    assert!(card_rect(&host, &ctx).is_none());
}

/// **A hover card scrolls and its text is selected and copied**: the wheel
/// over it scrolls its documentation and nothing under it; a drag selects;
/// the copy key copies what is selected and leaves the card up.
#[test]
fn a_hover_card_scrolls_and_its_text_is_selected_and_copied() {
    let mut host = host_from(CODE);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let doc: String = (0..80)
        .map(|i| format!("Line {i} of the help.\n"))
        .collect();
    rest_on_a_name(&mut g, &mut host, &mut ctx, &doc);
    let (_, note, place) = host.card_place(1, ctx.fb_w, ctx.fb_h).expect("a card");
    assert!(place.max_scroll() > 0.0, "a long help scrolls");
    let inside = mid(place.doc);
    g.motion(&mut host, &ctx, inside.0, inside.1);
    assert!(redraws(&g.wheel(&mut host, &ctx, inside.0, inside.1, -1.0)));
    let scroll = host
        .popups(1)
        .and_then(|p| p.card.as_ref())
        .map(|c| c.scroll);
    assert!(scroll.is_some_and(|s| s > 0.0), "scrolled: {scroll:?}");
    // a drag over the head selects it
    let (y, x0, x1) = (
        f64::from(place.head.y + place.head.h * 0.5),
        f64::from(place.head.x) + 0.1,
        f64::from(place.head.x + place.head.w),
    );
    g.press(&mut host, &ctx, x0, y);
    assert!(g.dragging(), "the press on the card selects");
    g.drag_to(&mut host, &ctx, x1, y);
    g.release(&mut host, &ctx, x1, y);
    assert!(card_rect(&host, &ctx).is_some(), "the press kept it up");
    let sel = host
        .popups(1)
        .and_then(|p| p.card.as_ref())
        .and_then(|c| c.select)
        .expect("a selection");
    assert_eq!(note.text_between(&place, sel.0, sel.1), "sqrt(x, /)");
    // the copy key copies it, and the card stays
    ctx.ctrl = true;
    g.key_began(&mut host, &ctx);
    g.press_key(&mut host, &ctx, Key::Char('c'), None);
    assert_eq!(host.clipboard.text(), "sqrt(x, /)");
    assert!(card_rect(&host, &ctx).is_some());
}

/// **A hover card's scroll bar is dragged**: a press on its thumb holds
/// it, a drag scrolls the documentation as far as the thumb moves and
/// selects nothing, and a release lets it go.
#[test]
fn a_hover_card_s_scroll_bar_is_dragged() {
    let mut host = host_from(CODE);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let doc: String = (0..80)
        .map(|i| format!("Line {i} of the help.\n"))
        .collect();
    rest_on_a_name(&mut g, &mut host, &mut ctx, &doc);
    let (_, _, place) = host.card_place(1, ctx.fb_w, ctx.fb_h).expect("a card");
    let m = *host.metrics_for(1);
    let bar = place.bar(0.0, &m).expect("a long help has a bar");
    let thumb = mid(bar.thumb);
    g.motion(&mut host, &ctx, thumb.0, thumb.1);
    g.press(&mut host, &ctx, thumb.0, thumb.1);
    assert!(g.dragging(), "the thumb is held");
    let to = thumb.1 + f64::from(bar.track.h) * 0.25;
    g.drag_to(&mut host, &ctx, thumb.0, to);
    g.release(&mut host, &ctx, thumb.0, to);
    let card = host.popups(1).and_then(|p| p.card.clone()).expect("up");
    assert!(card.scroll > 0.0, "scrolled: {}", card.scroll);
    assert!(card.select.is_none(), "and nothing selected");
}

/// **The pointer over a hover card is the page's**: the arrow over its
/// scroll bar, as over every other bar, and the I-beam over its text.
#[test]
fn a_hover_card_shows_the_arrow_over_its_bar_and_the_beam_over_its_text() {
    use crate::host::pointer::Pointer;
    let mut host = host_from(CODE);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let doc: String = (0..80)
        .map(|i| format!("Line {i} of the help.\n"))
        .collect();
    rest_on_a_name(&mut g, &mut host, &mut ctx, &doc);
    let (_, _, place) = host.card_place(1, ctx.fb_w, ctx.fb_h).expect("a card");
    let m = *host.metrics_for(1);
    let thumb = mid(place.bar(0.0, &m).expect("a bar").thumb);
    g.motion(&mut host, &ctx, thumb.0, thumb.1);
    assert_eq!(g.pointer(), Pointer::Default, "the arrow over the bar");
    let text = (
        f64::from(place.head.x) + 2.0,
        f64::from(place.head.y + place.head.h * 0.5),
    );
    g.motion(&mut host, &ctx, text.0, text.1);
    assert_eq!(g.pointer(), Pointer::Text, "the beam over the text");
}

/// **A hover card's code block is used with the mouse as the page's is**:
/// its bar's thumb dragged moves it across and selects nothing, its copy
/// button pressed copies its code and is drawn held until the release, and
/// a drag along its line selects its text.
#[test]
fn a_hover_card_s_code_block_is_dragged_copied_and_selected() {
    let mut host = host_from(CODE);
    let mut g = Gestures::default();
    let mut ctx = ctx();
    let line = "x = ".to_string() + &"1 + ".repeat(80) + "1";
    rest_on_a_name(
        &mut g,
        &mut host,
        &mut ctx,
        &format!("Wide.\n\n```\n{line}\n```\n"),
    );
    let (_, note, place) = host.card_place(1, ctx.fb_w, ctx.fb_h).expect("a card");
    let m = *host.metrics_for(1);
    let laid = place.laid.clone().expect("Markdown");
    let origin = (place.doc.x, place.doc.y);
    let card = |host: &Host| host.popups(1).and_then(|p| p.card.clone()).expect("up");
    // the bar's thumb, dragged right
    let bar = laid
        .pan_bar(0, origin, 0.0, &m)
        .expect("a wide block has a bar");
    let thumb = (
        f64::from(bar.thumb.x + 1.0),
        f64::from(bar.thumb.y + bar.thumb.h * 0.5),
    );
    g.motion(&mut host, &ctx, thumb.0, thumb.1);
    g.press(&mut host, &ctx, thumb.0, thumb.1);
    g.drag_to(&mut host, &ctx, thumb.0 + 30.0, thumb.1);
    g.release(&mut host, &ctx, thumb.0 + 30.0, thumb.1);
    assert!(card(&host).pan(0) > 0.0, "moved across");
    assert!(card(&host).select.is_none(), "and nothing selected");
    // the copy button: held while pressed, its code copied
    let (button, code) = laid.copies[0].clone();
    let on = (
        f64::from(origin.0 + button.x + 1.0),
        f64::from(origin.1 + button.y + 1.0),
    );
    g.press(&mut host, &ctx, on.0, on.1);
    assert_eq!(card(&host).copy_held, Some(0), "drawn held");
    assert_eq!(host.clipboard.text(), code);
    assert!(redraws(&g.release(&mut host, &ctx, on.0, on.1)));
    assert_eq!(card(&host).copy_held, None, "at rest again");
    // its line, selected by a drag
    let row = (0..place.count())
        .find(|&r| {
            place
                .line(r)
                .is_some_and(|(l, head)| !head && l.text.starts_with("x ="))
        })
        .expect("the code's line");
    let (top, h) = place.line_top(row, 0.0);
    let y = f64::from(top + h * 0.5);
    let x0 = f64::from(place.doc.x + 20.0);
    g.press(&mut host, &ctx, x0, y);
    g.drag_to(&mut host, &ctx, x0 + 60.0, y);
    g.release(&mut host, &ctx, x0 + 60.0, y);
    let (a, b) = card(&host).select.expect("a selection");
    let picked = note.text_between(&place, a, b);
    assert!(
        !picked.is_empty() && line.contains(picked.trim()),
        "{picked:?}"
    );
}

/// The placement of dialog `id` in window 1.
fn dialog_place(
    host: &Host,
    ctx: &GestureCtx,
    id: i32,
) -> (Rect, Option<Rect>, crate::host::chrome::Head) {
    let placed = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h).unwrap();
    let p = placed.iter().find(|p| p.widget.id == Some(id)).expect("up");
    (
        p.rect,
        crate::host::chrome::close_mark(p),
        crate::host::chrome::head(p).expect("a dialog has a header"),
    )
}

/// **A dialog is the specification's card**: centred, no wider than a
/// dialog grows, its title and description inside its inset with the body
/// the dialog's gap under them, and its close button at the corner. An
/// alert dialog grows wider, sets its title larger and has no close button.
#[test]
fn a_dialog_is_a_card_with_a_header_and_an_alert_has_no_close_button() {
    let m = clausters_gui_draw::metrics::Metrics::default();
    let ctx = ctx();
    let host = host_from(
        r#"{"type":"window","margin":0,"status":false,"children":[
            {"id":5,"type":"layout","modal":1,"title":"Rename","hug":1,
             "description":"The new name of the take, as the list of takes shows it to everyone who reads the session.",
             "children":[{"id":6,"type":"text","value":"take 1"}]}]}"#,
    );
    let (card, close, head) = dialog_place(&host, &ctx, 5);
    assert_eq!(
        card.w, m.dialog_w,
        "the card takes the width a dialog takes"
    );
    assert_eq!(card.x, ((600.0 - card.w) * 0.5).round());
    let title = head.title.expect("titled");
    assert_eq!(
        (title.x, title.y),
        (card.x + m.dialog_inset, card.y + m.dialog_inset)
    );
    assert_eq!(title.h, m.type_sm, "the title is set solid");
    assert!(head.lines.len() >= 2, "the description wraps to the card");
    assert_eq!(head.lines[0].1.y, title.y + title.h + m.dialog_title_gap);
    let field = rect_of(&host, &ctx, 6);
    assert_eq!(
        field.y,
        title.y + head.h,
        "the body stands the gap under it"
    );
    assert_eq!(field.x, card.x + m.dialog_inset);
    let close = close.expect("a dialog has a close button");
    assert_eq!(
        (close.x + close.w, close.y),
        (card.x + card.w - m.dialog_close, card.y + m.dialog_close)
    );

    let host = host_from(
        r#"{"type":"window","margin":0,"status":false,"children":[
            {"id":5,"type":"layout","modal":1,"alert":1,"title":"Save the session?","hug":1,
             "children":[{"id":6,"type":"label","text":"x"}]}]}"#,
    );
    let (card, close, head) = dialog_place(&host, &ctx, 5);
    assert_eq!(card.w, m.alert_w);
    assert_eq!(close, None, "an alert dialog is answered by its buttons");
    assert_eq!(head.title.expect("titled").h, m.line_lg);
}

/// **A large dialog takes what the window gives it**, a margin round it,
/// up to its most; what in it has a weight shares the height it gets, so a
/// smaller window shortens its list instead of cutting the dialog.
#[test]
fn a_large_dialog_follows_the_window() {
    let host = host_from(
        r#"{"type":"window","margin":0,"status":false,"children":[
            {"id":5,"type":"layout","modal":1,"large":1,"title":"Open","children":[
                {"id":6,"type":"layout","weight":1,"min_h":40},
                {"id":7,"type":"button","label":"Open"}]}]}"#,
    );
    let m = *host.metrics_for(1);
    for (w, h) in [(600, 400), (2400, 1600)] {
        let ctx = GestureCtx::new(1, w, h);
        let card = rect_of(&host, &ctx, 5);
        let (w, h) = (w as f32, h as f32);
        assert_eq!(
            card.w,
            (w - 2.0 * m.dialog_margin).min(m.dialog_large_w).round()
        );
        assert_eq!(
            card.h,
            (h - 2.0 * m.dialog_margin).min(m.dialog_large_h).round()
        );
        let body = rect_of(&host, &ctx, 6);
        let button = rect_of(&host, &ctx, 7);
        assert!(
            button.y + button.h <= card.y + card.h,
            "the dialog holds it all"
        );
        assert!(body.h > 40.0, "the weighted part takes the rest");
    }
}

/// **A press on the scrim asks a dialog to go**, as Escape does; an alert
/// dialog stays, answered by its buttons alone. Either way nothing behind it
/// hears the press.
#[test]
fn a_press_on_the_scrim_asks_a_dialog_to_go_and_an_alert_stays() {
    let ctx = ctx();
    for (alert, said) in [(0, true), (1, false)] {
        let mut host = host_from(&format!(
            r#"{{"type":"window","margin":0,"flow":"col","status":false,"children":[
                {{"id":2,"type":"button","label":"behind","h":32}},
                {{"id":5,"type":"layout","modal":1,"alert":{alert},"w":200,"h":100,"children":[
                    {{"id":6,"type":"label","text":"x"}}]}}]}}"#
        ));
        let mut g = Gestures::default();
        let e = click(&mut g, &mut host, &ctx, (5.0, 5.0));
        let cancel = vec![vec![OscType::String("cancel".into())]];
        assert_eq!(emitted(&e, 5) == cancel, said, "alert {alert}");
        assert!(emitted(&e, 2).is_empty(), "nothing behind it is reached");
    }
}

/// **A popover stands where it was asked for**: a dialog with `popover`,
/// brought up after a press, has its corner at that press, is as wide as a
/// popover rather than as a dialog, has no close mark, and is asked
/// to go by a press off it, which nothing behind it hears. One brought up
/// before any press stands where a dialog does.
#[test]
fn a_popover_stands_where_it_was_asked_for() {
    let ctx = ctx();
    let def = r#"{"type":"window","margin":0,"flow":"col","status":false,"children":[
        {"id":2,"type":"button","label":"behind","h":32},
        {"id":5,"type":"layout","modal":1,"popover":1,"open":0,"title":"Name","children":[
            {"id":6,"type":"text","value":""}]}]}"#;
    let open = |host: &mut Host| {
        let mut effects = Vec::new();
        host.set_props(5, vec![("open".into(), serde_json::json!(1))], &mut effects);
    };
    let mut host = host_from(def);
    let mut g = Gestures::default();
    let at = (120.0, 60.0);
    click(&mut g, &mut host, &ctx, at);
    open(&mut host);
    let card = rect_of(&host, &ctx, 5);
    assert_eq!((card.x, card.y), (120.0, 60.0), "its corner at the press");
    let m = host.metrics_for(1);
    assert_eq!(card.w, m.popover_w, "a popover's width, not a dialog's");
    let placed = host.layout_window(1, ctx.fb_w, ctx.fb_h).unwrap();
    let dialog = placed.iter().find(|p| p.widget.id == Some(5)).unwrap();
    assert!(
        crate::host::chrome::close_mark(dialog).is_none(),
        "no close mark"
    );
    assert_eq!(host.focused(), Some((1, 6)), "the keys on its field");
    let e = click(&mut g, &mut host, &ctx, (5.0, 380.0));
    assert_eq!(emitted(&e, 5), vec![vec![OscType::String("cancel".into())]]);
    assert!(emitted(&e, 2).is_empty(), "nothing behind it is reached");

    // up before any press, it stands where a dialog does
    let mut host = host_from(def);
    open(&mut host);
    let card = rect_of(&host, &ctx, 5);
    let area = host.content_area(1, ctx.fb_w, ctx.fb_h);
    assert_eq!(
        (card.x, card.y),
        (
            (area.x + (area.w - card.w) * 0.5).round(),
            (area.y + (area.h - card.h) * 0.5).round()
        )
    );
}

/// **The keyboard brings the focus to a field with what it holds
/// selected**, so the first key replaces it: a dialog's first field as it
/// comes up, and the field a Tab lands on. A press places the caret where it
/// lands instead, and a text area keeps its caret.
#[test]
fn a_field_the_keyboard_reaches_holds_what_it_has_selected() {
    let ctx = ctx();
    let def = r#"{"type":"window","margin":0,"flow":"col","status":false,"children":[
        {"id":2,"type":"text","value":"behind","h":32},
        {"id":3,"type":"text","value":"notes","multiline":1,"h":64},
        {"id":10,"type":"layout","modal":1,"open":0,"w":300,"h":200,"children":[
            {"id":11,"type":"text","value":"verse"},
            {"id":12,"type":"text","value":"1.000"},
            {"id":13,"type":"button","label":"OK","default":1}]}]}"#;
    let text = |host: &Host, id: i32| match value_of(host, id) {
        Some(OscType::String(s)) => s,
        other => panic!("{other:?}"),
    };
    let mut host = host_from(def);
    let mut g = Gestures::default();
    // Tab onto a field, and onto a text area
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    press_key(&mut g, &mut host, &ctx, Key::Char('x'));
    assert_eq!(text(&host, 2), "x", "what Tab reached is replaced");
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    press_key(&mut g, &mut host, &ctx, Key::Char('x'));
    assert_ne!(text(&host, 3), "x", "a text area keeps its caret");
    // a press places the caret: what is typed goes in, nothing is replaced
    let field = rect_of(&host, &ctx, 2);
    let at = (
        f64::from(field.x + field.w - 4.0),
        f64::from(field.y + field.h * 0.5),
    );
    click(&mut g, &mut host, &ctx, at);
    press_key(&mut g, &mut host, &ctx, Key::Char('y'));
    assert_eq!(text(&host, 2), "xy");
    // a dialog's first field as it comes up, then Tab to the next
    let mut effects = Vec::new();
    host.set_props(
        10,
        vec![("open".into(), serde_json::json!(1))],
        &mut effects,
    );
    press_key(&mut g, &mut host, &ctx, Key::Char('c'));
    assert_eq!(text(&host, 11), "c");
    press_key(&mut g, &mut host, &ctx, Key::Tab);
    press_key(&mut g, &mut host, &ctx, Key::Char('2'));
    assert_eq!(text(&host, 12), "2");
}

/// **A dialog takes the keys as it comes up and gives them back as it
/// goes**: to its first field, else to its default button; back to what had
/// them, which its `open` set shows as well as a definition.
#[test]
fn a_dialog_takes_the_keys_as_it_comes_up_and_gives_them_back() {
    let dialog = |field: bool| {
        let first = if field {
            r#"{"id":11,"type":"text","value":""},"#
        } else {
            ""
        };
        format!(
            r#"{{"type":"window","margin":0,"flow":"col","status":false,"children":[
                {{"id":2,"type":"text","value":"behind"}},
                {{"id":10,"type":"layout","modal":1,"open":0,"w":300,"h":200,"children":[
                    {first}
                    {{"id":12,"type":"button","label":"Cancel"}},
                    {{"id":13,"type":"button","label":"OK","default":1}}]}}]}}"#
        )
    };
    let set = |host: &mut Host, id: i32, key: &str, v: i32| {
        let mut effects = Vec::new();
        host.set_props(id, vec![(key.into(), serde_json::json!(v))], &mut effects);
    };
    for (field, stop) in [(true, 11), (false, 13)] {
        let mut host = host_from(&dialog(field));
        set(&mut host, 2, "focus", 1);
        assert_eq!(host.focused(), Some((1, 2)));
        set(&mut host, 10, "open", 1);
        assert_eq!(host.focused(), Some((1, stop)), "field {field}");
        // Tab comes round inside it, never behind it
        let mut g = Gestures::default();
        for _ in 0..4 {
            press_key(&mut g, &mut host, &ctx(), Key::Tab);
            let (_, at) = host.focused().expect("the dialog keeps the keys");
            assert!([11, 12, 13].contains(&at), "on {at}");
        }
        set(&mut host, 10, "open", 0);
        assert_eq!(host.focused(), Some((1, 2)), "given back");
    }
}

/// **Enter in a dialog's field presses its default button**, as a form
/// submits: what was typed is reported first, then the press. A multiline
/// field keeps Enter for its new line, and a field outside a dialog presses
/// nothing.
#[test]
fn enter_in_a_dialogs_field_presses_its_default_button() {
    let tree = |multiline: i32, modal: i32| {
        format!(
            r#"{{"type":"window","margin":0,"status":false,"children":[
                {{"id":10,"type":"layout","modal":{modal},"w":300,"h":200,"children":[
                    {{"id":11,"type":"text","value":"","multiline":{multiline}}},
                    {{"id":12,"type":"button","label":"Cancel"}},
                    {{"id":13,"type":"button","label":"Save","default":1}}]}}]}}"#
        )
    };
    for (multiline, modal, pressed) in [(0, 1, true), (1, 1, false), (0, 0, false)] {
        let mut host = host_from(&tree(multiline, modal));
        let mut effects = Vec::new();
        host.set_props(
            11,
            vec![("focus".into(), serde_json::json!(1))],
            &mut effects,
        );
        let mut g = Gestures::default();
        press_key(&mut g, &mut host, &ctx(), Key::Char('a'));
        let e = press_key(&mut g, &mut host, &ctx(), Key::Enter);
        assert_eq!(
            !emitted(&e, 13).is_empty(),
            pressed,
            "multiline {multiline}, modal {modal}"
        );
        assert!(
            emitted(&e, 12).is_empty(),
            "the other button is not pressed"
        );
    }
}

/// **A dialog's chord presses what carries it** (a button, a path bar),
/// whichever of its widgets has the keys, while it is up; a chord the
/// focused field edits with stays the field's, and outside a dialog the
/// chord is the window's key table's.
#[test]
fn a_dialogs_chord_presses_what_carries_it() {
    let tree = |modal: i32| {
        format!(
            r#"{{"type":"window","margin":0,"status":false,"children":[
                {{"id":10,"type":"layout","modal":{modal},"w":300,"h":200,"children":[
                    {{"id":11,"type":"text","value":"abc"}},
                    {{"id":12,"type":"button","label":"Select","chord":"Ctrl+A"}},
                    {{"id":13,"type":"path_bar","path":"/a/b","chord":"Ctrl+L"}},
                    {{"id":14,"type":"button","label":"Keep","chord":"Ctrl+K"}}]}}]}}"#
        )
    };
    for (modal, pressed) in [(1, true), (0, false)] {
        let mut host = host_from(&tree(modal));
        let mut effects = Vec::new();
        host.set_props(
            11,
            vec![("focus".into(), serde_json::json!(1))],
            &mut effects,
        );
        let mut g = Gestures::default();
        let ctrl = GestureCtx {
            ctrl: true,
            ..ctx()
        };
        // the whole of a key, as both fronts call it
        let e = g
            .press_key(&mut host, &ctrl, Key::Char('l'), None)
            .unwrap_or_default();
        assert_eq!(!emitted(&e, 13).is_empty(), pressed, "modal {modal}");
        let e = g
            .press_key(&mut host, &ctrl, Key::Char('k'), None)
            .unwrap_or_default();
        assert_eq!(!emitted(&e, 14).is_empty(), pressed, "modal {modal}");
        let e = g
            .press_key(&mut host, &ctrl, Key::Char('a'), None)
            .unwrap_or_default();
        assert!(emitted(&e, 12).is_empty(), "Ctrl+A is the field's");
    }
}

/// **A pane's dialog stands over the whole dock**, centred in the area its
/// front gave it, as its lists do.
#[test]
fn a_panes_dialog_is_centred_over_the_dock() {
    let ctx = ctx();
    let mut host = host_from(
        r#"{"type":"window","margin":0,"status":false,"children":[
            {"id":5,"type":"layout","modal":1,"w":200,"h":100,"children":[
                {"id":6,"type":"label","text":"x"}]}]}"#,
    );
    let dock = Rect::new(-300.0, -50.0, 1200.0, 800.0);
    host.set_popup_area(1, Some(dock));
    let (card, ..) = dialog_place(&host, &ctx, 5);
    assert_eq!((card.x, card.y), (200.0, 300.0));
}

/// **A wrapped label in a dialog stands as tall as its lines**: its height
/// follows the card's width, so a help text under a field is not cut to one
/// line, and the button under it stays inside the card.
#[test]
fn a_wrapped_label_in_a_dialog_is_as_tall_as_its_lines() {
    let ctx = ctx();
    let host = host_from(
        r#"{"type":"window","margin":0,"status":false,"children":[
            {"id":5,"type":"layout","modal":1,"hug":1,"title":"Help","children":[
                {"id":6,"type":"label","wrap":1,"text":"Runs every time the session starts: when it is first needed, when it is restarted or when its environment changes, and is shown in the post window."},
                {"id":7,"type":"button","label":"Close"}]}]}"#,
    );
    let card = rect_of(&host, &ctx, 5);
    let help = rect_of(&host, &ctx, 6);
    let close = rect_of(&host, &ctx, 7);
    assert!(help.h >= 2.0 * 16.0, "{} high", help.h);
    assert!(close.y >= help.y + help.h);
    assert!(close.y + close.h <= card.y + card.h);
}

/// **A divided list** stands each row at least a list row tall, with a
/// line between each two of them across the whole list.
#[test]
fn a_divided_list_has_rows_a_row_tall_and_a_line_between_them() {
    let m = clausters_gui_draw::metrics::Metrics::default();
    let ctx = ctx();
    let host = host_from(
        r#"{"type":"window","margin":0,"flow":"col","status":false,"children":[
            {"id":2,"type":"layout","flow":"col","divide":1,"hug":1,"frame":1,"margin":0,"children":[
                {"id":3,"type":"label","text":"one"},
                {"id":4,"type":"label","text":"two"},
                {"id":5,"type":"label","text":"three"}]}]}"#,
    );
    let rows: Vec<Rect> = [3, 4, 5]
        .iter()
        .map(|id| rect_of(&host, &ctx, *id))
        .collect();
    assert!(rows.iter().all(|r| r.h >= m.list_row_h), "{rows:?}");
    assert_eq!(rows[1].y, rows[0].y + rows[0].h, "no gap of their own");
    let placed = host.layout_window(1, ctx.fb_w, ctx.fb_h).unwrap();
    let lines = crate::host::chrome::rules(&placed, &m);
    assert_eq!(lines.len(), 2);
    let list = rect_of(&host, &ctx, 2);
    assert!(lines.iter().all(|(_, l)| l.x == list.x && l.w == list.w));
}

/// **A scroll bar is the specification's**: as thick as `scrollbar_w`,
/// with no track drawn under its thumb.
#[test]
fn a_planes_scroll_bar_is_as_thick_as_the_role() {
    let m = clausters_gui_draw::metrics::Metrics::default();
    let ctx = ctx();
    let host = host_from(
        r#"{"type":"window","margin":0,"status":false,"children":[
            {"id":2,"type":"plane","bars":true,"zoom":false,"axis":"y","margin":0,"content_h":4000,"children":[
                {"id":3,"type":"label","text":"x"}]}]}"#,
    );
    let placed = host.layout_window(1, ctx.fb_w, ctx.fb_h).unwrap();
    let plane = placed.iter().find(|p| p.widget.id == Some(2)).unwrap();
    let bars = crate::host::chrome::bars(&placed, plane, &m);
    assert_eq!(bars.len(), 1);
    assert_eq!(bars[0].bar.track.w, m.scrollbar_w);
    assert_eq!(bars[0].bar.thumb.w, m.scrollbar_w);
}

/// **The dock's bar shows the menu of the application on the page shown**:
/// the application's window draws no bar of its own, the edge bar shows its
/// titles, a pick that flips a state is the application's (its menu and the
/// bar's both read it), and one that does not is performed on its window.
#[test]
fn the_docks_bar_shows_the_menu_of_the_application_shown() {
    use crate::host::menubar::{self, MenuShown};
    let mut host = host_from(BAR);
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![
                OscType::Int(2),
                OscType::String(
                    r#"{"type":"window","dock_edge":"top","h":40,
                        "menu":[{"label":"Code","menu":[{"label":"New","verb":"new_file"}]}],
                        "children":[{"id":20,"type":"label","text":"tools"}]}"#
                        .into(),
                ),
            ],
        }),
        from(),
    );
    // the bar shows the application's menu, as the dock decides
    // (`dock::menus`, tested there)
    host.set_popup_area(2, Some(Rect::new(0.0, 0.0, 600.0, 440.0)));
    let entries = menubar::own_entries(host.window_def(1).unwrap())
        .unwrap()
        .to_vec();
    host.set_menu_shown(2, MenuShown::From { window: 1, entries });
    host.set_menu_shown(1, MenuShown::Away);
    let own =
        |host: &Host, id| menubar::own_entries(host.window_def(id).unwrap()).map(<[_]>::to_vec);
    let shown = |host: &Host, id| menubar::entries(host.window_def(id).unwrap()).map(<[_]>::to_vec);
    assert_eq!(
        shown(&host, 2),
        own(&host, 1),
        "the bar shows the application's"
    );
    assert_eq!(shown(&host, 1), None);
    assert!(
        host.menu_bar_rect(1, 600, 400).is_none(),
        "and it has no bar of its own"
    );

    // a pick that flips a state: the application's
    let mut g = Gestures::default();
    let bar = GestureCtx::new(2, 600, 40);
    let title = |host: &Host, n: usize| {
        let band = host.menu_bar_rect(2, 600, 40).unwrap();
        let titles = menubar::titles(
            menubar::entries(host.window_def(2).unwrap()).unwrap(),
            band,
            host.metrics_for(2),
        );
        mid(titles[n].1)
    };
    let at = title(&host, 0);
    click(&mut g, &mut host, &bar, at);
    let placed = host.popup_placed(2, 600, 40).unwrap();
    let effects = click(&mut g, &mut host, &bar, mid(placed[0].rows[2]));
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("loop".into()),
            OscType::Int(1)
        ]],
        "the application's window reports it"
    );
    let file = |host: &Host, id| shown(host, id).unwrap()[0].submenu().unwrap()[2].marked();
    assert!(
        menubar::own_entries(host.window_def(1).unwrap()).unwrap()[0]
            .submenu()
            .unwrap()[2]
            .marked()
    );
    assert!(file(&host, 2), "the bar shows it checked");

    // one that does not: performed on the application's window
    click(&mut g, &mut host, &bar, at);
    let placed = host.popup_placed(2, 600, 40).unwrap();
    let effects = click(&mut g, &mut host, &bar, mid(placed[0].rows[0]));
    assert!(effects.contains(&GestureEffect::Perform {
        window: 1,
        verb: "open".into()
    }));
}

/// **The caret blinks while the keys are on text**, half a cycle shown and
/// half hidden, and a press or a key shows it again at once; the front is
/// told when the next change comes, and nothing with no caret.
#[test]
fn the_caret_blinks_and_holds_still_under_the_hand() {
    let mut host = host_from(CODE);
    assert!(
        host.caret_due(0.0).is_none(),
        "no caret, nothing to wake for"
    );
    host.focus(1, 9);
    let half = crate::host::blink::Blink::DEFAULT_MS * 0.5;
    assert!(host.caret_shown(1, 10.0));
    assert!(
        !host.caret_shown(1, half + 10.0),
        "hidden in the second half"
    );
    assert_eq!(host.caret_due(10.0), Some((1, half)));
    assert_eq!(host.caret_due(half + 10.0), Some((1, 2.0 * half)));
    // a key shows it again, from there
    let mut g = Gestures::default();
    let mut ctx = ctx();
    ctx.now_ms = half + 100.0;
    let _ = g.press_key(&mut host, &ctx, Key::Char('x'), None);
    assert!(host.caret_shown(1, half + 120.0), "shown at once");
    host.set_caret_blink(0.0);
    assert!(host.caret_shown(1, 3.0 * half + 1.0) && host.caret_due(0.0).is_none());
}

/// A window whose File menu has an Open Recent of WAV files.
const RECENT: &str = r#"{"type":"window","margin":0,"flow":"col",
    "menu":[{"label":"File","menu":[
        {"label":"Open Recent","recent":["wav"]},
        {"label":"Close","verb":"close"}]}],
    "children":[{"id":5,"type":"label","text":"under the bar"}]}"#;

/// The Open Recent of [`RECENT`], opened: its list's labels.
fn open_recent(host: &mut Host, g: &mut Gestures, ctx: &GestureCtx) -> Vec<String> {
    host.close_popup(1);
    let at = bar_title(host, ctx, 0);
    click(g, host, ctx, at);
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let (x, y) = mid(placed[0].rows[0]);
    g.motion(host, ctx, x, y);
    host.popup(1).unwrap().levels[1]
        .entries
        .iter()
        .map(|e| e.label.clone())
        .collect()
}

/// **An Open Recent lists what was used**, as its menu opens: the files of
/// its kinds, the latest first, by name; a pick reports `open_recent` and
/// the path from the window, the file going first again, and the clear is
/// the host's own and reports nothing.
#[test]
fn an_open_recent_lists_the_files_used_and_reports_the_one_picked() {
    let mut host = host_from(RECENT);
    let mut g = Gestures::default();
    let ctx = ctx();
    host.used("/takes/a.wav", false);
    host.used("/code/b.py", false);
    host.used("/takes/c.wav", false);
    assert_eq!(
        open_recent(&mut host, &mut g, &ctx),
        ["c.wav", "a.wav", "", "Clear Recent Files"]
    );
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let effects = click(&mut g, &mut host, &ctx, mid(placed[1].rows[1]));
    assert_eq!(
        emitted(&effects, 1),
        vec![vec![
            OscType::String("menu".into()),
            OscType::String("open_recent".into()),
            OscType::String("/takes/a.wav".into()),
        ]]
    );
    assert_eq!(
        open_recent(&mut host, &mut g, &ctx)[0],
        "a.wav",
        "first again"
    );
    let placed = host.popup_placed(1, ctx.fb_w, ctx.fb_h).unwrap();
    let effects = click(&mut g, &mut host, &ctx, mid(placed[1].rows[3]));
    assert!(emitted(&effects, 1).is_empty(), "the clear is the host's");
    assert_eq!(open_recent(&mut host, &mut g, &ctx)[0], "No Recent Files");
    let kept = host.recent.lock().unwrap().files(&[]);
    assert_eq!(kept, ["/code/b.py"], "the files of other kinds stay");
}

/// **A window's owner says what it used** with the window's `used`, which
/// is no prop: the file goes first in the list and the window keeps
/// nothing of it.
#[test]
fn a_file_used_is_said_with_the_window_s_used() {
    let mut host = host_from(RECENT);
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: crate::host::protocol::GUI_SET.into(),
            args: vec![
                OscType::Int(1),
                OscType::String("used".into()),
                OscType::String("/takes/d.wav".into()),
            ],
        }),
        from(),
    );
    assert_eq!(host.recent.lock().unwrap().files(&[]), ["/takes/d.wav"]);
    assert!(host.registry.get(1).unwrap().props.get("used").is_none());
}

/// **The last floating thing opened wins**: a menu opened over one window
/// takes down the card another window's code shows, and while the menu is
/// up a rest there asks nothing; once it is gone, a rest asks again.
#[test]
fn a_menu_takes_down_what_floats_over_another_window() {
    // window 1 has the menu bar, window 2 the code
    let mut host = host_from(
        r#"{"type":"window","margin":0,"flow":"col",
        "menu":[{"label":"File","menu":[{"label":"Open","verb":"open"}]}],
        "children":[{"id":7,"type":"label","text":"the bar's window"}]}"#,
    );
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(2), OscType::String(CODE.into())],
        }),
        from(),
    );
    let mut g = Gestures::default();
    let mut ctx = GestureCtx::new(2, 600, 400);
    let at = rest_on_a_name(&mut g, &mut host, &mut ctx, "Return the square root of x.");
    assert!(card_rect(&host, &ctx).is_some(), "the card is up");
    // a menu over the other window
    let mut bar = Gestures::default();
    let bar_ctx = super::GestureCtx::new(1, 600, 400);
    let title = bar_title(&host, &bar_ctx, 0);
    let effects = click(&mut bar, &mut host, &bar_ctx, title);
    assert!(host.popup(1).is_some(), "the menu is open");
    assert!(card_rect(&host, &ctx).is_none(), "the card went");
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, GestureEffect::Redraw(2))),
        "the window it was over is drawn again"
    );
    // nothing passive opens while the menu is up
    let away = (at.0, at.1 + 200.0);
    g.motion(&mut host, &ctx, away.0, away.1);
    ctx.now_ms += 1000.0;
    g.motion(&mut host, &ctx, at.0, at.1);
    ctx.now_ms += 1000.0;
    let out = g.elapsed(&mut host, &ctx);
    assert!(
        !emitted(&out, 9)
            .iter()
            .any(|a| a.first() == Some(&OscType::String("inspect".into()))),
        "no rest is told under a menu"
    );
    // the menu gone, a rest asks again
    bar.press_key(&mut host, &bar_ctx, Key::Escape, None);
    assert!(host.popup(1).is_none());
    rest_on_a_name(&mut g, &mut host, &mut ctx, "Return the square root of x.");
    assert!(card_rect(&host, &ctx).is_some(), "the card is back");
}
