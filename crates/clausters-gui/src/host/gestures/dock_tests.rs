//! **A dock inside a window** (`dock` in a GuiDef): where its leaves stand,
//! and what a hand does to its panels (a divider moved, a panel folded,
//! dragged among another's tabs, closed and shown again where it stood),
//! with no window of the platform.

use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
use clausters_gui_draw::rect::Rect;

use super::super::Host;
use super::super::protocol::{ClientId, GUI_DEF, GUI_SET};
use super::*;

fn from() -> ClientId {
    ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )))
}

fn send(host: &mut Host, addr: &str, args: Vec<OscType>) {
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        }),
        from(),
    );
}

/// The window: a work and three panels, two on its right in a column and
/// one on its left.
const WINDOW: &str = r#"{"type":"window","w":800,"h":500,"margin":0,"status":0,"children":[
    {"id":5,"type":"dock","children":[
        {"id":10,"type":"label","text":"work"},
        {"id":11,"type":"layout","title":"Settings","w":180,"dock_fold":1,
         "remember":"settings","children":[{"id":21,"type":"toggle"}]},
        {"id":12,"type":"layout","title":"Processes","w":180,"dock_fold":1,
         "remember":"processes","children":[{"id":22,"type":"button"}]},
        {"id":13,"type":"layout","title":"Files","side":"left","w":140,
         "remember":"files","children":[{"id":23,"type":"label","text":"a"}]}]}]}"#;

fn window() -> Host {
    let mut host = Host::new();
    send(
        &mut host,
        GUI_DEF,
        vec![OscType::Int(1), OscType::String(WINDOW.into())],
    );
    host
}

fn ctx() -> GestureCtx {
    GestureCtx::new(1, 800, 500)
}

/// Where widget `id` stands, `None` when it is not placed.
fn rect(host: &Host, id: i32) -> Option<Rect> {
    host.layout_window(1, 800, 500)?
        .iter()
        .find(|p| p.widget.id == Some(id))
        .map(|p| p.rect)
}

/// **A panel told its width by a role opens as wide as the role**, as one
/// told it in pixels opens at them.
#[test]
fn a_panel_opens_as_wide_as_the_role_it_names() {
    let mut host = Host::new();
    let by_role = WINDOW.replace(
        r#""side":"left","w":140"#,
        r#""side":"left","w":"caption_w""#,
    );
    assert_ne!(by_role, WINDOW);
    send(
        &mut host,
        GUI_DEF,
        vec![OscType::Int(1), OscType::String(by_role)],
    );
    let (asked, told) = (rect(&host, 13).unwrap().w, rect(&window(), 13).unwrap().w);
    let less = 140.0 - host.metrics.caption_w;
    assert!((told - asked - less).abs() < 1.5, "{asked} beside {told}");
}

/// A press at `a`, carried to `b` in steps, let go there.
fn drag(g: &mut Gestures, host: &mut Host, a: (f64, f64), b: (f64, f64)) -> Vec<GestureEffect> {
    let ctx = ctx();
    let mut out = g.motion(host, &ctx, a.0, a.1);
    out.extend(g.press(host, &ctx, a.0, a.1));
    for i in 1..=6 {
        let t = f64::from(i) / 6.0;
        out.extend(g.drag_to(host, &ctx, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    out.extend(g.release(host, &ctx, b.0, b.1));
    out
}

fn click(g: &mut Gestures, host: &mut Host, at: (f64, f64)) -> Vec<GestureEffect> {
    drag(g, host, at, at)
}

fn emitted(effects: &[GestureEffect], widget: i32) -> Vec<Vec<OscType>> {
    effects
        .iter()
        .filter_map(|e| match e {
            GestureEffect::Emit {
                widget_id, args, ..
            } if *widget_id == widget => Some(args.clone()),
            _ => None,
        })
        .collect()
}

/// **The leaves stand where the dock measures them**: the work between the
/// panels, each column as wide as its panels ask, a panel's body under its
/// bar, the two on the right one over the other.
#[test]
fn a_docks_leaves_stand_where_it_measures_them() {
    let host = window();
    let work = rect(&host, 10).unwrap();
    let settings = rect(&host, 11).unwrap();
    let processes = rect(&host, 12).unwrap();
    let files = rect(&host, 13).unwrap();
    assert_eq!(files.x, 0.0);
    assert!((files.w - 140.0).abs() <= 1.0, "{files:?}");
    assert!((settings.w - 180.0).abs() <= 1.0, "{settings:?}");
    assert_eq!(settings.x + settings.w, 800.0);
    assert_eq!(settings.x, processes.x, "one column");
    assert!(processes.y > settings.y + settings.h, "one over the other");
    assert!(work.x > files.x + files.w && work.x + work.w < settings.x);
    assert!(settings.y > 0.0, "under its bar");
    assert_eq!((work.y, work.h), (0.0, 500.0), "the work has no bar");
}

/// **A divider a hand moves gives the room to one side and takes it from
/// the other**, and a window composed again keeps it there.
#[test]
fn a_divider_moved_stays_where_it_was_left() {
    let mut host = window();
    let mut g = Gestures::default();
    let files = rect(&host, 13).unwrap();
    let line = f64::from(files.x + files.w) + 0.5;
    drag(&mut g, &mut host, (line, 200.0), (line + 100.0, 200.0));
    let moved = rect(&host, 13).unwrap();
    assert!(
        (moved.w - files.w - 100.0).abs() <= 2.0,
        "{files:?} -> {moved:?}"
    );
    send(
        &mut host,
        GUI_DEF,
        vec![OscType::Int(1), OscType::String(WINDOW.into())],
    );
    assert_eq!(
        rect(&host, 13),
        Some(moved),
        "a window composed again keeps it"
    );
}

/// **A panel folds to its bar** by its fold mark: nothing of it is placed,
/// and the panel under it takes the room.
#[test]
fn a_panel_folds_to_its_bar() {
    let mut host = window();
    let mut g = Gestures::default();
    let settings = rect(&host, 11).unwrap();
    let before = rect(&host, 12).unwrap();
    // the fold mark stands after the grip, at the bar's start
    let bar = f64::from(settings.y) * 0.5;
    let mark = f64::from(settings.x) + 36.0;
    click(&mut g, &mut host, (mark, bar));
    assert_eq!(rect(&host, 11), None, "folded, its body is not placed");
    let after = rect(&host, 12).unwrap();
    assert!(after.h > before.h, "{before:?} -> {after:?}");
}

/// **A panel dragged by its grip onto another's bar joins its tabs**: one
/// is shown, the other is not placed.
#[test]
fn a_panel_dragged_onto_another_joins_its_tabs() {
    let mut host = window();
    let mut g = Gestures::default();
    let settings = rect(&host, 11).unwrap();
    let processes = rect(&host, 12).unwrap();
    let grip = (f64::from(processes.x) + 8.0, f64::from(processes.y) - 10.0);
    let onto = (
        f64::from(settings.x + settings.w * 0.5),
        f64::from(settings.y) * 0.5,
    );
    drag(&mut g, &mut host, grip, onto);
    let shown = [rect(&host, 11), rect(&host, 12)];
    assert_eq!(shown.iter().filter(|r| r.is_some()).count(), 1, "{shown:?}");
    let body = shown.iter().flatten().next().unwrap();
    assert!(body.h > settings.h, "the tabs take the whole column");
}

/// **Nothing leaves the dock**: a panel let go past the window's edge stays
/// where it stood.
#[test]
fn a_panel_let_go_outside_stays_in_its_dock() {
    let mut host = window();
    let mut g = Gestures::default();
    let processes = rect(&host, 12).unwrap();
    let grip = (f64::from(processes.x) + 8.0, f64::from(processes.y) - 10.0);
    drag(&mut g, &mut host, grip, (900.0, 600.0));
    assert_eq!(rect(&host, 12), Some(processes));
}

/// **Closing a panel hides it and says so**, from its leaf, as its `shown`
/// turned off; `shown` set again puts it back where it stood.
#[test]
fn a_closed_panel_comes_back_where_it_stood() {
    let mut host = window();
    let mut g = Gestures::default();
    let processes = rect(&host, 12).unwrap();
    let close = (
        f64::from(processes.x + processes.w) - 12.0,
        f64::from(processes.y) - 10.0,
    );
    let out = click(&mut g, &mut host, close);
    assert_eq!(rect(&host, 12), None, "hidden");
    assert_eq!(
        emitted(&out, 12),
        vec![vec![OscType::String("shown".into()), OscType::Int(0)]]
    );
    let settings = rect(&host, 11).unwrap();
    assert!(settings.h > processes.h, "the column is the other's");
    send(
        &mut host,
        GUI_SET,
        vec![
            OscType::Int(12),
            OscType::String("shown".into()),
            OscType::Int(1),
        ],
    );
    assert_eq!(rect(&host, 12), Some(processes), "where it stood");
}

/// **A panel alone beside the work comes back as wide as a hand left it**.
#[test]
fn a_panel_hidden_and_shown_again_keeps_its_width() {
    let mut host = window();
    let mut g = Gestures::default();
    let files = rect(&host, 13).unwrap();
    let line = f64::from(files.x + files.w) + 0.5;
    drag(&mut g, &mut host, (line, 200.0), (line + 100.0, 200.0));
    let wide = rect(&host, 13).unwrap();
    assert!(wide.w > files.w + 50.0);
    for on in [0, 1] {
        let args = vec![
            OscType::Int(13),
            OscType::String("shown".into()),
            OscType::Int(on),
        ];
        send(&mut host, GUI_SET, args);
    }
    assert_eq!(rect(&host, 13), Some(wide));
}

/// **A panel hidden from the start takes the length it asks for when it is
/// shown**, whatever a hand did over the dock before; and one hidden before
/// any hand came keeps the length it had.
#[test]
fn a_panel_shown_later_takes_the_length_it_asks() {
    let shown = |host: &mut Host, id: i32, on: i32| {
        let shown = OscType::String("shown".into());
        send(
            host,
            GUI_SET,
            vec![OscType::Int(id), shown, OscType::Int(on)],
        );
    };
    let asked = rect(&window(), 13).expect("placed").w;
    let hidden = WINDOW.replace(
        r#""side":"left","w":140,"#,
        r#""side":"left","w":140,"shown":0,"#,
    );
    for def in [hidden.as_str(), WINDOW] {
        let mut host = Host::new();
        let args = vec![OscType::Int(1), OscType::String(def.into())];
        send(&mut host, GUI_DEF, args);
        shown(&mut host, 13, 0);
        assert_eq!(rect(&host, 13), None);
        Gestures::default().hover(&mut host, &ctx(), Some((400.0, 300.0)));
        shown(&mut host, 13, 1);
        assert_eq!(rect(&host, 13).expect("placed").w, asked);
    }
}

/// **Panels of one side hidden and shown again one by one stand in one
/// column**: the second shown stands under the first, as when both were
/// there, rather than between the first and the work.
#[test]
fn panels_of_one_side_shown_again_stand_in_one_column() {
    let mut host = window();
    let settings = rect(&host, 11).unwrap();
    let processes = rect(&host, 12).unwrap();
    let shown = |host: &mut Host, id: i32, on: i32| {
        send(
            host,
            GUI_SET,
            vec![
                OscType::Int(id),
                OscType::String("shown".into()),
                OscType::Int(on),
            ],
        );
    };
    shown(&mut host, 11, 0);
    shown(&mut host, 12, 0);
    assert_eq!((rect(&host, 11), rect(&host, 12)), (None, None));
    shown(&mut host, 11, 1);
    shown(&mut host, 12, 1);
    let (a, b) = (rect(&host, 11).unwrap(), rect(&host, 12).unwrap());
    assert_eq!(a.x, b.x, "one column: {a:?} {b:?}");
    assert!(b.y > a.y + a.h, "one under the other");
    assert_eq!((a.x, a.w), (settings.x, settings.w));
    assert_eq!((b.x, b.w), (processes.x, processes.w));
}

/// **Tab mates hidden one after the other and shown again are tabs
/// again**: the last of the group hidden has no mate left to name, and is
/// put back among the tabs of the first shown.
#[test]
fn tab_mates_hidden_and_shown_again_are_tabs_again() {
    let mut host = window();
    let mut g = Gestures::default();
    let settings = rect(&host, 11).unwrap();
    let processes = rect(&host, 12).unwrap();
    drag(
        &mut g,
        &mut host,
        (f64::from(processes.x) + 8.0, f64::from(processes.y) - 10.0),
        (
            f64::from(settings.x + settings.w * 0.5),
            f64::from(settings.y) * 0.5,
        ),
    );
    let tabs = [rect(&host, 11), rect(&host, 12)];
    assert_eq!(tabs.iter().flatten().count(), 1, "tabs: {tabs:?}");
    let shown = |host: &mut Host, id: i32, on: i32| {
        send(
            host,
            GUI_SET,
            vec![
                OscType::Int(id),
                OscType::String("shown".into()),
                OscType::Int(on),
            ],
        );
    };
    for (first, second) in [(11, 12), (12, 11)] {
        shown(&mut host, first, 0);
        shown(&mut host, second, 0);
        shown(&mut host, first, 1);
        shown(&mut host, second, 1);
        let again = [rect(&host, 11), rect(&host, 12)];
        assert_eq!(again.iter().flatten().count(), 1, "tabs again: {again:?}");
    }
    // and each in its own place among them: the one hidden alone comes back
    // before the tab it stood before
    let order = |host: &mut Host| {
        let dock = dock_mut(host);
        let path = dock.tree().group_of(11).expect("shown");
        dock.tree().group(&path).expect("a group").panes.clone()
    };
    let was = order(&mut host);
    assert_eq!(was.len(), 2);
    for tab in was.clone() {
        shown(&mut host, tab, 0);
        shown(&mut host, tab, 1);
        assert_eq!(order(&mut host), was, "{tab} hidden and shown");
    }
}

/// The dock of window 1, mutably.
fn dock_mut(host: &mut Host) -> &mut crate::host::dock::Dock {
    fn find(w: &mut crate::host::widget::Widget) -> Option<&mut crate::host::dock::Dock> {
        if let crate::host::widget::WidgetKind::Dock { dock } = &mut w.kind {
            return crate::host::dock::within::of_mut(dock.as_mut());
        }
        w.children.iter_mut().find_map(find)
    }
    find(host.window_defs.get_mut(&1).unwrap()).unwrap()
}

/// **A dock's layout is kept by its panels' names and laid back over
/// another window of them**: a panel moved to the other side of the work,
/// one among another's tabs and a divider moved stand so in a window built
/// anew, which knows its panels by names only; a name the window has no
/// panel by is left out, and a panel hidden as it is laid stands where it
/// was kept once it is shown.
#[test]
fn a_dock_is_kept_by_its_panels_names_and_laid_again() {
    let mut host = window();
    let mut g = Gestures::default();
    // processes to the left of the work, settings among the files' tabs
    let processes = rect(&host, 12).unwrap();
    let grip = (f64::from(processes.x) + 8.0, f64::from(processes.y) - 10.0);
    let work = rect(&host, 10).unwrap();
    drag(
        &mut g,
        &mut host,
        grip,
        (f64::from(work.x) + 12.0, f64::from(work.h * 0.5)),
    );
    let settings = rect(&host, 11).unwrap();
    let files = rect(&host, 13).unwrap();
    drag(
        &mut g,
        &mut host,
        (f64::from(settings.x) + 8.0, f64::from(settings.y) - 10.0),
        (
            f64::from(files.x + files.w * 0.5),
            f64::from(files.y) - 10.0,
        ),
    );
    let placed: Vec<Option<Rect>> = [10, 11, 12, 13].iter().map(|&id| rect(&host, id)).collect();
    let mut kept = dock_mut(&mut host).kept();
    let text = kept.to_string();
    for name in ["\"processes\"", "\"settings\"", "\"files\"", "\"\""] {
        assert!(text.contains(name), "{name} in {text}");
    }
    assert!(
        clausters_apps::dock_layout::panes(&kept["layout"])
            .iter()
            .all(serde_json::Value::is_string),
        "by names: {text}"
    );
    // a window built anew finds them as they were left
    let mut again = window();
    assert_ne!(rect(&again, 12), placed[2]);
    dock_mut(&mut again).lay(&kept);
    let laid: Vec<Option<Rect>> = [10, 11, 12, 13]
        .iter()
        .map(|&id| rect(&again, id))
        .collect();
    assert_eq!(laid, placed);
    // a panel it no longer has is left out; one hidden stands where kept
    kept["layout"] = serde_json::from_str(&text.replace("\"files\"", "\"gone\""))
        .map(|k: serde_json::Value| k["layout"].clone())
        .unwrap();
    let mut hidden = window();
    send(
        &mut hidden,
        GUI_SET,
        vec![
            OscType::Int(12),
            OscType::String("shown".into()),
            OscType::Int(0),
        ],
    );
    dock_mut(&mut hidden).lay(&kept);
    assert_eq!(rect(&hidden, 12), None, "hidden");
    assert!(rect(&hidden, 13).is_some(), "files where it stands");
    send(
        &mut hidden,
        GUI_SET,
        vec![
            OscType::Int(12),
            OscType::String("shown".into()),
            OscType::Int(1),
        ],
    );
    let shown = rect(&hidden, 12).unwrap();
    assert!(
        shown.x + shown.w <= rect(&hidden, 10).unwrap().x + 1.0,
        "on the left of the work, where it was kept: {shown:?}"
    );
}

/// A window whose work has a band under it: a mixer as tall as its strip,
/// and a panel beside.
const BANDED: &str = r#"{"type":"window","w":800,"h":500,"margin":0,"status":0,"children":[
    {"id":5,"type":"dock","children":[
        {"id":10,"type":"label","text":"work"},
        {"id":11,"type":"layout","title":"Settings","w":180,"remember":"settings",
         "children":[{"id":21,"type":"toggle"}]},
        {"id":14,"type":"layout","title":"Mixer","panel":"band","dock_fold":1,
         "remember":"mixer","hug":1,
         "children":[{"id":24,"type":"button","h":120}]}]}]}"#;

fn banded(json: &str) -> Host {
    let mut host = Host::new();
    send(
        &mut host,
        GUI_DEF,
        vec![OscType::Int(1), OscType::String(json.into())],
    );
    host
}

/// What widget `id` is clipped to.
fn clip(host: &Host, id: i32) -> Option<Rect> {
    host.layout_window(1, 800, 500)?
        .iter()
        .find(|p| p.widget.id == Some(id))
        .and_then(|p| p.clip)
}

/// **A band takes no room**: the work keeps its rectangle with the band
/// shown or hidden, and what the band covers of it is clipped away; the band
/// is as tall as what it shows, under its bar, along the work's foot.
#[test]
fn a_band_stands_over_the_work_and_takes_no_room() {
    let mut host = banded(BANDED);
    let work = rect(&host, 10).unwrap();
    let mixer = rect(&host, 14).unwrap();
    assert_eq!(mixer.x, work.x);
    assert_eq!(mixer.w, work.w, "across the whole work");
    assert_eq!(mixer.y + mixer.h, work.y + work.h, "along its foot");
    assert!(
        mixer.h >= 120.0 && mixer.h < 200.0,
        "as tall as it shows: {mixer:?}"
    );
    let clipped = clip(&host, 10).unwrap();
    assert!(
        clipped.y + clipped.h <= mixer.y,
        "{clipped:?} over {mixer:?}"
    );
    // which the work is told, for what it scrolls to be seen beside it
    let covered = |host: &Host| {
        let placed = host.layout_window(1, 800, 500).unwrap();
        placed
            .iter()
            .find(|p| p.widget.id == Some(10))
            .unwrap()
            .covered
    };
    assert_eq!(covered(&host), work.y + work.h - clipped.y - clipped.h);
    send(
        &mut host,
        GUI_SET,
        vec![
            OscType::Int(14),
            OscType::String("shown".into()),
            OscType::Int(0),
        ],
    );
    assert_eq!(rect(&host, 14), None, "hidden");
    assert_eq!(
        rect(&host, 10),
        Some(work),
        "the work's rectangle is its own"
    );
    assert_eq!(clip(&host, 10), None, "and nothing of it is covered");
    assert_eq!(covered(&host), 0.0);
}

/// **A band that fills itself with what it shows leaves half the work in
/// sight** until a hand sizes it.
#[test]
fn a_band_that_does_not_scroll_covers_half_the_work_at_most() {
    let mut host = banded(&BANDED.replace(r#""h":120"#, r#""h":400"#));
    let mut g = Gestures::default();
    let work = rect(&host, 10).unwrap();
    let mixer = rect(&host, 14).unwrap();
    assert!((mixer.h - work.h / 2.0).abs() <= 40.0, "{mixer:?}");
    let clipped = clip(&host, 10).unwrap();
    assert!(clipped.h >= work.h / 2.0 - 8.0, "{clipped:?} of {work:?}");
    let bar = f64::from(rect(&host, 11).unwrap().y);
    let edge = f64::from(mixer.y) - bar - 0.5;
    let x = f64::from(work.x + work.w * 0.5);
    drag(&mut g, &mut host, (x, edge), (x, edge - 80.0));
    let taller = rect(&host, 14).unwrap();
    assert!(
        (taller.h - mixer.h - 80.0).abs() <= 2.0,
        "a hand's is its own"
    );
}

/// **A band's inner edge sizes it**, and nothing else moves.
#[test]
fn a_bands_edge_dragged_sizes_the_band() {
    let mut host = banded(BANDED);
    let mut g = Gestures::default();
    let work = rect(&host, 10).unwrap();
    let mixer = rect(&host, 14).unwrap();
    let settings = rect(&host, 11).unwrap();
    // the divider stands over the band's bar, as tall as the panel's
    let bar = f64::from(settings.y);
    let edge = f64::from(mixer.y) - bar - 0.5;
    let x = f64::from(work.x + work.w * 0.5);
    drag(&mut g, &mut host, (x, edge), (x, edge - 80.0));
    let taller = rect(&host, 14).unwrap();
    assert!(
        (taller.h - mixer.h - 80.0).abs() <= 2.0,
        "{mixer:?} -> {taller:?}"
    );
    assert_eq!(rect(&host, 10), Some(work));
    assert_eq!(rect(&host, 11), Some(settings));
}

/// **A band shorter than what it shows is scrolled to its foot**, by the
/// wheel and with a bar beside it, and as tall as it shows it has neither:
/// what the wheel moves then is its way across.
#[test]
fn a_band_shorter_than_its_strips_scrolls_down_to_their_foot() {
    let band = |h: u32| {
        format!(
            r#"{{"type":"window","w":400,"h":300,"margin":0,"status":0,"children":[
                {{"id":5,"type":"dock","children":[
                  {{"id":10,"type":"label","text":"work"}},
                  {{"id":14,"type":"plane","flow":"row","axis":"x","zoom":0,"bars":1,"margin":6,
                    "title":"Mixer","panel":"band","children":[
                      {{"id":24,"type":"button","w":600,"h":{h}}}]}}]}}]}}"#
        )
    };
    let seen = |host: &Host, id: i32| {
        host.layout_window(1, 400, 300)
            .unwrap()
            .iter()
            .find(|p| p.widget.id == Some(id))
            .map(|p| p.rect)
            .unwrap()
    };
    let turn = |host: &mut Host, shift: bool| {
        let at = seen(host, 14);
        let mut ctx = ctx();
        (ctx.fb_w, ctx.fb_h, ctx.shift) = (400, 300, shift);
        let at = (f64::from(at.x) + 100.0, f64::from(at.y) + 20.0);
        for _ in 0..40 {
            Gestures::default().wheel(host, &ctx, at.0, at.1, -1.0);
        }
    };
    let mut short = banded(&band(900));
    let (mixer, strip) = (seen(&short, 14), seen(&short, 24));
    assert!(strip.y + strip.h > mixer.y + mixer.h, "its foot is cut");
    turn(&mut short, false);
    let strip = seen(&short, 24);
    assert!(
        strip.y + strip.h <= mixer.y + mixer.h,
        "{strip:?} in {mixer:?}"
    );
    assert_eq!(strip.x, mixer.x + 6.0, "and not across");
    turn(&mut short, true);
    assert!(seen(&short, 24).x < 0.0, "Shift turns it across");
    let mut whole = banded(&band(60));
    let strip = seen(&whole, 24);
    turn(&mut whole, false);
    let moved = seen(&whole, 24);
    assert_eq!(moved.y, strip.y);
    assert!(moved.x < strip.x, "across, with nothing below");
}

/// **A line said with no gesture to draw it asks for the bar it is on**: the
/// window's own, or the dock's footer that speaks for it, once.
#[test]
fn a_line_said_late_draws_the_bar_it_is_said_on() {
    use crate::host::status::Line;
    let mut host = banded(r#"{"type":"window","children":[]}"#);
    let said = |host: &Host, why: &str| {
        let mut effects = Vec::new();
        host.say_late(1, Line::of_reason(None, why), &mut effects);
        (effects.iter())
            .map(|e| match e {
                crate::host::HostEffect::Redraw(def) => *def,
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(said(&host, "one"), [1]);
    host.set_status_away(1, true);
    host.set_status_voice(9, Some(1));
    host.status_drawn(9);
    assert_eq!(said(&host, "two"), [9]);
}

/// **A strip whose column leaves its height to the band scrolls down too**: a
/// mixer's fader is as tall as it is given, so what is below is measured by
/// the least it stands in.
#[test]
fn a_band_of_faders_scrolls_down_to_their_foot() {
    let mut host = banded(
        r#"{"type":"window","w":400,"h":300,"margin":0,"status":0,"children":[
            {"id":5,"type":"dock","children":[
              {"id":10,"type":"label","text":"work"},
              {"id":14,"type":"plane","flow":"row","axis":"x","zoom":0,"bars":1,"margin":6,
                "title":"Mixer","panel":"band","children":[
                  {"id":24,"type":"layout","flow":"col","w":60,"children":[
                    {"id":25,"type":"slider","weight":1,"min_h":500},
                    {"id":26,"type":"button","h":30}]}]}]}]}"#,
    );
    let seen = |host: &Host, id: i32| {
        (host.layout_window(1, 400, 300).unwrap().iter())
            .find(|p| p.widget.id == Some(id))
            .map(|p| p.rect)
            .unwrap()
    };
    let mixer = seen(&host, 14);
    let foot = |host: &Host| {
        let at = seen(host, 26);
        at.y + at.h
    };
    assert!(foot(&host) > mixer.y + mixer.h, "its foot is cut");
    let mut ctx = ctx();
    (ctx.fb_w, ctx.fb_h) = (400, 300);
    let at = (f64::from(mixer.x) + 100.0, f64::from(mixer.y) + 20.0);
    for _ in 0..40 {
        Gestures::default().wheel(&mut host, &ctx, at.0, at.1, -1.0);
    }
    assert!(foot(&host) <= mixer.y + mixer.h, "{}", foot(&host));
    // **and has one bar, down**: the room it takes makes nothing go across
    // where the strips fit there
    let (placed, plane) = (host.layout_window(1, 400, 300).unwrap(), 14);
    let at = (placed.iter())
        .find(|p| p.widget.id == Some(plane))
        .expect("the band");
    let bars = crate::host::chrome::bars(&placed, at, &host.metrics);
    assert_eq!(bars.len(), 1);
    assert!(bars[0].bar.track.h > bars[0].bar.track.w);
}

/// **A band that says how tall it opens is that tall**, where what it shows
/// fills whatever it is given and would ask for the least of it.
#[test]
fn a_band_opens_as_tall_as_it_says() {
    let tall = |h: &str| {
        let host = banded(&format!(
            r#"{{"type":"window","w":400,"h":300,"margin":0,"status":0,"children":[
                {{"id":5,"type":"dock","children":[
                  {{"id":10,"type":"label","text":"work"}},
                  {{"id":14,"type":"plane","flow":"row","axis":"x","bars":1,"margin":6{h},
                    "title":"Mixer","panel":"band","children":[
                      {{"type":"layout","flow":"col","w":60,"children":[
                        {{"type":"slider","weight":1,"min_h":40}}]}}]}}]}}]}}"#
        ));
        rect(&host, 14).unwrap().h
    };
    let (least, said) = (tall(""), tall(r#","h":150"#));
    assert!(least < 100.0, "{least}");
    assert!((said - 150.0).abs() <= 1.0, "{said}");
}

/// **A band hidden and shown again is as tall as a hand left it**, the
/// window composed again in between, and once its layout is kept and laid.
#[test]
fn a_band_hidden_and_shown_again_keeps_its_height() {
    let mut host = banded(BANDED);
    let mut g = Gestures::default();
    let work = rect(&host, 10).unwrap();
    let mixer = rect(&host, 14).unwrap();
    let bar = f64::from(rect(&host, 11).unwrap().y);
    let edge = f64::from(mixer.y) - bar - 0.5;
    let x = f64::from(work.x + work.w * 0.5);
    drag(&mut g, &mut host, (x, edge), (x, edge - 80.0));
    let taller = rect(&host, 14).unwrap();
    assert!(taller.h > mixer.h + 50.0);
    let composed = |shown: i32| {
        let shown = format!(r#""title":"Mixer","shown":{shown}"#);
        BANDED.replace(r#""title":"Mixer""#, &shown)
    };
    for shown in [0, 1] {
        let args = vec![OscType::Int(1), OscType::String(composed(shown))];
        send(&mut host, GUI_DEF, args);
    }
    assert_eq!(rect(&host, 14), Some(taller));
}

/// **A panel moves only among the places of its kind**: the band dragged
/// beside the work stays a band, and a panel beside dragged onto the band
/// stays beside.
#[test]
fn a_panel_moves_only_among_its_kind() {
    let mut host = banded(BANDED);
    let mut g = Gestures::default();
    let work = rect(&host, 10).unwrap();
    let mixer = rect(&host, 14).unwrap();
    let settings = rect(&host, 11).unwrap();
    let band_grip = (f64::from(mixer.x) + 8.0, f64::from(mixer.y) - 10.0);
    drag(
        &mut g,
        &mut host,
        band_grip,
        (f64::from(work.x) + 20.0, 100.0),
    );
    assert_eq!(rect(&host, 14), Some(mixer));
    let grip = (f64::from(settings.x) + 8.0, f64::from(settings.y) - 10.0);
    drag(
        &mut g,
        &mut host,
        grip,
        (
            f64::from(mixer.x + mixer.w * 0.5),
            f64::from(mixer.y) + 20.0,
        ),
    );
    assert_eq!(rect(&host, 11), Some(settings));
    assert_eq!(rect(&host, 14), Some(mixer));
}

/// **The last open panel of a column folds only where the dock says
/// `dock_fold_last`**, and then the room under the bars stays empty.
#[test]
fn the_last_open_panel_folds_only_where_the_dock_says_so() {
    let column = |fold_last: u8| {
        format!(
            r#"{{"type":"window","w":800,"h":500,"margin":0,"status":0,"children":[
            {{"id":5,"type":"dock","dock_fold_last":{fold_last},"children":[
                {{"id":10,"type":"label","text":"work"}},
                {{"id":11,"type":"layout","title":"A","w":180,"dock_fold":1,
                 "children":[{{"id":21,"type":"toggle"}}]}},
                {{"id":12,"type":"layout","title":"B","w":180,"dock_fold":1,
                 "children":[{{"id":22,"type":"toggle"}}]}}]}}]}}"#
        )
    };
    for fold_last in [0, 1] {
        let mut host = banded(&column(fold_last));
        let mut g = Gestures::default();
        let fold = |host: &Host, id: i32| {
            let r = rect(host, id).unwrap();
            (f64::from(r.x) + 36.0, f64::from(r.y) - 10.0)
        };
        let a = fold(&host, 11);
        click(&mut g, &mut host, a);
        assert_eq!(rect(&host, 11), None, "the first folds either way");
        let b = fold(&host, 12);
        click(&mut g, &mut host, b);
        assert_eq!(
            rect(&host, 12).is_none(),
            fold_last == 1,
            "the last open one folds only with dock_fold_last"
        );
    }
}
