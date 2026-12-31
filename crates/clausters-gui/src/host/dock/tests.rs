//! The dock's tests: the layout, the hand and the door with no device,
//! and the composed picture against each pane's own.

use serde_json::json;

use clausters_gui_draw::paint::Mesh;

use super::call::Call;
use super::*;
use crate::host::menu::Entry;

/// The size roles the tests lay out with: the shipped ones, a divider of
/// `divider` pixels.
fn metrics(divider: f32) -> Metrics {
    Metrics {
        divider_w: divider,
        ..Metrics::default()
    }
}

/// A dock of `size` holding `panes` as columns.
fn dock(size: (u32, u32), divider: f32, panes: &[i32]) -> Dock {
    let mut d = Dock::new(size, metrics(divider));
    for &p in panes {
        d.add(p);
    }
    d.take_dirty();
    d
}

/// Where part `want` of group `group`'s bar is.
fn part(d: &Dock, group: usize, want: BarPart) -> Rect {
    d.bar_parts(&d.groups()[group].clone())
        .into_iter()
        .find(|(p, _)| *p == want)
        .map(|(_, r)| r)
        .expect("the bar has it")
}

/// What a hand drags group `group`'s first window by: its tab, or the title
/// of a panel showing no tabs.
fn handle(d: &Dock, group: usize) -> Rect {
    if d.shows_tabs(&d.groups()[group].panes) {
        part(d, group, BarPart::Tab(0))
    } else {
        part(d, group, BarPart::Title)
    }
}

/// Opens the menu a hand asked for, as whoever holds the dock does, over a
/// pane that does `own`.
fn answer_menu(d: &mut Dock, own: Vec<Entry>) {
    let (pane, at) = d.take_menu_asked().expect("a menu asked for");
    d.open_pane_menu(pane, at, own);
}

/// The height of a tab strip in these tests.
fn strip(d: &Dock) -> u32 {
    d.groups()[0].body.y
}

/// **Panes are equal columns with a divider between them**, each under its
/// tab strip, the last taking what the division left; a pane taken out gives
/// its room to the others.
#[test]
fn panes_are_equal_columns_and_share_a_removed_panes_room() {
    let mut ws = dock((403, 100), 3.0, &[1]);
    let s = strip(&ws);
    assert!(s > 0 && s < 50, "a strip of a line of control: {s}");
    assert_eq!(
        ws.rect(1),
        Some(PaneRect {
            x: 0,
            y: s,
            w: 403,
            h: 100 - s
        })
    );
    ws.add(2);
    ws.add(3);
    let rects: Vec<_> = ws.placed().map(|(_, r)| (r.x, r.w)).collect();
    assert_eq!(rects, [(0, 132), (135, 133), (271, 132)]);
    assert!(ws.remove(2));
    let rects: Vec<_> = ws.placed().map(|(id, r)| (id, r.x, r.w)).collect();
    assert_eq!(rects, [(1, 0, 200), (3, 203, 200)]);
    assert!(!ws.remove(2), "a pane is taken out once");
    assert!(!ws.add(1), "a pane is added once");
}

/// **A point is in the pane under it, in the pane's own pixels**; a divider
/// and a tab strip are in none.
#[test]
fn a_point_is_read_in_the_pane_under_it() {
    let ws = dock((204, 80), 4.0, &[7, 8]);
    let s = f64::from(strip(&ws));
    assert_eq!(ws.at(10.0, s + 5.0), Some((7, (10.0, 5.0))));
    assert_eq!(ws.at(110.0, s + 20.0), Some((8, (6.0, 20.0))));
    assert_eq!(ws.at(101.0, s + 20.0), None, "the divider");
    assert_eq!(ws.at(10.0, s - 1.0), None, "the tab strip");
    assert_eq!(ws.at(10.0, 90.0), None, "below the surface");
}

/// **A press holds its pane until the release**: motion keeps going to it in
/// its own pixels wherever the pointer is, no pane hears the pointer leave
/// meanwhile, and the keyboard follows the press.
#[test]
fn a_press_holds_its_pane_until_the_release() {
    let mut ws = dock((204, 80), 4.0, &[7, 8]);
    let s = f64::from(strip(&ws));
    assert_eq!(ws.focus(), Some(8), "the pane added last has the keyboard");
    let m = ws.moved(10.0, s + 10.0);
    assert_eq!(m.to, Some((7, (10.0, 10.0))));
    assert_eq!(m.left, None);
    assert_eq!(ws.pressed(), Some(7));
    assert_eq!(ws.focus(), Some(7), "a press gives its pane the keyboard");
    let m = ws.moved(150.0, s + 10.0);
    assert_eq!(m.to, Some((7, (150.0, 10.0))), "the drag stays in pane 7");
    assert_eq!(m.left, None);
    assert_eq!(
        ws.left(),
        None,
        "a held pane keeps the pointer off the surface"
    );
    assert_eq!(ws.released(), Some(7));
    let m = ws.moved(150.0, s + 10.0);
    assert_eq!(m.to, Some((8, (46.0, 10.0))));
    assert_eq!(m.left, Some(7), "crossing into pane 8 leaves pane 7");
    assert_eq!(ws.left(), Some(8));
    assert_eq!(ws.pointer(), None);
}

/// **A pane taken out lets go of the hand** that was on it, and the keyboard
/// goes to a pane that is shown.
#[test]
fn a_removed_pane_lets_go_of_the_hand() {
    let mut ws = dock((204, 80), 4.0, &[7, 8]);
    let s = f64::from(strip(&ws));
    ws.moved(150.0, s + 10.0);
    ws.pressed();
    ws.remove(8);
    assert_eq!(ws.held(), None);
    assert_eq!(ws.pointer(), None);
    assert_eq!(ws.focus(), Some(7));
}

/// **A divider dragged moves the room between its two neighbours**, no pane
/// hears the drag, and neither neighbour is taken under its least.
#[test]
fn a_dragged_divider_trades_room_between_its_neighbours() {
    let mut ws = dock((404, 200), 4.0, &[1, 2]);
    let s = f64::from(strip(&ws));
    let gap = ws.dividers()[0].rect;
    assert_eq!((gap.x, gap.w), (200.0, 4.0));
    let m = ws.moved(202.0, s + 50.0);
    assert_eq!(m.to, None, "the divider is no pane's");
    assert!(
        ws.take_dirty().chrome,
        "the divider under the pointer lights"
    );
    assert_eq!(ws.pressed(), None, "a press on a divider is the dock's");
    let m = ws.moved(252.0, s + 60.0);
    assert_eq!(m.to, None);
    assert!(ws.take_dirty().layout);
    let widths: Vec<_> = ws.placed().map(|(_, r)| r.w).collect();
    assert_eq!(widths, [250, 150]);
    ws.moved(2000.0, s + 60.0);
    let least = 2 * ws.groups()[0].strip.h as u32;
    assert_eq!(
        ws.rect(2).map(|r| r.w),
        Some(least),
        "pane 2 keeps its least"
    );
    assert_eq!(ws.released(), None);
    let shares = ws.tree().shares(&[]).expect("a split");
    assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-5);
}

/// **A tab pressed shows its pane**; the one it hid is no longer placed, and
/// the keyboard goes to the shown one.
#[test]
fn a_tab_pressed_shows_its_pane() {
    let mut ws = dock((400, 200), 4.0, &[1, 2]);
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    assert_eq!(ws.tree().to_json(), json!({"tabs": [1, 2], "active": 2}));
    assert!(ws.shown(2) && !ws.shown(1));
    assert!(ws.take_dirty().layout);
    let first = part(&ws, 0, BarPart::Tab(0));
    ws.moved(f64::from(first.x + 2.0), f64::from(first.y + 2.0));
    assert_eq!(ws.pressed(), None, "a press on a tab is the dock's");
    assert_eq!(ws.released(), None);
    assert!(ws.shown(1) && !ws.shown(2));
    assert_eq!(ws.focus(), Some(1));
    assert_eq!(ws.placed().map(|(id, _)| id).collect::<Vec<_>>(), [1]);
    assert_eq!(
        ws.rect(2),
        ws.rect(1),
        "a hidden tab keeps its group's body"
    );
}

/// **A tab dragged lands where it is let go**: on another group's body a
/// group of its own on the side whose edge is near, or among its tabs from
/// the middle; the place is shown while it is dragged.
#[test]
fn a_dragged_tab_lands_where_it_is_let_go() {
    let mut ws = dock((400, 300), 4.0, &[1, 2, 3]);
    // pane 3's tab, dragged into the middle of pane 1's body: joins it
    let tab = handle(&ws, 2);
    let (tx, ty) = (f64::from(tab.x + tab.w * 0.5), f64::from(tab.y + 3.0));
    ws.moved(tx, ty);
    ws.pressed();
    ws.moved(tx + 2.0, ty + 2.0);
    assert_eq!(
        ws.landing(),
        None,
        "a few pixels choose the tab, not drag it"
    );
    let one = ws.rect(1).expect("placed");
    let (cx, cy) = (f64::from(one.x + one.w / 2), f64::from(one.y + one.h / 2));
    ws.moved(cx, cy);
    let (landing, place) = ws.landing().expect("over a group");
    assert_eq!(landing, Landing::Join { of: 1, at: None });
    assert_eq!(place, one.rect());
    ws.released();
    assert_eq!(ws.groups().len(), 2);
    assert_eq!(ws.groups()[0].panes, [1, 3]);
    assert!(ws.shown(3));
    // pane 2's tab, dragged near pane 3's bottom edge: a group under it
    let tab = handle(&ws, 1);
    ws.moved(f64::from(tab.x + tab.w * 0.5), f64::from(tab.y + 3.0));
    ws.pressed();
    let body = ws.rect(3).expect("placed");
    ws.moved(
        f64::from(body.x + body.w / 2),
        f64::from(body.y + body.h - 4),
    );
    let (landing, place) = ws.landing().expect("over a group");
    assert_eq!(
        landing,
        Landing::Split {
            of: 3,
            side: Side::Bottom
        }
    );
    assert_eq!(place.h, body.h as f32 * 0.5);
    ws.released();
    assert_eq!(
        ws.tree().to_json()["split"],
        json!("col"),
        "the tabs of 1 and 3 over pane 2"
    );
    assert_eq!(ws.tree().panes(), [1, 3, 2]);
}

/// **A tab dragged past the dock's edge lands out of it**: the dock moves
/// nothing and tells its front which pane to give a window of its own.
#[test]
fn a_tab_dragged_out_of_the_dock_is_told_to_the_front() {
    let mut ws = dock((400, 300), 4.0, &[1, 2]);
    let tab = handle(&ws, 1);
    ws.moved(f64::from(tab.x + tab.w * 0.5), f64::from(tab.y + 3.0));
    ws.pressed();
    ws.moved(450.0, 100.0);
    let (landing, place) = ws.landing().expect("out");
    assert_eq!(landing, Landing::Out);
    assert_eq!(
        place,
        ws.rect(2).expect("placed").rect(),
        "the pane it leaves"
    );
    ws.take_dirty();
    assert_eq!(ws.released(), None);
    assert_eq!(ws.take_dirty().out, [2]);
    assert_eq!(ws.tree().panes(), [1, 2], "the front takes it out");
    assert!(ws.land(2, Landing::Out).is_err());
    assert_eq!(
        Call::read(r#"{"verb": "undock", "pane": 2}"#),
        Ok(Call::Undock(2))
    );
    assert_eq!(
        Call::read(r#"{"verb": "dock", "pane": 2}"#),
        Ok(Call::Dock(2))
    );
}

/// **A page is a layout of its own**: a page of panels is made and shown;
/// switching pages hides what the shown page does not name and frees
/// nothing; every page keeps its arrangement.
#[test]
fn a_page_keeps_its_own_arrangement() {
    let mut ws = dock((600, 400), 4.0, &[1, 2]);
    assert_eq!(ws.page_names(), [FIRST_PAGE]);
    ws.take_dirty();
    ws.show_page("Mix");
    ws.add(3);
    assert_eq!(ws.page_name(), "Mix");
    assert!(ws.take_dirty().layout);
    assert_eq!(ws.placed().map(|(id, _)| id).collect::<Vec<_>>(), [3]);
    assert!(
        ws.holds(1) && !ws.shown(1),
        "a pane on another page is kept, hidden"
    );
    assert_eq!(ws.rect(1), None);
    ws.place(1).expect("on this page too");
    ws.land(
        1,
        Landing::Split {
            of: 3,
            side: Side::Bottom,
        },
    )
    .expect("under the other");
    let here = ws.tree().to_json();
    assert!(ws.show_page(FIRST_PAGE));
    assert_eq!(ws.tree().panes(), [1, 2], "the first page as it was left");
    assert!(ws.show_page("Mix"));
    assert_eq!(ws.tree().to_json(), here, "and this one as it was left");
    // a pane freed leaves every page
    ws.remove(1);
    assert_eq!(ws.tree().panes(), [3]);
    ws.show_page(FIRST_PAGE);
    assert_eq!(ws.tree().panes(), [2]);
    // the page tabs are a panel's: their strip is a panel's bar
    assert_eq!(ws.page_strip_h(), ws.strip_h());
    // a page closed: its arrangement goes, its panes stay
    ws.close_page("Mix").expect("closes");
    assert!(ws.holds(3) && !ws.shown(3));
    // one page left: the strip goes and the page takes its room
    let whole = ws.groups()[0].whole;
    assert_eq!(whole.y + whole.h, ws.size.1, "{whole:?}");
    assert!(
        ws.close_page(FIRST_PAGE).is_err(),
        "the dock keeps one page"
    );
}

/// **The page strip switches pages**, a page's cross closes it (the
/// first page has none), its tabs open no menu, and a tab dropped on another
/// page's tab moves its pane there. It shows only while there are two pages
/// to choose from.
#[test]
fn the_page_strip_switches_and_takes_a_dragged_tab() {
    let mut ws = dock((600, 400), 4.0, &[1, 2]);
    let press = |ws: &mut Dock, r: Rect| {
        ws.moved(f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5));
        ws.pressed();
        ws.released();
    };
    assert_eq!(ws.page_strip().h, 0.0, "no strip for one page");
    assert_eq!(ws.groups()[0].body.y + ws.groups()[0].body.h, 400);
    ws.new_page(None, true).expect("a copy");
    assert!(ws.page_strip().h > 0.0, "a strip for two");
    assert_eq!(ws.page_names(), [FIRST_PAGE, "Page 2"]);
    assert_eq!(ws.page_name(), "Page 2");
    assert_eq!(ws.tree().panes(), [1, 2], "a copy of the page shown");
    ws.new_page(None, false).expect("a page");
    let parts = ws.page_parts();
    assert!(
        !parts.iter().any(|(p, _)| *p == PagePart::Close(0)),
        "the first page has no cross"
    );
    assert_eq!(parts.len(), 5, "three tabs, two crosses, no new page's tab");
    let first = ws.page_tab(0).expect("a tab");
    ws.moved(f64::from(first.x + 4.0), f64::from(first.y + first.h * 0.5));
    assert!(ws.context_pressed(), "the dock takes the press");
    assert!(ws.menu().is_none(), "and opens no menu");
    press(&mut ws, first);
    assert_eq!(ws.page_name(), FIRST_PAGE);
    // Page 3's cross closes it
    let cross = parts
        .iter()
        .find(|(p, _)| *p == PagePart::Close(2))
        .expect("a cross")
        .1;
    press(&mut ws, cross);
    assert_eq!(ws.page_names(), [FIRST_PAGE, "Page 2"]);
    // pane 2's tab dragged onto Page 2's tab: it leaves this page
    let tab = handle(&ws, 1);
    ws.moved(f64::from(tab.x + tab.w * 0.5), f64::from(tab.y + 3.0));
    ws.pressed();
    let to = ws.page_tab(1).expect("a tab");
    ws.moved(f64::from(to.x + 2.0), f64::from(to.y + to.h * 0.5));
    ws.moved(f64::from(to.x + 4.0), f64::from(to.y + to.h * 0.5));
    assert_eq!(ws.landing().map(|l| l.0), Some(Landing::Page(1)));
    ws.released();
    assert_eq!(ws.tree().panes(), [1]);
    assert!(ws.holds(2));
    ws.show_page("Page 2");
    assert_eq!(ws.tree().panes(), [1, 2]);
}

/// **An application is a page**: a window naming a page opens on a new
/// one of its own (named after it, numbered when taken) with no panel's bar
/// over it; a panel opened meanwhile goes to a page that is not an
/// application's; no pane is dragged, placed or moved onto an application's
/// page, nor the application off it; its cross closes the application, and
/// the application's going takes its page.
#[test]
fn an_application_is_alone_on_a_page_of_its_own() {
    let mut ws = dock((600, 400), 4.0, &[1]);
    assert!(ws.add_on(7, Some("Score")));
    assert_eq!(ws.page_names(), [FIRST_PAGE, "Score"]);
    assert_eq!(ws.page_name(), "Score");
    assert!(ws.is_app(7) && ws.page_app(1) == Some(7));
    let g = &ws.groups()[0];
    assert_eq!(g.strip.h, 0.0, "no panel's bar over an application");
    assert_eq!(g.body, g.whole);
    assert!(ws.add_on(8, Some("Score")));
    assert_eq!(ws.page_names(), [FIRST_PAGE, "Score", "Score 2"]);
    // a panel opened while an application is shown goes to the first page
    assert!(ws.add_on(9, None));
    assert_eq!(ws.page_name(), FIRST_PAGE);
    assert_eq!(ws.tree().panes(), [1, 9]);
    assert!(ws.groups()[0].strip.h > 0.0, "a panel keeps its bar");
    // nothing joins an application, nor leaves it
    assert!(ws.land(9, Landing::Page(1)).is_err());
    assert!(ws.land(1, Landing::Join { of: 7, at: None }).is_err());
    assert!(ws.place(7).is_err(), "an application stays on its page");
    ws.show_page("Score");
    assert!(ws.place(1).is_err(), "a panel stays off it");
    assert_eq!(ws.tree().panes(), [7]);
    // its page is no new page's copy
    let copy = ws.new_page(None, true).expect("a page");
    assert!(ws.tree().panes().is_empty());
    ws.close_page(&copy).expect("closed");
    // its cross asks the application to close; its going takes the page
    ws.close_page("Score").expect("closed");
    assert_eq!(ws.take_dirty().close, [7]);
    assert!(ws.remove(7));
    assert_eq!(ws.page_names(), [FIRST_PAGE, "Score 2"]);
}

/// **A pane selected on another page is shown**: its page comes forward
/// first, so whatever selected it (a window asking a question) is seen.
#[test]
fn a_pane_selected_on_another_page_brings_its_page() {
    let mut ws = dock((600, 400), 4.0, &[1]);
    assert!(ws.add_on(7, Some("Roll")));
    assert_eq!(ws.page_name(), "Roll");
    ws.select(1).expect("held");
    assert_eq!(ws.page_name(), FIRST_PAGE);
    assert!(ws.shown(1));
    assert_eq!(ws.focus, Some(1));
}

/// **An application opened on an empty dock takes its one page**, named
/// after it, and leaves no empty page beside it.
#[test]
fn an_application_on_an_empty_dock_takes_its_page() {
    let mut ws = Dock::new((600, 400), metrics(4.0));
    assert!(ws.add_on(7, Some("Multitrack")));
    assert_eq!(ws.page_names(), ["Multitrack"]);
    assert_eq!(ws.page_strip().h, 0.0);
}

/// **The state says the scale its device pixels are at**, so an owner reads
/// the window's size in logical pixels -- what it opens at next time.
#[test]
fn the_state_says_its_scale() {
    let mut m = metrics(4.0);
    m.ui_scale = 2.0;
    let d = Dock::new((1200, 800), m);
    let state = d.state();
    assert_eq!(state["size"], json!([1200, 800]));
    assert_eq!(state["scale"], json!(2.0));
}

/// **The pages round-trip through their JSON**, and a pane no page names
/// after a restore goes on the page shown.
#[test]
fn the_pages_round_trip() {
    let mut ws = dock((600, 400), 4.0, &[1, 2, 3]);
    ws.show_page("Mix");
    ws.place(3).expect("placed");
    let state = ws.state();
    let saved = json!({"pages": state["pages"], "page": state["page"]});
    let mut other = dock((600, 400), 4.0, &[1, 2, 3]);
    other.restore(&saved).expect("restores");
    let again = other.state();
    assert_eq!(again["pages"], state["pages"]);
    assert_eq!(again["page"], json!("Mix"));
    other
        .restore(&json!({"pages": [{"name": "A", "layout": {"tabs": [1]}}]}))
        .expect("restores");
    assert_eq!(other.page_names(), ["A"]);
    assert_eq!(other.tree().panes(), [1, 2, 3], "the panes no page named");
    let call = Call::read(r#"{"verb": "page", "name": "B"}"#).expect("reads");
    let state = other.apply(&call).expect("shows");
    assert_eq!(state["page"], json!("B"));
    assert_eq!(state["page_tabs"].as_array().map(Vec::len), Some(2));
}

/// **The divider lit while it is dragged is where it is now**, not where
/// the press found it -- the line used to stay behind, drawn at the press.
#[test]
fn the_dragged_divider_is_lit_where_it_is() {
    let mut ws = dock((404, 200), 4.0, &[1, 2]);
    let s = f64::from(strip(&ws));
    ws.moved(202.0, s + 50.0);
    ws.pressed();
    ws.moved(252.0, s + 50.0);
    let lit = ws.lit_divider().expect("lit").rect;
    assert_eq!(lit, ws.dividers()[0].rect);
    assert_eq!(lit.x, 250.0, "it followed the hand");
    ws.released();
}

/// **A divider asks for a resize cursor**: under the pointer and while it
/// is dragged, sideways for one standing upright and up and down for one
/// lying across; off it the pointer is the arrow again.
#[test]
fn a_divider_asks_for_a_resize_cursor() {
    let mut ws = dock((400, 300), 4.0, &[1, 2]);
    let gap = ws.dividers()[0].rect;
    assert_eq!(ws.resize_cursor(), None);
    ws.moved(f64::from(gap.x + 1.0), 150.0);
    assert_eq!(ws.resize_cursor(), Some(true), "an upright divider");
    ws.pressed();
    ws.moved(f64::from(gap.x - 40.0), 150.0);
    assert_eq!(
        ws.resize_cursor(),
        Some(true),
        "while dragged, off its old place"
    );
    ws.released();
    ws.moved(50.0, 150.0);
    assert_eq!(ws.resize_cursor(), None);
    ws.land(
        2,
        Landing::Split {
            of: 1,
            side: Side::Bottom,
        },
    )
    .expect("splits");
    let across = ws
        .dividers()
        .iter()
        .find(|d| !d.row)
        .expect("one across")
        .rect;
    ws.moved(f64::from(across.x + 5.0), f64::from(across.y + 1.0));
    assert_eq!(ws.resize_cursor(), Some(false), "a divider lying across");
}

/// **The dock's pointer is its chrome's over a divider, and the pane's
/// everywhere in a pane**: what that pane's gestures say a press would do.
#[test]
fn the_pointer_is_the_dividers_or_the_panes() {
    use crate::host::pointer::Pointer;
    let mut ws = dock((400, 300), 4.0, &[1, 2]);
    let gap = ws.dividers()[0].rect;
    let pane = |id: i32| {
        if id == 1 {
            Pointer::Text
        } else {
            Pointer::Grab
        }
    };
    ws.moved(50.0, 150.0);
    assert_eq!(ws.pointer_shape(pane), pane(ws.pointer().unwrap()));
    ws.moved(f64::from(gap.x + 1.0), 150.0);
    assert_eq!(ws.pointer_shape(pane), Pointer::ColResize);
    ws.moved(350.0, 150.0);
    assert_eq!(ws.pointer_shape(pane), pane(ws.pointer().unwrap()));
    assert_ne!(
        ws.pointer_shape(pane),
        ws.pointer_shape(|_| Pointer::Default),
        "the pane's own answer"
    );
}

/// **An empty dock has no panel**: nothing measured, nothing to draw or to
/// press -- a page's dock keeps its canvas after its last pane goes.
#[test]
fn an_empty_dock_has_no_panel() {
    let mut ws = dock((400, 300), 4.0, &[1]);
    ws.remove(1);
    assert!(ws.groups().is_empty());
    ws.picture(&Theme::default(), &[], None);
    ws.moved(10.0, 5.0);
    assert_eq!(ws.pressed(), None);
    assert_eq!(ws.state()["panes"], json!([]));
}

/// **A panel of one window shows its title, not a tab**, with a grip, a
/// menu button and a close mark -- unless that window is a document, which
/// is its tab as an editor's single file is; a panel of several shows a tab
/// each, with a close mark each, and no close mark of its own.
#[test]
fn a_panel_shows_tabs_for_several_windows_or_a_document() {
    let mut ws = dock((600, 300), 4.0, &[1, 2]);
    let kinds = |ws: &Dock, g: usize| -> Vec<BarPart> {
        ws.bar_parts(&ws.groups()[g].clone())
            .into_iter()
            .map(|(p, _)| p)
            .collect()
    };
    assert_eq!(
        kinds(&ws, 0),
        [BarPart::Grip, BarPart::Title, BarPart::Menu, BarPart::Close]
    );
    ws.set_tab(1, true);
    assert_eq!(
        kinds(&ws, 0),
        [
            BarPart::Grip,
            BarPart::TabClose(0),
            BarPart::Tab(0),
            BarPart::Menu
        ],
        "a document is its tab"
    );
    ws.set_tab(1, false);
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    assert_eq!(
        kinds(&ws, 0),
        [
            BarPart::Grip,
            BarPart::TabClose(0),
            BarPart::Tab(0),
            BarPart::TabClose(1),
            BarPart::Tab(1),
            BarPart::Menu
        ]
    );
    // a tab's close mark and the panel's close the window, through the front
    let close = part(&ws, 0, BarPart::TabClose(0));
    ws.moved(f64::from(close.x + 2.0), f64::from(close.y + 2.0));
    ws.take_dirty();
    assert_eq!(ws.pressed(), None);
    ws.released();
    assert_eq!(ws.take_dirty().close, [1]);
    assert!(ws.holds(1), "the front closes it, not the dock");
}

/// **A panel's grip drags the whole panel**: every window of it lands where
/// it is let go, the one shown still shown.
#[test]
fn a_panels_grip_drags_all_its_windows() {
    let mut ws = dock((600, 300), 4.0, &[1, 2, 3]);
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    let grip = part(&ws, 0, BarPart::Grip);
    ws.moved(f64::from(grip.x + 2.0), f64::from(grip.y + 3.0));
    ws.pressed();
    let body = ws.rect(3).expect("placed");
    let (cx, cy) = (
        f64::from(body.x + body.w / 2),
        f64::from(body.y + body.h / 2),
    );
    ws.moved(cx - 10.0, cy);
    ws.moved(cx, cy);
    assert_eq!(
        ws.landing().map(|l| l.0),
        Some(Landing::Join { of: 3, at: None })
    );
    ws.released();
    assert_eq!(ws.tree().to_json(), json!({"tabs": [3, 1, 2], "active": 2}));
}

/// **A panel's menu** opens under its button and acts on its window: split
/// right, move to a new page, close -- and a press off it takes it down.
#[test]
fn a_panels_menu_moves_and_closes_its_window() {
    let mut ws = dock((800, 400), 4.0, &[1, 2]);
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    let pick = |ws: &mut Dock, label: &str| {
        let button = part(ws, 0, BarPart::Menu);
        ws.moved(f64::from(button.x + 2.0), f64::from(button.y + 2.0));
        ws.pressed();
        ws.released();
        answer_menu(ws, Vec::new());
        let placed = ws.menu_placed();
        let menu = ws.menu().expect("open").clone();
        let row = menu.stack.levels[0]
            .entries
            .iter()
            .position(|e| e.label == label)
            .expect("listed");
        let r = placed[0].rows[row];
        ws.moved(f64::from(r.x + 4.0), f64::from(r.y + r.h * 0.5));
        ws.pressed();
        ws.released();
        assert!(ws.menu().is_none(), "a pick takes the menu down");
    };
    pick(&mut ws, "Split Right");
    assert_eq!(ws.tree().panes(), [1, 2], "2 beside 1, its own panel");
    assert_eq!(ws.groups().len(), 2);
    // open, then press off it: down, and nothing else happens
    let button = part(&ws, 0, BarPart::Menu);
    ws.moved(f64::from(button.x + 2.0), f64::from(button.y + 2.0));
    ws.pressed();
    ws.released();
    answer_menu(&mut ws, Vec::new());
    assert!(ws.menu().is_some());
    ws.moved(5.0, 390.0 - f64::from(strip(&ws)));
    assert_eq!(ws.pressed(), None);
    assert!(ws.menu().is_none());
    // Escape takes it down too
    ws.open_pane_menu(1, super::bar::MenuAt::Point(10.0, 10.0), Vec::new());
    assert!(ws.escape());
    assert!(ws.menu().is_none());
    ws.take_dirty();
    ws.open_pane_menu(1, super::bar::MenuAt::Point(10.0, 10.0), Vec::new());
    ws.picked(super::bar::Target::Pane(1), "close");
    assert_eq!(ws.take_dirty().close, [1]);
    ws.picked(super::bar::Target::Pane(2), "page:new");
    assert_eq!(ws.page_names().len(), 2);
    assert_eq!(ws.tree().panes(), [2], "2 on the new page, shown");
}

/// **The menu is a batch over the bars'**: a batch draws its glyphs after all
/// of its shapes, so in one with the bars the title of the tab it was opened
/// on read through its first row.
#[test]
fn the_menu_is_drawn_in_a_batch_over_the_tabs() {
    let mut ws = dock((800, 400), 4.0, &[1, 2]);
    let theme = Theme::default();
    let bars = ws.picture(&theme, &[], None);
    assert!(!bars.chrome.is_empty() && bars.hand.is_empty());
    ws.open_pane_menu(1, super::bar::MenuAt::Point(10.0, 10.0), Vec::new());
    let open = ws.picture(&theme, &[], None);
    assert!(!open.hand.is_empty(), "the menu is over them");
    assert_eq!(
        open.chrome.flat_vertices().len(),
        bars.chrome.flat_vertices().len(),
        "and nothing of it among them"
    );
}

/// **A floating panel keeps its bar and asks its way back**: the window of
/// a pane taken out of the dock is its bar and its body, with no page strip
/// and no grip to drag, and its menu's first pick hands the pane back.
#[test]
fn a_floating_panel_has_a_bar_and_a_way_back() {
    let mut ws = Dock::floating((300, 200), metrics(4.0));
    ws.add(7);
    ws.take_dirty();
    let bar = ws.bar_height();
    let g = ws.groups()[0].clone();
    assert_eq!(g.body.y, bar, "the body under the bar");
    assert_eq!(g.body.h, 200 - bar, "no page strip under the body");
    let parts: Vec<BarPart> = ws.bar_parts(&g).into_iter().map(|(p, _)| p).collect();
    assert_eq!(parts, [BarPart::Title, BarPart::Menu, BarPart::Close]);
    // the title takes no panel in hand: a drag moves nothing
    let title = part(&ws, 0, BarPart::Title);
    ws.moved(f64::from(title.x + 4.0), f64::from(title.y + 4.0));
    ws.pressed();
    ws.moved(150.0, 150.0);
    assert!(ws.landing().is_none());
    ws.released();
    ws.take_dirty();
    let button = part(&ws, 0, BarPart::Menu);
    ws.moved(f64::from(button.x + 2.0), f64::from(button.y + 2.0));
    ws.pressed();
    ws.released();
    answer_menu(&mut ws, Vec::new());
    let menu = ws.menu().expect("open").clone();
    assert_eq!(menu.stack.levels[0].entries[0].label, "Back into the Dock");
    ws.close_menu();
    ws.picked(super::bar::Target::Pane(7), "dock");
    assert_eq!(ws.take_dirty().back, [7]);
}

/// **A tab alone in its group dragged onto its own group lands nowhere**:
/// the move would change nothing.
#[test]
fn a_lone_tab_over_its_own_group_lands_nowhere() {
    let mut ws = dock((400, 300), 4.0, &[1, 2]);
    let tab = handle(&ws, 0);
    ws.moved(f64::from(tab.x + tab.w * 0.5), f64::from(tab.y + 3.0));
    ws.pressed();
    let body = ws.rect(1).expect("placed");
    ws.moved(f64::from(body.x + 4), f64::from(body.y + body.h / 2));
    assert_eq!(ws.landing(), None);
    ws.released();
    assert_eq!(ws.tree().panes(), [1, 2]);
}

/// **The tree stays normal through the moves**: a split of one part is that
/// part, a split inside one of its axis joins it, the shares sum to one, a
/// pane alone cannot be split off its own group.
#[test]
fn the_tree_stays_normal_through_the_moves() {
    let mut t = Node::default();
    t.add(1);
    t.add(2);
    t.add(3);
    t.split(3, Side::Right, 1).expect("splits");
    assert_eq!(t.panes(), [1, 3, 2], "beside 1 in the same row");
    let shares = t.shares(&[]).expect("a row");
    assert_eq!(shares.len(), 3);
    assert!((shares[0] - 0.25).abs() < 1e-5 && (shares[1] - 0.25).abs() < 1e-5);
    t.split(2, Side::Top, 1).expect("splits");
    assert_eq!(
        t.to_json(),
        json!({"split": "row", "shares": [0.5, 0.5], "parts": [
            {"split": "col", "shares": [0.5, 0.5], "parts": [
                {"tabs": [2], "active": 2}, {"tabs": [1], "active": 1}]},
            {"tabs": [3], "active": 3}]})
    );
    assert!(t.split(3, Side::Left, 3).is_err(), "alone in its group");
    t.join(2, 1, None).expect("joins");
    t.join(3, 1, Some(0)).expect("joins");
    assert_eq!(t.to_json(), json!({"tabs": [3, 1, 2], "active": 3}));
    t.remove(3);
    t.remove(1);
    t.remove(2);
    assert_eq!(t, Node::default());
}

/// **A layout round-trips through its JSON**, and one read back over the
/// panes the dock holds drops what is not a pane and adds what it did not
/// name.
#[test]
fn a_layout_round_trips_and_is_read_over_the_panes_held() {
    let mut ws = dock((600, 400), 4.0, &[1, 2, 3]);
    ws.land(
        3,
        Landing::Split {
            of: 1,
            side: Side::Bottom,
        },
    )
    .expect("splits");
    ws.land(2, Landing::Join { of: 3, at: Some(0) })
        .expect("joins");
    let saved = ws.tree().to_json();
    let mut other = dock((600, 400), 4.0, &[1, 2, 3]);
    other.restore(&saved).expect("restores");
    assert_eq!(other.tree().to_json(), saved);
    assert_eq!(other.groups(), ws.groups(), "measured the same");
    let read = Node::from_json(
        &json!({"split": "row", "shares": [3, 1], "parts": [
            {"tabs": [1, 9, 1], "active": 9}, {"tabs": [3]}]}),
        &[1, 2, 3],
    )
    .expect("reads");
    // the shares read are kept; the pane added takes a column's share
    assert_eq!(read.panes(), [1, 3, 2]);
    let shares = read.shares(&[]).expect("a row");
    for (got, want) in shares.iter().zip([0.5, 1.0 / 6.0, 1.0 / 3.0]) {
        assert!((got - want).abs() < 1e-5, "{shares:?}");
    }
    assert_eq!(read.group(&[0]).map(|g| g.panes.clone()), Some(vec![1]));
    assert!(Node::from_json(&json!({"split": "diagonal"}), &[1]).is_err());
}

/// **The door reads its calls and answers the dock as it stands**: a move
/// it cannot make is refused as a command, a verb it does not know as a
/// value.
#[test]
fn the_door_reads_calls_and_answers_the_state() {
    let mut ws = dock((400, 300), 4.0, &[1, 2]);
    let call = Call::read(r#"{"verb": "join", "pane": 2, "of": 1}"#).expect("reads");
    let state = ws.apply(&call).expect("joins");
    assert_eq!(state["layout"], json!({"tabs": [1, 2], "active": 2}));
    assert_eq!(state["panes"][0]["shown"], json!(false));
    assert_eq!(state["panes"][1]["shown"], json!(true));
    assert!(
        state["panes"][0]["tab"].is_array(),
        "where to point at a tab"
    );
    let call =
        Call::read(r#"{"verb": "split", "pane": 2, "side": "left", "of": 1}"#).expect("reads");
    let state = ws.apply(&call).expect("splits");
    assert_eq!(state["dividers"].as_array().map(Vec::len), Some(1));
    let call = Call::read(r#"{"verb": "select", "pane": 9}"#).expect("reads");
    assert_eq!(ws.apply(&call).map_err(|e| e.0), Err("command".into()));
    assert_eq!(
        Call::read(r#"{"verb": "fold"}"#).map_err(|e| e.0),
        Err("value".into())
    );
    assert_eq!(
        Call::read(r#"{"verb": "pointer", "kind": "press", "x": 1, "y": 2.5}"#),
        Ok(Call::Pointer {
            kind: crate::host::protocol::PointerKind::Press,
            x: 1.0,
            y: 2.5,
            panel: None,
        })
    );
    assert_eq!(
        Call::read(r#"{"verb": "capture", "path": "p.png", "panel": 4}"#),
        Ok(Call::Capture {
            path: "p.png".into(),
            panel: Some(4),
        })
    );
}

/// **A window along an edge is no panel**: the bar spans the top, the footer
/// the bottom under the page strip, the panels take what is between, and
/// neither edge pane has a tab, a bar or a place on a page.
#[test]
fn edge_panes_span_the_dock_outside_the_panels() {
    let mut d = dock((400, 300), 1.0, &[1, 2]);
    assert!(d.add_edge(10, Edge::Top, 40));
    assert!(d.add_edge(11, Edge::Bottom, 20));
    let bar = d.rect(10).expect("placed");
    let foot = d.rect(11).expect("placed");
    assert_eq!((bar.x, bar.y, bar.w, bar.h), (0, 0, 400, 40));
    assert_eq!((foot.y, foot.h), (280, 20));
    let strip = d.page_strip();
    assert_eq!(
        strip.y + strip.h,
        279.0,
        "the page strip sits over the footer"
    );
    for g in d.groups() {
        assert!(
            g.strip.y >= 41.0,
            "a panel starts under the bar: {:?}",
            g.strip
        );
        assert!(g.body.y + g.body.h <= strip.y as u32);
        assert!(!g.panes.contains(&10) && !g.panes.contains(&11));
    }
    assert!(d.shown(10) && d.holds(11));
    assert_eq!(d.at(5.0, 5.0).map(|(id, _)| id), Some(10));
    // a press on the bar leaves the keyboard on the panel it was in
    let focus = d.focus();
    d.moved(5.0, 5.0);
    assert_eq!(d.pressed(), Some(10));
    d.released();
    assert_eq!(d.focus(), focus);
    assert!(d.remove(10));
    assert_eq!(d.groups()[0].strip.y, 0.0, "the panels take the bar's room");
}

/// **A pane's list floats over the dock**: it may go anywhere over it, the
/// pointer over it reaches the pane that opened it in that pane's pixels, it
/// takes the keys while it is open, and a press elsewhere takes it down.
#[test]
fn a_list_a_pane_opens_floats_over_the_dock() {
    let mut d = dock((400, 300), 1.0, &[1, 2]);
    d.add_edge(10, Edge::Top, 40);
    d.take_dirty();
    let area = d.popup_area(10).expect("placed");
    assert_eq!((area.x, area.y, area.w, area.h), (0.0, 0.0, 400.0, 300.0));
    let right = d.rect(2).expect("placed");
    let area = d.popup_area(2).expect("placed");
    assert_eq!((area.x, area.y), (-(right.x as f32), -(right.y as f32)));
    // the bar's list hangs below it, over pane 1
    let mut list = Mesh::new();
    list.rect(Rect::new(0.0, 40.0, 120.0, 100.0), [1.0, 1.0, 1.0, 1.0]);
    let layers = [list];
    let floats = [super::PaneFloat {
        pane: 10,
        layers: &layers,
        keys: true,
        dialog: false,
        views: None,
    }];
    let over = d.picture(&Theme::default(), &floats, None);
    assert!(!over.floats[0].is_empty());
    assert_eq!(d.at(50.0, 100.0), Some((10, (50.0, 100.0))));
    assert_eq!(d.focus(), Some(10), "the open list takes the keys");
    // a row of the list over pane 1's bar is the list's, not the bar's:
    // neither lit, nor pressed, nor a tab's tip
    let bar = d.groups()[0].strip;
    assert!(bar.y < 140.0, "pane 1's bar is under the list");
    let (x, y) = (50.0, f64::from(bar.y + bar.h * 0.5));
    assert!(d.bar_at(x, y).is_some());
    d.moved(x, y);
    assert_eq!(d.hot, None);
    assert_eq!(d.pressed(), Some(10));
    d.released();
    assert!(!d.context_pressed() && !d.middle_pressed());
    // a press on pane 2 goes to it, and takes the bar's list down
    d.moved(300.0, 200.0);
    assert_eq!(d.pressed(), Some(2));
    assert_eq!(d.take_dirty().dismiss, vec![10]);
    assert_eq!(d.focus(), Some(2));
}

/// **A pane that fills its panel's header is drawn under the bar**: its
/// rectangle is the whole panel, the bar keeps the grip at its start and
/// its buttons at its end and shows no title, and the middle between them
/// is the pane's -- told to it as its band, reached by the pointer in the
/// pane's own pixels -- while the grip stays the dock's.
#[test]
fn a_pane_with_a_header_fills_its_panels_bar() {
    let mut ws = dock((600, 300), 1.0, &[1]);
    let s = strip(&ws);
    ws.set_header(1, true);
    assert_eq!(
        ws.rect(1),
        Some(PaneRect {
            x: 0,
            y: 0,
            w: 600,
            h: 300
        }),
        "the whole panel"
    );
    let g = ws.groups()[0].clone();
    let kinds: Vec<BarPart> = ws.bar_parts(&g).into_iter().map(|(p, _)| p).collect();
    assert_eq!(kinds, [BarPart::Grip, BarPart::Menu, BarPart::Close]);
    let grip = part(&ws, 0, BarPart::Grip);
    let menu = part(&ws, 0, BarPart::Menu);
    let Some(Docked::Bar(band)) = ws.docked(1) else {
        panic!("in the bar");
    };
    assert_eq!(band.h, s as f32);
    assert_eq!(band.left, grip.x + grip.w);
    assert_eq!(band.right, 600.0 - menu.x);
    // the middle is the pane's, in its own pixels; the grip is the dock's
    let (x, y) = (f64::from(band.left + 10.0), 5.0);
    assert_eq!(ws.at(x, y), Some((1, (x, y))));
    assert_eq!(ws.at(f64::from(grip.x + 2.0), 5.0), None);
    ws.set_header(1, false);
    assert_eq!(ws.rect(1).map(|r| r.y), Some(s), "under the bar again");
    assert!(ws.docked(1).is_none());
}

/// **Tabs take the bar, and the pane's tools a row under it**: beside a tab,
/// its own or another window's, the pane is under the bar, and it fills the bar again once it is alone.
#[test]
fn a_pane_with_a_header_is_under_its_panels_tabs() {
    let mut ws = dock((600, 300), 1.0, &[1, 2]);
    let s = strip(&ws);
    ws.set_header(1, true);
    assert!(matches!(ws.docked(1), Some(Docked::Bar(_))));
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    ws.select(1).expect("a pane");
    let under =
        |ws: &Dock| ws.docked(1) == Some(Docked::UnderTabs) && ws.rect(1).map(|r| r.y) == Some(s);
    assert!(under(&ws));
    // behind the other tab it is where it was: a change of tab moves nothing
    ws.select(2).expect("a pane");
    assert!(under(&ws) && !ws.shown(1));
    ws.select(1).expect("a pane");
    // the tabs have the whole room of the bar
    let g = ws.groups()[0].clone();
    assert!(!matches!(
        ws.bar_of(&g).middle,
        crate::host::graphics::bar::Middle::Pane
    ));
    ws.remove(2);
    assert_eq!(ws.rect(1).map(|r| r.y), Some(0));
    assert!(matches!(ws.docked(1), Some(Docked::Bar(_))));
    // a document is its tab even alone, and becoming one moves the pane
    ws.take_dirty();
    ws.set_tab(1, true);
    assert!(under(&ws));
    assert!(ws.take_dirty().layout, "the pane is somewhere else");
    // a pane with no tools stays where it was
    ws.set_header(1, false);
    ws.take_dirty();
    ws.set_tab(1, false);
    assert!(!ws.take_dirty().layout);
}

/// **A panel's menu is about one window, and leads with what that window
/// does**: the one shown, by the button, and the one whose tab is pressed. A
/// pick of one shows that window and hands its verb over.
#[test]
fn a_panels_menu_leads_with_what_its_window_does() {
    let mut ws = dock((800, 400), 4.0, &[1, 2]);
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    ws.select(1).expect("a pane");
    let press = |ws: &mut Dock, r: Rect| ws.moved(f64::from(r.x + 3.0), f64::from(r.y + 3.0));
    let button = part(&ws, 0, BarPart::Menu);
    press(&mut ws, button);
    ws.pressed();
    ws.released();
    assert_eq!(ws.take_menu_asked().map(|(p, _)| p), Some(1));
    let tab = part(&ws, 0, BarPart::Tab(1));
    press(&mut ws, tab);
    assert!(ws.context_pressed());
    // a verb of the pane's by a name the dock has too is still the pane's
    answer_menu(&mut ws, vec![Entry::action("Close It", "close")]);
    let entries = &ws.menu().expect("open").stack.levels[0].entries;
    assert_eq!(entries[0].label, "Close It");
    assert_eq!(entries[1], Entry::separator());
    let verb = entries[0].verb.clone().expect("a verb");
    ws.take_dirty();
    ws.picked(super::bar::Target::Pane(2), &verb);
    let dirty = ws.take_dirty();
    assert_eq!(dirty.own, [(2, "close".to_string())]);
    assert!(dirty.close.is_empty());
    assert!(ws.shown(2), "its tab is the one shown");
}

/// **A pane its owner says may not be closed has no close mark**, on its
/// bar or its tab, and no Close in its panel's menu; Close the other tabs
/// leaves it open.
#[test]
fn a_pane_that_may_not_be_closed_has_no_close_mark() {
    let mut ws = dock((600, 300), 1.0, &[1, 2]);
    ws.set_closable(1, false);
    let kinds = |ws: &Dock, g: usize| -> Vec<BarPart> {
        ws.bar_parts(&ws.groups()[g].clone())
            .into_iter()
            .map(|(p, _)| p)
            .collect()
    };
    assert_eq!(
        kinds(&ws, 0),
        [BarPart::Grip, BarPart::Title, BarPart::Menu]
    );
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    assert!(
        !kinds(&ws, 0).contains(&BarPart::TabClose(0)),
        "no mark on its tab"
    );
    assert!(kinds(&ws, 0).contains(&BarPart::TabClose(1)));
    ws.open_pane_menu(1, bar::MenuAt::Point(10.0, 10.0), Vec::new());
    let labels: Vec<String> = ws.menu().unwrap().stack.levels[0]
        .entries
        .iter()
        .map(|e| e.label.clone())
        .collect();
    assert!(!labels.iter().any(|l| l == "Close"), "{labels:?}");
    ws.close_menu();
    ws.take_dirty();
    ws.picked(bar::Target::Pane(2), "close_others");
    assert!(ws.take_dirty().close.is_empty(), "the post window stays");
}

/// **A document's tab says what its window says**: a dot for changes not
/// kept in place of its close mark, the close mark again under the hand,
/// and its tip once the pointer has rested on it -- gone as it leaves.
#[test]
fn a_documents_tab_shows_its_changes_and_its_tip() {
    let mut ws = dock((600, 300), 1.0, &[1]);
    ws.describe(
        1,
        PaneLook {
            title: Some("a.py".into()),
            tab: true,
            closable: true,
            modified: true,
            tip: Some("/home/a.py".into()),
            ..Default::default()
        },
    );
    assert!(ws.is_modified(1));
    let tab = part(&ws, 0, BarPart::Tab(0));
    ws.moved(f64::from(tab.x + 4.0), f64::from(tab.y + 4.0));
    assert!(ws.waiting(), "a tip waits");
    assert!(!ws.elapsed(1000.0), "the clock starts");
    assert!(!ws.elapsed(1300.0));
    assert!(ws.elapsed(1700.0), "rested long enough");
    assert_eq!(ws.shown_tip(), Some((1, "/home/a.py".to_string())));
    assert!(!ws.waiting());
    ws.moved(300.0, 200.0);
    assert_eq!(ws.shown_tip(), None, "gone as the pointer leaves");
}

/// **The middle button on a tab closes its window**, and anywhere else is
/// a pane's.
#[test]
fn the_middle_button_closes_a_tab() {
    let mut ws = dock((600, 300), 1.0, &[1, 2]);
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    ws.take_dirty();
    let tab = part(&ws, 0, BarPart::Tab(1));
    ws.moved(f64::from(tab.x + 4.0), f64::from(tab.y + 4.0));
    assert!(ws.middle_pressed());
    assert_eq!(ws.take_dirty().close, [2]);
    ws.moved(300.0, 200.0);
    assert!(!ws.middle_pressed(), "over a pane");
}

/// The look of a pane whose panel may fold (`dock_fold`).
fn folding() -> PaneLook {
    PaneLook {
        closable: true,
        fold: true,
        ..PaneLook::default()
    }
}

/// **A panel folds only when its window says so** (`dock_fold`): without
/// it, a panel in a column has the bar it always had and refuses the verb.
#[test]
fn a_panel_folds_only_when_its_window_says_so() {
    let mut ws = dock((400, 300), 4.0, &[1, 2, 3]);
    ws.apply(&Call::Split {
        pane: 2,
        side: Side::Bottom,
        of: 1,
    })
    .unwrap();
    for g in ws.groups().to_vec() {
        assert!(
            !ws.bar_parts(&g).iter().any(|(p, _)| *p == BarPart::Fold),
            "no fold mark by default"
        );
    }
    assert!(ws.fold(1, true).is_err(), "nor the verb");
    assert!(ws.shown(1));
}

/// **A panel folds to its bar where it has someone to give its room to**:
/// in a column, the open part beside it takes what it gave up, its pane is
/// not shown and its edge is not dragged; a panel side by side with others,
/// or the last open part of its column, does not fold. The fold mark folds
/// and opens it, a tab pressed opens it, and the layout keeps it.
#[test]
fn a_panel_folds_to_its_bar_in_a_column() {
    let mut ws = dock((400, 300), 4.0, &[1, 2, 3]);
    for p in [1, 2, 3] {
        ws.describe(p, folding());
    }
    ws.apply(&Call::Split {
        pane: 2,
        side: Side::Bottom,
        of: 1,
    })
    .unwrap();
    let bar = ws.groups()[0].strip.h as u32;
    assert!(
        ws.groups()
            .iter()
            .all(|g| g.panes != [3] || !ws.bar_parts(g).iter().any(|(p, _)| *p == BarPart::Fold)),
        "a column side by side with others has no fold mark"
    );
    assert!(ws.fold(3, true).is_err(), "nothing to give its room to");
    let dividers = ws.dividers().len();
    ws.fold(1, true).unwrap();
    assert!(!ws.shown(1), "a folded panel's pane is not shown");
    let one = ws.groups().iter().find(|g| g.panes == [1]).unwrap().clone();
    assert!(one.folded);
    assert_eq!(one.strip.h as u32, bar, "it is its bar tall");
    let two = ws.rect(2).unwrap();
    assert_eq!(two.y, bar + 4 + bar, "the next starts under it");
    assert_eq!(two.y + two.h, 300, "and takes the rest of the column");
    assert_eq!(ws.dividers().len(), dividers - 1, "its edge is not dragged");
    assert!(ws.fold(2, true).is_err(), "the last open part stays open");
    let at = ws.groups().iter().position(|g| g.panes == [2]).unwrap();
    let quiet = part(&ws, at, BarPart::Fold);
    ws.moved(f64::from(quiet.x + 2.0), f64::from(quiet.y + 2.0));
    ws.pressed();
    ws.released();
    assert!(
        ws.shown(2),
        "its quiet mark keeps its place and folds nothing"
    );
    let layout = ws.state()["layout"].clone();
    assert!(layout.to_string().contains("\"folded\":true"));
    // the fold mark opens it again
    let at = ws.groups().iter().position(|g| g.panes == [1]).unwrap();
    let mark = part(&ws, at, BarPart::Fold);
    ws.moved(f64::from(mark.x + 2.0), f64::from(mark.y + 2.0));
    ws.pressed();
    ws.released();
    assert!(ws.shown(1), "the fold mark opens it");
    // and selecting its pane does too
    ws.fold(1, true).unwrap();
    ws.select(1).unwrap();
    assert!(ws.shown(1), "a pane shown opens its panel");
    // the layout read back keeps a fold
    ws.fold(1, true).unwrap();
    let saved = ws.state()["layout"].clone();
    let mut other = dock((400, 300), 4.0, &[1, 2, 3]);
    for p in [1, 2, 3] {
        other.describe(p, folding());
    }
    other.restore(&saved).unwrap();
    assert!(!other.shown(1), "the fold comes back with the layout");
    let mut plain = dock((400, 300), 4.0, &[1, 2, 3]);
    plain.restore(&saved).unwrap();
    assert!(plain.shown(1), "but only where the window still folds");
}

/// **The tour goes over every pane from the one on screen**: the panel with
/// the keyboard from its chosen tab on and round, the panels after it, then
/// the other pages.
#[test]
fn the_tour_starts_at_the_tab_on_screen_and_comes_round() {
    let mut ws = dock((900, 300), 3.0, &[1, 2, 3, 4]);
    ws.restore(&json!({"split": "row", "shares": [1, 1], "parts": [
        {"tabs": [1, 2, 3], "active": 1}, {"tabs": [4], "active": 4}]}))
        .unwrap();
    ws.select(2).unwrap();
    assert_eq!(ws.tour(), [2, 3, 1, 4]);
    ws.select(4).unwrap();
    assert_eq!(ws.tour(), [4, 2, 3, 1]);
    ws.add_on(5, Some("c"));
    assert_eq!(
        ws.tour(),
        [5, 1, 2, 3, 4],
        "then the next page, in its order"
    );
}

/// **An application's page tab says its file**: the file's name, its
/// unsaved mark, the nearest folder that tells two of one name apart, and
/// under a resting pointer the application and the whole path; a page with
/// no file yet keeps its name.
#[test]
fn an_applications_page_tab_says_its_file() {
    let mut ws = dock((900, 400), 4.0, &[1]);
    for (id, title, tip) in [
        (7, "piece.mei - Score", "/work/one/piece.mei"),
        (8, "*piece.mei - Score", "/work/two/piece.mei"),
        (9, "*Score", ""),
    ] {
        assert!(ws.add_on(id, Some("Score")));
        ws.describe(
            id,
            PaneLook {
                title: Some(title.into()),
                tip: Some(tip.into()),
                icon: Some("music".into()),
                ..Default::default()
            },
        );
    }
    assert_eq!(
        ws.page_labels(),
        [
            FIRST_PAGE,
            "piece.mei - one",
            "*piece.mei - two",
            "*Score 3"
        ]
    );
    assert_eq!(
        ws.page_names(),
        [FIRST_PAGE, "Score", "Score 2", "Score 3"],
        "the names a call addresses stay"
    );
    assert_eq!(ws.pages_json()[1]["label"], "piece.mei - one");
    // its tab leads with the application's icon, where the host carries it
    if let Some(icon) = clausters_gui_draw::font::outline::icon("music") {
        assert_eq!(ws.page_texts()[1], format!("{icon} piece.mei - one"));
    }
    // rested on, its tab says the application and the path
    let tab = ws.page_tab(1).expect("its tab");
    ws.moved(f64::from(tab.x + 6.0), f64::from(tab.y + 4.0));
    assert!(ws.waiting());
    ws.elapsed(1000.0);
    assert!(ws.elapsed(2000.0));
    assert_eq!(
        ws.shown_tip(),
        Some((7, "Score: /work/one/piece.mei".to_string()))
    );
    // one with no file shows no tip
    let tab = ws.page_tab(3).expect("its tab");
    ws.moved(f64::from(tab.x + 6.0), f64::from(tab.y + 4.0));
    assert!(!ws.waiting());
}

/// **A pane is told as its page or its tab comes to the front and goes from
/// it**, and as the keyboard comes to it from another, once each; one just
/// added did not come back.
#[test]
fn a_pane_that_comes_to_the_front_is_told_once() {
    let mut ws = dock((900, 400), 4.0, &[1, 2]);
    assert!(ws.add_on(7, Some("Audio")));
    assert_eq!(ws.fronted(), [], "nothing was told of before");
    assert!(ws.show_page(FIRST_PAGE));
    assert_eq!(ws.fronted(), [(7, false), (1, true), (2, true)]);
    assert_eq!(ws.fronted(), []);
    let was = ws.focus().expect("one has the keyboard");
    let other = 3 - was;
    let at = ws.rect(other).expect("shown");
    ws.moved(f64::from(at.x + 5), f64::from(at.y + 5));
    ws.pressed();
    ws.released();
    assert_eq!(ws.fronted(), [(other, true)], "the keyboard came to it");
    assert!(ws.show_page("Audio"));
    assert_eq!(ws.fronted(), [(1, false), (2, false), (7, true)]);
}

/// **A bar along an edge the pointer is over is told as it leaves**, the
/// page changed under it meanwhile by a button of its own.
#[test]
fn a_bar_is_left_after_its_button_changed_the_page() {
    let mut ws = dock((900, 400), 4.0, &[1]);
    ws.add_edge(10, Edge::Top, 40);
    assert!(ws.add_on(7, Some("Tracks")));
    assert!(ws.show_page(FIRST_PAGE));
    ws.moved(20.0, 10.0);
    assert_eq!(ws.pressed(), Some(10));
    assert!(ws.show_page("Tracks"));
    assert_eq!(ws.released(), Some(10), "its button is let go of");
    let left = ws.moved(200.0, 200.0).left;
    assert_eq!(left, Some(10));
}

/// **A carry over a panel's tabs is over the gap where a tab would open**:
/// before the first tab whose middle is past it, or after the last, with
/// the pane the panel shows; over a pane's body it is over the pane. The
/// gap marked is drawn across the strip at that edge, and taken away.
#[test]
fn a_carry_over_the_tabs_is_over_a_gap() {
    let mut ws = dock((400, 200), 4.0, &[1, 2]);
    ws.land(2, Landing::Join { of: 1, at: None })
        .expect("joins");
    let (a, b) = (part(&ws, 0, BarPart::Tab(0)), part(&ws, 0, BarPart::Tab(1)));
    let y = f64::from(a.y + a.h * 0.5);
    let x = |r: Rect, f: f32| f64::from(r.x + r.w * f);
    assert_eq!(ws.tab_gap(x(a, 0.2), y), Some((2, 0)));
    assert_eq!(ws.tab_gap(x(a, 0.8), y), Some((2, 1)));
    assert_eq!(ws.tab_gap(x(b, 0.8), y), Some((2, 2)));
    let (def, _, tab) = ws.carried_at(x(b, 0.8), y).expect("over the tabs");
    assert_eq!((def, tab), (2, Some(2)));
    let body = ws.rect(2).unwrap();
    let inside = (f64::from(body.x + 10), f64::from(body.y + 10));
    assert_eq!(
        ws.carried_at(inside.0, inside.1).map(|c| (c.0, c.2)),
        Some((2, None))
    );
    assert_eq!(ws.tab_gap(inside.0, inside.1), None);
    ws.take_dirty();
    assert!(ws.set_carry_gap(Some((2, 1))));
    assert!(ws.take_dirty().chrome);
    let mark = ws.carry_gap_rect().expect("marked");
    assert!(
        (mark.x + mark.w * 0.5 - b.x).abs() < 0.01,
        "at the second tab's edge"
    );
    assert!(!ws.set_carry_gap(Some((2, 1))), "nothing changes twice");
    assert!(ws.set_carry_gap(None) && ws.carry_gap_rect().is_none());
}

/// **A panel opens where `panel_home` says**: among the tabs of that pane's
/// group, shown and with the keyboard, rather than as a column of its own;
/// `null` puts the default back, and the home going does too.
#[test]
fn a_panel_opens_as_a_tab_of_its_home() {
    let mut ws = dock((600, 400), 4.0, &[1, 2]);
    let call = |v: serde_json::Value| Call::read(&v.to_string()).unwrap();
    ws.apply(&call(serde_json::json!({"verb": "panel_home", "of": 2})))
        .unwrap();
    ws.add(3);
    let groups = ws.groups().to_vec();
    assert_eq!(groups.len(), 2, "no column was added");
    let home = groups.iter().find(|g| g.panes.contains(&2)).unwrap();
    assert_eq!(home.panes, [2, 3], "the panel is a tab of its home's group");
    assert!(ws.shown(3) && !ws.shown(2), "and is the one shown");
    ws.apply(&call(serde_json::json!({"verb": "panel_home", "of": null})))
        .unwrap();
    ws.add(4);
    assert_eq!(ws.groups().len(), 3, "with none, a column of its own");
    ws.apply(&call(serde_json::json!({"verb": "panel_home", "of": 1})))
        .unwrap();
    ws.remove(1);
    ws.add(5);
    assert_eq!(ws.groups().len(), 3, "its home gone, a column again");
}

/// **A panel whose window says `dock_stay` stays in its dock**: its menu
/// offers no other page and no window of its own, and no move to a page
/// takes it there.
#[test]
fn a_panel_that_stays_is_moved_to_no_page_or_window() {
    let mut ws = dock((600, 400), 4.0, &[1, 2]);
    ws.leaves = Leaves::Windows;
    ws.describe(
        2,
        PaneLook {
            stay: true,
            ..PaneLook::default()
        },
    );
    let labels = |ws: &Dock, pane: i32| {
        ws.pane_menu(pane, Vec::new())
            .unwrap()
            .iter()
            .map(|e| format!("{e:?}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert!(labels(&ws, 1).contains("Move to Its Own Window"));
    let stays = labels(&ws, 2);
    assert!(!stays.contains("Move to Its Own Window") && !stays.contains("Move to Page"));
    let page = ws.page;
    ws.move_to_page(2, ws.page_names().len());
    assert_eq!(ws.page, page, "no new page for it");
    assert!(ws.shown(2), "and it is where it was");
}

/// **A pane taken out onto a page of its own** (a page's dock, where there
/// is no window of its own to take it): a page named after its title,
/// shown; back, a column of the page it can go to and its page gone; and
/// closed while out, its page goes with it.
#[test]
fn a_pane_taken_out_has_a_page_of_its_own_and_comes_back() {
    let mut ws = dock((600, 400), 4.0, &[1, 2]);
    ws.set_title(2, "plot".into());
    assert_eq!(ws.own_page(2).unwrap(), "plot");
    assert_eq!(ws.page_name(), "plot", "its page is shown");
    assert_eq!(ws.page_names().len(), 2);
    assert!(ws.shown(2));
    ws.leave_own_page(2).unwrap();
    assert_eq!(ws.page_names().len(), 1, "its page went with it");
    assert!(ws.shown(2) && ws.shown(1), "back beside the others");
    ws.own_page(2).unwrap();
    ws.remove(2);
    assert_eq!(
        ws.page_names().len(),
        1,
        "closed while out, its page goes too"
    );
    ws.describe(
        1,
        PaneLook {
            stay: true,
            ..PaneLook::default()
        },
    );
    assert!(
        ws.own_page(1).is_err(),
        "a panel that stays is not taken out"
    );
}

/// **An open panel is never under its bar and as much again**, however small
/// the share it was given and whatever stands beside it; and where there is
/// room for every share, the shares are what they were.
#[test]
fn an_open_panel_keeps_a_least_height() {
    let bar = 30;
    let open = |id| {
        Node::Tabs(Group {
            panes: vec![id],
            ..Group::default()
        })
    };
    let heights = |h: u32, shares: [f32; 3]| {
        let parts = shares.into_iter().zip(1..).map(|(s, id)| (s, open(id)));
        let tree = Node::Split {
            row: false,
            parts: parts.collect(),
        };
        let area = PaneRect {
            x: 0,
            y: 0,
            w: 200,
            h,
        };
        let (mut groups, mut dividers) = (Vec::new(), Vec::new());
        measure(
            &tree,
            area,
            1,
            &|_| bar,
            &mut Vec::new(),
            &mut groups,
            &mut dividers,
        );
        groups.iter().map(|g| g.whole.h).collect::<Vec<_>>()
    };
    assert_eq!(heights(602, [0.5, 0.25, 0.25]), [300, 150, 150]);
    assert_eq!(heights(602, [0.5, 0.48, 0.02]), [276, 264, 60]);
    // short of room for every least, what there is is shared evenly
    assert_eq!(heights(92, [0.9, 0.05, 0.05]), [30, 30, 30]);
}

/// A panel beside the work, `length` long across its side.
fn beside(key: i32, side: super::Side, shown: bool) -> super::within::Leaf {
    super::within::Leaf {
        key,
        name: Some(format!("p{key}")),
        look: PaneLook {
            fold: true,
            ..PaneLook::default()
        },
        shown,
        kind: super::within::Kind::Beside,
        side,
        length: Some(crate::host::widget::Length::Px(200.0)),
        content: None,
        fills: false,
        folded: false,
    }
}

/// A dock of the work `1` and `panels`, in a window of 1200 by 800.
fn beside_work(panels: Vec<super::within::Leaf>) -> Dock {
    let mut d = Dock::within(metrics(1.0));
    let mut all = vec![beside(1, Side::Left, true)];
    all.extend(panels);
    d.seed(all);
    let area = PaneRect {
        x: 0,
        y: 0,
        w: 1200,
        h: 800,
    };
    d.fit(area, metrics(1.0));
    d
}

/// How long panel `key` is each way, its bar with it, and whether it is folded.
fn stands(d: &Dock, key: i32) -> (u32, u32, bool) {
    let path = d.group_path(key).expect("shown");
    let g = d.groups().iter().find(|g| g.path == path).unwrap();
    (g.whole.w, g.whole.h, g.folded)
}

/// **Two panels shown in turn beside a third keep its place and their
/// lengths**, as often as they change, whether the window is corrected or
/// composed again: the third folded stays folded, and it is no longer than
/// it was.
#[test]
fn two_panels_shown_in_turn_leave_a_third_as_it_was() {
    let (gain, processes, history) = (2, 3, 4);
    let side = Side::Right;
    for folded in [false, true] {
        for composed in [false, true] {
            let mut d = beside_work(vec![
                beside(gain, side, true),
                beside(processes, side, false),
                beside(history, side, true),
            ]);
            if folded {
                let path = d.group_path(history).unwrap();
                assert!(d.fold_at(&path, true));
                d.arrange();
            }
            let turn = |d: &mut Dock, on: i32| {
                let shown = |key| key == history || key == on;
                if composed {
                    let mut again = Dock::within(metrics(1.0));
                    let mut all = vec![beside(1, Side::Left, true)];
                    all.extend([gain, processes, history].map(|k| beside(k, side, shown(k))));
                    again.seed(all);
                    again.carry(d);
                    *d = again;
                } else {
                    d.sync(&[gain, processes, history].map(|k| (k, shown(k), None)));
                }
                d.fit(
                    PaneRect {
                        x: 0,
                        y: 0,
                        w: 1200,
                        h: 800,
                    },
                    metrics(1.0),
                );
            };
            turn(&mut d, processes);
            turn(&mut d, gain);
            let was = [gain, history].map(|k| stands(&d, k));
            assert_eq!(was[1].2, folded, "{was:?}");
            for _ in 0..10 {
                turn(&mut d, processes);
                assert_eq!(stands(&d, history).2, folded);
                turn(&mut d, gain);
            }
            let now = [gain, history].map(|k| stands(&d, k));
            for (was, now) in was.iter().zip(&now) {
                assert!(
                    was.1.abs_diff(now.1) <= 2 && was.0.abs_diff(now.0) <= 2,
                    "folded {folded}, composed {composed}: {was:?} -> {now:?}"
                );
            }
        }
    }
}

/// **The panels of a column stand in one order**, whichever are hidden, in
/// whatever order they are hidden and shown again, and the column is as wide
/// as it was.
#[test]
fn a_column_keeps_its_order_whatever_is_hidden_and_shown() {
    let column = [2, 3, 4];
    let orders = [
        [2, 3, 4],
        [2, 4, 3],
        [3, 2, 4],
        [3, 4, 2],
        [4, 2, 3],
        [4, 3, 2],
    ];
    let fit = |d: &mut Dock| {
        let area = PaneRect {
            x: 0,
            y: 0,
            w: 1200,
            h: 800,
        };
        d.fit(area, metrics(1.0));
    };
    let placed = |d: &Dock| -> Vec<i32> {
        let panes = d.tree.panes().into_iter();
        panes.filter(|p| *p != 1).collect()
    };
    for hidden in orders {
        for shown in orders {
            for count in 1..=3 {
                let mut d = beside_work(column.map(|k| beside(k, Side::Right, true)).to_vec());
                let wide = stands(&d, 2).0;
                let away = &hidden[..count];
                for &key in away {
                    assert!(d.hide_leaf(key));
                    fit(&mut d);
                }
                for key in shown.into_iter().filter(|k| away.contains(k)) {
                    assert!(d.show_leaf(key));
                    fit(&mut d);
                    let here = column.into_iter().filter(|&k| !d.is_hidden(k));
                    assert_eq!(
                        placed(&d),
                        here.collect::<Vec<_>>(),
                        "{away:?} hidden, {shown:?} shown"
                    );
                    assert!(
                        stands(&d, key).0.abs_diff(wide) <= 2,
                        "{away:?} hidden, {shown:?} shown"
                    );
                }
            }
        }
    }
}

/// **A panel shown the first time takes its length from the work**, and the
/// one across it stays as long as it was; and one folded while a third is
/// first shown takes its old room when it is opened.
#[test]
fn a_panel_first_shown_takes_no_room_from_the_others() {
    let mut d = beside_work(vec![
        beside(2, Side::Left, false),
        beside(3, Side::Right, true),
    ]);
    let was = stands(&d, 3);
    let show = |d: &mut Dock, key: i32| {
        d.show_leaf(key);
        d.fit(
            PaneRect {
                x: 0,
                y: 0,
                w: 1200,
                h: 800,
            },
            metrics(1.0),
        );
    };
    show(&mut d, 2);
    assert!(stands(&d, 3).0.abs_diff(was.0) <= 2, "{:?}", stands(&d, 3));
    assert!(stands(&d, 2).0.abs_diff(200) <= 2, "{:?}", stands(&d, 2));

    let side = Side::Right;
    let mut d = beside_work(vec![
        beside(2, side, true),
        beside(3, side, false),
        beside(4, side, true),
    ]);
    let path = d.group_path(4).unwrap();
    assert!(d.fold_at(&path, true));
    d.arrange();
    show(&mut d, 3);
    let path = d.group_path(4).unwrap();
    assert!(d.fold_at(&path, false));
    d.arrange();
    assert!(stands(&d, 4).1 > 150, "{:?}", stands(&d, 4));
}

/// **The panels of a column are as long as each other**, however many are put
/// in it: one opened among folded ones shares the room with the one open.
#[test]
fn the_panels_of_a_column_share_it_alike() {
    let folded = |key| super::within::Leaf {
        folded: key != 2,
        ..beside(key, Side::Left, true)
    };
    let mut d = beside_work((2..=9).map(folded).collect());
    assert!(stands(&d, 9).2 && !stands(&d, 2).2);
    let path = d.group_path(9).unwrap();
    assert!(d.fold_at(&path, false));
    d.arrange();
    let (first, last) = (stands(&d, 2).1, stands(&d, 9).1);
    assert!(first.abs_diff(last) <= 2 && last > 200, "{first} {last}");
}

/// **A panel keeps the length a hand gave it while another comes and goes**:
/// the room a panel leaves goes to the work, and it takes it back from
/// there, whatever panel stands between the two; in a column with no work in
/// it the others share the room and give it back.
#[test]
fn a_panel_keeps_its_length_as_another_is_hidden_and_shown() {
    use super::within::{Kind, Leaf};
    let leaf = |key, side| Leaf {
        key,
        name: None,
        look: PaneLook::default(),
        shown: true,
        kind: Kind::Beside,
        side,
        length: Some(crate::host::widget::Length::Px(200.0)),
        content: None,
        fills: false,
        folded: false,
    };
    let mut d = Dock::within(metrics(2.0));
    let (work, files, one, two, low) = (1, 2, 3, 4, 5);
    d.seed(vec![
        leaf(work, Side::Left),
        leaf(files, Side::Left),
        leaf(one, Side::Right),
        leaf(two, Side::Right),
        leaf(low, Side::Bottom),
    ]);
    let area = PaneRect {
        x: 0,
        y: 0,
        w: 1200,
        h: 800,
    };
    d.fit(area, metrics(2.0));
    // a hand makes the files' panel longer
    let divider = d.dividers.iter().find(|p| p.row).expect("one").clone();
    d.tree.set_shares(&divider.split, &{
        let mut shares = d.tree.shares(&divider.split).unwrap();
        shares[0] += 0.05;
        shares[1] -= 0.05;
        shares
    });
    d.arrange();
    let size = |d: &Dock, pane: i32| {
        let path = d.group_path(pane).expect("shown");
        let g = d.groups().iter().find(|g| g.path == path).unwrap();
        (g.whole.w, g.whole.h)
    };
    let near = |a: (u32, u32), b: (u32, u32)| a.0.abs_diff(b.0) <= 2 && a.1.abs_diff(b.1) <= 2;
    let all = [work, files, one, two, low];
    let was = all.map(|p| size(&d, p));
    for hidden in [one, two, low, files] {
        for _ in 0..4 {
            assert!(d.hide_leaf(hidden));
            // the work's column takes the room, and no other panel's
            for (&p, was) in all.iter().zip(was) {
                if ![hidden, work, low].contains(&p) {
                    let now = size(&d, p).0;
                    assert!(now.abs_diff(was.0) <= 2, "{p} without {hidden}");
                }
            }
            assert!(d.show_leaf(hidden));
        }
        for (&p, was) in all.iter().zip(was) {
            let now = size(&d, p);
            assert!(near(now, was), "{p} after {hidden}: {was:?} -> {now:?}");
        }
    }
}
