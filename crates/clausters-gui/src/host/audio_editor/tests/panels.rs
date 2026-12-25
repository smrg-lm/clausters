//! **Every application's panels by hand**, over a host with no window: a
//! panel shown by its verb, folded and opened by its fold mark, closed by
//! its close mark (and the application told), shown again where it stood,
//! dragged to the other side of the work and among another panel's tabs;
//! a band over the multitrack's tracks; the score's palettes all folded;
//! two windows of one application with panels of their own. The hand is
//! the gesture machine's, as a mouse's is.

use super::*;
use crate::host::gestures::{GestureCtx, GestureEffect, Gestures};
use clausters_gui_draw::rect::Rect;

/// The size every window here is laid out and handled at.
const W: u32 = 1000;
const H: u32 = 700;

/// **An application's window**, and the hand over it.
struct App {
    window: i32,
    client: ClientId,
    seq: i32,
    hand: Gestures,
}

impl App {
    /// **Application `kind` opened over `options`**, drawn with its dock.
    fn open(host: &mut Host, kind: &str, options: Value) -> App {
        let client = ClientId::Udp(std::net::SocketAddr::from((
            std::net::Ipv4Addr::LOCALHOST,
            57_995,
        )));
        let first = door(
            host,
            GUI_APP_OPEN,
            vec![
                OscType::Int(1),
                OscType::String(kind.into()),
                OscType::String(options.to_string()),
            ],
            client,
        );
        let opened = answered(host, first, 1);
        let window = opened["ok"]["window"].as_i64().expect("a window") as i32;
        until(host, "the window was never drawn with its dock", |h| {
            dock_of(h, window).is_some()
        });
        App {
            window,
            client,
            seq: 1,
            hand: Gestures::default(),
        }
    }

    /// The id of panel `name`'s node.
    fn id(&self, host: &Host, name: &str) -> i32 {
        let (_, leaves) = dock_of(host, self.window).unwrap();
        leaves
            .iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, id)| *id)
            .unwrap_or_else(|| panic!("no panel {name} in {leaves:?}"))
    }

    /// Where widget `id` stands, `None` when it is not placed.
    fn placed(&self, host: &Host, id: i32) -> Option<Rect> {
        host.layout_window(self.window, W, H)?
            .iter()
            .find(|p| p.widget.id == Some(id))
            .map(|p| p.rect)
    }

    /// Where panel `name`'s body stands.
    fn panel(&self, host: &Host, name: &str) -> Option<Rect> {
        self.placed(host, self.id(host, name))
    }

    /// Where the dock's work stands.
    fn work(&self, host: &Host) -> Rect {
        let (dock, _) = dock_of(host, self.window).unwrap();
        let dock = host.window_def(self.window).unwrap().find(dock).unwrap();
        let work = dock.children[0].id.expect("a numbered work");
        self.placed(host, work).unwrap()
    }

    /// **The window's panels as its application says them**, each with
    /// whether it is shown.
    fn said(&mut self, host: &mut Host) -> Value {
        self.seq += 1;
        let first = door(
            host,
            GUI_APP_CALL,
            vec![
                OscType::Int(self.seq),
                OscType::Int(self.window),
                OscType::String(json!({"member": {"verb": "panels"}}).to_string()),
            ],
            self.client,
        );
        answered(host, first, self.seq)["ok"].clone()
    }

    /// What the hand or a command emitted, delivered to the window's owner.
    fn deliver(&self, host: &mut Host, effects: Vec<GestureEffect>) {
        for effect in effects {
            if let GestureEffect::Emit {
                def_id,
                widget_id,
                seq,
                args,
            } = effect
            {
                let message = host.event_message(widget_id, seq, args);
                host.deliver(def_id, &message);
            }
        }
        host.take_effects();
    }

    /// **The window's verb `name`**, as a key or a menu entry, and the
    /// window corrected until panel `panel` is placed, or not, as `placed`
    /// says.
    fn verb(&mut self, host: &mut Host, name: &str, panel: &str, placed: bool) {
        let ctx = GestureCtx::new(self.window, W, H);
        let effects = self.hand.command(host, &ctx, name);
        self.deliver(host, effects);
        let me = &*self;
        until(host, name, |h| me.panel(h, panel).is_some() == placed);
    }

    /// A press at `a`, carried to `b` in steps, let go there.
    fn drag(&mut self, host: &mut Host, a: (f64, f64), b: (f64, f64)) {
        let ctx = GestureCtx::new(self.window, W, H);
        let mut out = self.hand.motion(host, &ctx, a.0, a.1);
        out.extend(self.hand.press(host, &ctx, a.0, a.1));
        for i in 1..=6 {
            let t = f64::from(i) / 6.0;
            out.extend(
                self.hand
                    .drag_to(host, &ctx, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
            );
        }
        out.extend(self.hand.release(host, &ctx, b.0, b.1));
        self.deliver(host, out);
    }

    fn click(&mut self, host: &mut Host, at: (f64, f64)) {
        self.drag(host, at, at);
    }
}

/// A point of the bar over a panel whose body stands at `body`, `dx` from
/// its start (or, negative, from its end).
fn on_bar(body: Rect, dx: f64) -> (f64, f64) {
    let x = if dx < 0.0 {
        f64::from(body.x + body.w) + dx
    } else {
        f64::from(body.x) + dx
    };
    (x, f64::from(body.y) - 10.0)
}

/// The grip, the fold mark and the close mark of a panel's bar.
const GRIP: f64 = 8.0;
const FOLD: f64 = 36.0;
const CLOSE: f64 = -20.0;

fn near(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() <= 1.0
        && (a.y - b.y).abs() <= 1.0
        && (a.w - b.w).abs() <= 1.0
        && (a.h - b.h).abs() <= 1.0
}

/// **Two panels `a` over `b` on one side of the work, by hand**: shown by
/// their verbs, `a` folded and opened again, closed and the application
/// told, shown again where it stood, dragged to the other side of the work,
/// and `b` dragged among its tabs; the window composed again keeps them
/// there.
fn by_hand(host: &mut Host, app: &mut App, a: &str, b: &str) {
    app.verb(host, &format!("show_panel:{a}"), a, true);
    app.verb(host, &format!("show_panel:{b}"), b, true);
    let ra = app.panel(host, a).unwrap();
    let rb = app.panel(host, b).unwrap();
    assert!(
        (ra.x - rb.x).abs() <= 1.0 && ra.y < rb.y,
        "{a} over {b}: {ra:?} {rb:?}"
    );
    // folded by its fold mark, its body is not placed and the other takes
    // the room; opened again, as it was
    app.click(host, on_bar(ra, FOLD));
    assert_eq!(app.panel(host, a), None, "{a} folded");
    assert!(app.panel(host, b).unwrap().h > rb.h, "{b} takes the room");
    app.click(host, on_bar(ra, FOLD));
    assert!(near(app.panel(host, a).unwrap(), ra), "{a} opened again");
    // closed by its close mark: hidden, and its application told
    app.click(host, on_bar(ra, CLOSE));
    assert_eq!(app.panel(host, a), None, "{a} closed");
    let window = app.window;
    let said = app.said(host);
    assert_eq!(said[a], false, "the application recorded the close: {said}");
    assert_eq!(said[b], true, "{said}");
    // shown again, where it stood
    app.verb(host, &format!("show_panel:{a}"), a, true);
    assert!(
        near(app.panel(host, a).unwrap(), ra),
        "{a} where it stood: {ra:?} -> {:?}",
        app.panel(host, a)
    );
    assert_eq!(window, app.window);
    // dragged by its grip to the other side of the work
    let ra = app.panel(host, a).unwrap();
    let work = app.work(host);
    let right = ra.x > work.x;
    let far = if right {
        f64::from(work.x) + 12.0
    } else {
        f64::from(work.x + work.w) - 12.0
    };
    app.drag(
        host,
        on_bar(ra, GRIP),
        (far, f64::from(work.y + work.h * 0.5)),
    );
    let moved = app.panel(host, a).unwrap();
    let work = app.work(host);
    if right {
        assert!(moved.x + moved.w <= work.x + 1.0, "{a} left: {moved:?}");
    } else {
        assert!(moved.x >= work.x + work.w - 1.0, "{a} right: {moved:?}");
    }
    // `b` dragged onto its bar joins its tabs: one of the two is shown
    let rb = app.panel(host, b).unwrap();
    app.drag(
        host,
        on_bar(rb, GRIP),
        on_bar(moved, f64::from(moved.w) * 0.5),
    );
    let shown = [app.panel(host, a), app.panel(host, b)];
    assert_eq!(
        shown.iter().flatten().count(),
        1,
        "{a} and {b} are tabs of one panel: {shown:?}"
    );
    let tabs = *shown.iter().flatten().next().unwrap();
    let said = app.said(host);
    assert_eq!(
        (said[a].clone(), said[b].clone()),
        (json!(true), json!(true))
    );
    // a window composed again keeps them as the hand left them
    let other = said
        .as_object()
        .unwrap()
        .iter()
        .find(|(n, s)| *n != a && *n != b && **s == json!(false))
        .map(|(n, _)| n.clone());
    if let Some(other) = other {
        app.verb(host, &format!("show_panel:{other}"), &other, true);
        let shown = [app.panel(host, a), app.panel(host, b)];
        assert_eq!(shown.iter().flatten().count(), 1, "still tabs: {shown:?}");
        assert!(
            (shown.iter().flatten().next().unwrap().x - tabs.x).abs() <= 1.0,
            "still on the side it was dragged to"
        );
    }
}

/// **The audio editor's settings and processes, by hand**, over a take.
#[test]
fn the_audio_editor_s_panels_by_hand() {
    let path = take("panels-by-hand", 48_000);
    let mut host = host();
    let mut app = App::open(&mut host, "audio", json!({"path": path, "title": "take"}));
    by_hand(&mut host, &mut app, "spectrogram_settings", "processes");
    host.close_audio(app.window);
    let _ = std::fs::remove_file(&path);
}

/// **The notes editor's events and display settings, by hand.**
#[test]
fn the_notes_editor_s_panels_by_hand() {
    let mut host = host();
    let mut app = App::open(&mut host, "notes", json!({"title": "roll"}));
    by_hand(&mut host, &mut app, "events", "display");
}

/// A multitrack of two tracks.
fn two_tracks() -> Value {
    json!({"multitrack": {"tracks": [
        {"id": 1, "name": "a", "takeLanes": [{"id": 2}]},
        {"id": 3, "name": "b", "takeLanes": [{"id": 4}]}]}, "title": "untitled"})
}

/// **The multitrack's inspector and effects, by hand**; and its band, in
/// a window of its own: the mixer over the tracks, which keep their
/// rectangle; closed by its close mark and the application told, shown
/// again where it stood; the routing a tab of the same band, the mixer
/// behind it until the routing is hidden; dragged beside the tracks, still
/// the band.
#[test]
fn the_multitrack_s_panels_and_band_by_hand() {
    let mut host = host();
    let mut app = App::open(&mut host, "multitrack", two_tracks());
    by_hand(&mut host, &mut app, "inspector", "effects");

    let mut app = App::open(&mut host, "multitrack", two_tracks());
    let tracks = app.work(&host);
    app.verb(&mut host, "show_panel:mixer", "mixer", true);
    assert_eq!(app.work(&host), tracks, "the band takes no room");
    let mixer = app.panel(&host, "mixer").unwrap();
    assert!(
        mixer.y + mixer.h <= tracks.y + tracks.h + 1.0 && mixer.y > tracks.y,
        "over the tracks' foot: {mixer:?} {tracks:?}"
    );
    app.click(&mut host, on_bar(mixer, CLOSE));
    assert_eq!(app.panel(&host, "mixer"), None, "closed");
    assert_eq!(
        app.said(&mut host)["mixer"],
        false,
        "and its application told"
    );
    app.verb(&mut host, "show_panel:mixer", "mixer", true);
    assert!(
        near(app.panel(&host, "mixer").unwrap(), mixer),
        "where it stood"
    );
    // the routing, a tab of the same band
    app.verb(&mut host, "show_panel:routing", "routing", true);
    assert_eq!(app.panel(&host, "mixer"), None, "a tab behind the routing");
    assert_eq!(app.work(&host), tracks);
    // the verb of the one behind brings it to the front, and hides it only
    // from there
    app.verb(&mut host, "toggle_panel:mixer", "mixer", true);
    assert_eq!(app.panel(&host, "routing"), None, "behind");
    assert_eq!(app.said(&mut host)["routing"], true, "and shown still");
    app.verb(&mut host, "toggle_panel:mixer", "mixer", false);
    app.verb(&mut host, "show_panel:mixer", "mixer", true);
    app.verb(&mut host, "show_panel:routing", "routing", true);
    // a band goes nowhere but among its band's tabs
    let routing = app.panel(&host, "routing").unwrap();
    app.drag(
        &mut host,
        on_bar(routing, GRIP),
        (
            f64::from(tracks.x) + 12.0,
            f64::from(tracks.y + tracks.h * 0.3),
        ),
    );
    assert!(
        near(app.panel(&host, "routing").unwrap(), routing),
        "still the band"
    );
    assert_eq!(app.work(&host), tracks);
    // the routing hidden by its verb, the mixer is in view again
    app.verb(&mut host, "hide_panel:routing", "routing", false);
    assert!(app.panel(&host, "mixer").is_some(), "the mixer in view");
    app.verb(&mut host, "hide_panel:mixer", "mixer", false);
    assert_eq!(app.work(&host), tracks);
}

/// **Two windows of one application have panels of their own**: what one
/// shows, the other does not.
#[test]
fn two_windows_of_one_application_have_panels_of_their_own() {
    let mut host = host();
    let mut one = App::open(&mut host, "multitrack", two_tracks());
    let mut two = App::open(&mut host, "multitrack", two_tracks());
    assert_ne!(one.window, two.window);
    one.verb(&mut host, "show_panel:inspector", "inspector", true);
    two.verb(&mut host, "show_panel:mixer", "mixer", true);
    assert_eq!(two.panel(&host, "inspector"), None);
    assert_eq!(one.panel(&host, "mixer"), None);
    let (a, b) = (one.said(&mut host), two.said(&mut host));
    assert_eq!(
        (a["inspector"].clone(), a["mixer"].clone()),
        (json!(true), json!(false))
    );
    assert_eq!(
        (b["inspector"].clone(), b["mixer"].clone()),
        (json!(false), json!(true))
    );
}

/// **The score's palettes all folded leave the room under their bars
/// empty**: each open one folded by its fold mark, the last one too
/// (`dock_fold_last`), and none of them placed.
#[cfg(feature = "score")]
#[test]
fn the_score_s_palettes_all_fold() {
    let mut host = host();
    let mut app = App::open(&mut host, "score", json!({"title": "score"}));
    let said = app.said(&mut host);
    // the history, on the other side of the page, is closed until asked for
    assert_eq!(said["history"], false, "{said}");
    let names: Vec<String> = said.as_object().unwrap().keys().cloned().collect();
    assert!(names.len() > 5, "{said}");
    // the first opens open, the others folded
    let open: Vec<&String> = names
        .iter()
        .filter(|n| app.panel(&host, n).is_some())
        .collect();
    assert_eq!(open, [&"notes".to_string()], "{open:?}");
    let notes = app.panel(&host, "notes").unwrap();
    app.click(&mut host, on_bar(notes, FOLD));
    for name in &names {
        assert_eq!(app.panel(&host, name), None, "{name} folded");
    }
    let said = app.said(&mut host);
    assert!(
        said.as_object()
            .unwrap()
            .iter()
            .all(|(name, s)| *s == json!(name != "history")),
        "folded is not closed: {said}"
    );
    app.click(&mut host, on_bar(notes, FOLD));
    assert!(
        near(app.panel(&host, "notes").unwrap(), notes),
        "opened again"
    );
}

/// **The panels are found as they were left in the project, and another
/// project has its own**: a multitrack whose inspector a hand moved to the
/// left of the tracks, with the effects among its tabs, closed and opened
/// again in the project, finds them so as they are shown; a host in
/// another project opens them where they stand at first.
#[test]
fn the_panels_are_found_as_they_were_left_in_the_project() {
    use crate::host::remember::{HOST_ENTRY, Projects};
    let folder = |name: &str| {
        let folder = std::env::temp_dir().join(format!("host-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    };
    let (one, two) = (folder("panels-one"), folder("panels-two"));
    let project = |f: &std::path::Path| clausters_core::formats::project::Project::told(f.into());
    let record = Shared::default();
    let in_project = |f: &std::path::Path| {
        let mut host = host();
        host.set_project(Some(project(f))).unwrap();
        host.keep_projects(Projects::kept_by(Box::new(record.clone())), false);
        host
    };

    let mut host = in_project(&one);
    let mut app = App::open(&mut host, "multitrack", two_tracks());
    app.verb(&mut host, "show_panel:inspector", "inspector", true);
    app.verb(&mut host, "show_panel:effects", "effects", true);
    let inspector = app.panel(&host, "inspector").unwrap();
    let work = app.work(&host);
    app.drag(
        &mut host,
        on_bar(inspector, GRIP),
        (f64::from(work.x) + 12.0, f64::from(work.y + work.h * 0.5)),
    );
    let inspector = app.panel(&host, "inspector").unwrap();
    let effects = app.panel(&host, "effects").unwrap();
    app.drag(
        &mut host,
        on_bar(effects, GRIP),
        on_bar(inspector, f64::from(inspector.w) * 0.5),
    );
    let left = [app.panel(&host, "inspector"), app.panel(&host, "effects")];
    assert_eq!(
        left.iter().flatten().count(),
        1,
        "tabs of one panel: {left:?} {inspector:?} {effects:?}"
    );
    let tab = *left
        .iter()
        .flatten()
        .next()
        .expect("one of the two in view");
    assert!(tab.x < app.work(&host).x, "on the left: {tab:?}");
    let window = app.window;
    host.closed_by_user(window);
    until(&mut host, "the window never closed", |h| {
        !h.owns_audio(window)
    });
    let root = one.to_string_lossy().into_owned();
    let entry = host.projects.entry(&root, HOST_ENTRY).expect("kept");
    assert!(
        entry["panels"]["multitrack"]["layout"].is_object(),
        "{entry}"
    );

    // opened again in the project: the panels stand as they were left
    let mut app = App::open(&mut host, "multitrack", two_tracks());
    assert_eq!(
        app.panel(&host, "inspector"),
        None,
        "hidden as a window opens"
    );
    app.verb(&mut host, "show_panel:inspector", "inspector", true);
    app.verb(&mut host, "show_panel:effects", "effects", true);
    let again = [app.panel(&host, "inspector"), app.panel(&host, "effects")];
    assert_eq!(
        again.iter().flatten().count(),
        1,
        "tabs of one panel: {again:?}"
    );
    let shown = *again.iter().flatten().next().unwrap();
    assert_eq!((shown.x, shown.w), (tab.x, tab.w), "where it was left");
    let window = app.window;
    host.closed_by_user(window);
    until(&mut host, "the window never closed", |h| {
        !h.owns_audio(window)
    });

    // another project keeps its own: there, the inspector is on the right
    let mut other = in_project(&two);
    let mut app = App::open(&mut other, "multitrack", two_tracks());
    app.verb(&mut other, "show_panel:inspector", "inspector", true);
    let inspector = app.panel(&other, "inspector").unwrap();
    assert!(
        inspector.x > app.work(&other).x,
        "on the right: {inspector:?}"
    );
    let _ = std::fs::remove_dir(&one);
    let _ = std::fs::remove_dir(&two);
}
