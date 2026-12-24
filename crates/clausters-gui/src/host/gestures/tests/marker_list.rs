//! **A ruler's markers as a list**: the rows are the ruler's markers, and
//! what a hand does to them is done to the ruler and told by it.

use super::*;
use crate::host::world::HeadClocks;

/// What [`window`] is defined as.
const WINDOW: &str = r##"{"type":"window","margin":0,"layout":"col","children":[
            {"id":60,"type":"field","link":9,"sample_rate":48000,"ruler":"time",
             "h":40,"markers":[480000,"verse","", 48000,"intro","#ff0000",
                        9600000,"","", 960000,"solo",""]},
            {"id":70,"type":"signal","link":9,"sample_rate":48000,"data":[0,0],
             "h":40},
            {"id":80,"type":"table","ruler":60,"shows":"markers"}]}"##;

/// A ruler of 48 kHz with four markers over four hundred seconds, and 80 the
/// list of them.
fn window() -> Host {
    let mut host = host_from(WINDOW);
    host.set_timeline_total(70, 19_200_000);
    host.stand_times(1, &HeadClocks::default());
    host
}

fn ctx() -> GestureCtx {
    GestureCtx::new(1, 400, 400)
}

/// Each row as it reads: its number, its name and its time.
fn rows(host: &mut Host) -> Vec<String> {
    host.stand_times(1, &HeadClocks::default());
    let info = element(host).info();
    let rows = info.iter().find(|(k, _)| k == "rows").expect("rows");
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(rows.1.as_str().expect("text")).expect("rows");
    let row = |r: &serde_json::Value| {
        let cells = r["cells"].as_array().expect("cells");
        let cells: Vec<&str> = cells.iter().filter_map(|c| c.as_str()).collect();
        cells.join("|")
    };
    rows.iter().map(row).collect()
}

fn chosen(host: &Host) -> String {
    let info = element(host).info();
    let chosen = info.iter().find(|(k, _)| k == "selected").expect("chosen");
    chosen.1.to_string()
}

fn element(host: &Host) -> &dyn crate::host::widget::Element {
    let kind = host.widget_kind(1, 80).expect("the list");
    kind.as_element().expect("an element")
}

/// Where row `row` is pressed: on its tag, its name or its time.
fn at(host: &Host, row: usize, column: usize) -> (f64, f64) {
    let r = placed_rect(host, &ctx(), 80);
    let m = clausters_gui_draw::metrics::Metrics::default();
    let line = crate::host::graphics::table::row_h(m.text_scale, &m);
    let x = match column {
        0 => r.x + m.pad + 6.0,
        1 => r.x + r.w * 0.4,
        _ => r.x + r.w - m.pad - 12.0,
    };
    let y = r.y + m.pad + line * (row as f32 + 1.5);
    (f64::from(x), f64::from(y))
}

/// Row `row` pressed and let go in `column`, `n` times over.
fn click(
    host: &mut Host,
    row: usize,
    column: usize,
    n: usize,
    ctx: &GestureCtx,
) -> Vec<GestureEffect> {
    let mut g = Gestures::default();
    let (x, y) = at(host, row, column);
    let mut out = Vec::new();
    for k in 0..n {
        let mut at = self::ctx();
        (at.ctrl, at.shift) = (ctx.ctrl, ctx.shift);
        at.now_ms = 10_000.0 + 50.0 * k as f64;
        out.extend(g.press(host, &at, x, y));
        out.extend(g.release(host, &at, x, y));
    }
    out
}

fn type_over(host: &mut Host, text: &str) -> Vec<GestureEffect> {
    let g = Gestures::default();
    let mut out = Vec::new();
    for c in text.chars() {
        out.extend(key(&g, host, &ctx(), Key::Char(c)).expect("the field's"));
    }
    out.extend(key(&g, host, &ctx(), Key::Enter).expect("the field's"));
    out
}

const LISTED: [&str; 4] = [
    "1|intro|0:01.000",
    "2|verse|0:10.000",
    "3|solo|0:20.000",
    "4||3:20.000",
];

/// **A row for each marker, in their order on the axis**, its time as the
/// ruler writes one; and what is done on the ruler is in the list.
#[test]
fn the_rows_are_the_rulers_markers() {
    let mut host = window();
    assert_eq!(rows(&mut host), LISTED);
    set_prop(&mut host, 60, "ruler", "samples");
    assert_eq!(rows(&mut host)[0], "1|intro|48000");
    set_prop(&mut host, 60, "markers", r#"[96000,"b",""]"#);
    assert_eq!(rows(&mut host), ["1|b|96000"]);
    assert!(!host.stand_times(1, &HeadClocks::default()), "and settled");
}

/// **A click puts the cursor there and shows it**, told by the ruler; with
/// Ctrl it only chooses.
#[test]
fn a_click_puts_the_cursor_at_the_marker() {
    let mut host = window();
    host.set_timeline_view(60, Some(0.0), Some(96_000.0));
    let out = click(&mut host, 3, 1, 1, &ctx());
    let told = emitted(&out, 60);
    assert_eq!(
        told[0],
        [OscType::String("locate".into()), OscType::Long(9_600_000)]
    );
    let own = emitted(&out, 80);
    assert!(
        own.len() <= 1,
        "the focus, and nothing of the markers: {own:?}"
    );
    let view = host.timeline_nav(60).expect("an axis").0;
    assert!((view.start..view.start + view.len).contains(&9_600_000.0));
    assert_eq!(view.len, 96_000.0, "at the zoom it had");
    let mut ctrl = ctx();
    ctrl.ctrl = true;
    assert!(emitted(&click(&mut host, 0, 1, 1, &ctrl), 60).is_empty());
    assert_eq!(chosen(&host), "[0,3]");
}

/// **A name and a time are typed over the row**, and the marker stays the one
/// chosen where its time takes it; what is no time is refused there.
#[test]
fn a_name_and_a_time_are_typed_in_the_row() {
    let mut host = window();
    click(&mut host, 1, 1, 2, &ctx());
    let out = type_over(&mut host, "bridge");
    assert!(has_emit_tag(&out, 60, "markers"));
    assert_eq!(rows(&mut host)[1], "2|bridge|0:10.000");
    click(&mut host, 1, 2, 2, &ctx());
    type_over(&mut host, "30");
    assert_eq!(
        rows(&mut host)[1..3],
        ["2|solo|0:20.000", "3|bridge|0:30.000"]
    );
    assert_eq!(chosen(&host), "[2]");
    click(&mut host, 0, 2, 2, &ctx());
    let out = type_over(&mut host, "soon");
    assert!(has_emit_tag(&out, 80, "refused"), "{out:?}");
    assert!(!has_emit_tag(&out, 60, "markers"));
    key(&Gestures::default(), &mut host, &ctx(), Key::Escape);
    assert_eq!(rows(&mut host)[0], LISTED[0]);
}

/// **A window defined again leaves the list as a hand has it**: a panel shown
/// beside it, or a view changed, lets go of no marker chosen.
#[test]
fn a_window_drawn_again_keeps_the_markers_chosen() {
    let mut host = window();
    let mut ctrl = ctx();
    ctrl.ctrl = true;
    click(&mut host, 1, 1, 1, &ctx());
    click(&mut host, 3, 1, 1, &ctrl);
    assert_eq!(chosen(&host), "[1,3]");
    define_as(&mut host, 1, WINDOW);
    assert_eq!(rows(&mut host), LISTED);
    assert_eq!(chosen(&host), "[1,3]");
}

/// **A time before the axis' start is no time of it**, refused where it is
/// typed as any other text that is none, and the marker stays.
#[test]
fn a_time_before_the_start_is_refused_in_the_row() {
    let mut host = window();
    click(&mut host, 1, 2, 2, &ctx());
    let out = type_over(&mut host, "-5");
    assert!(has_emit_tag(&out, 80, "refused"), "{out:?}");
    assert!(!has_emit_tag(&out, 60, "markers"));
    key(&Gestures::default(), &mut host, &ctx(), Key::Escape);
    assert_eq!(rows(&mut host), LISTED);
}

/// **A press on another row gives what is typed and goes on**: that marker is
/// chosen and the cursor put at it. A time that puts its marker in another
/// row moves what the press was on, and is only given.
#[test]
fn a_press_on_another_row_gives_the_name_and_goes_on() {
    let mut host = window();
    let typed = |host: &mut Host, text: &str| {
        let g = Gestures::default();
        for c in text.chars() {
            key(&g, host, &ctx(), Key::Char(c)).expect("the field's");
        }
    };
    click(&mut host, 1, 1, 2, &ctx());
    typed(&mut host, "bridge");
    let out = click(&mut host, 2, 1, 1, &ctx());
    assert_eq!(rows(&mut host)[1], "2|bridge|0:10.000");
    assert_eq!(chosen(&host), "[2]");
    assert!(has_emit_tag(&out, 60, "locate"), "{out:?}");

    click(&mut host, 1, 2, 2, &ctx());
    typed(&mut host, "30");
    let out = click(&mut host, 2, 1, 1, &ctx());
    assert_eq!(rows(&mut host)[2], "3|bridge|0:30.000");
    assert_eq!(chosen(&host), "[2]", "the one its time was typed for");
    assert!(!has_emit_tag(&out, 60, "locate"), "{out:?}");
}

/// **The marker chosen is followed where its time takes it**, whoever
/// changed it: its card, or a hand on the ruler.
#[test]
fn a_marker_changed_elsewhere_stays_the_one_chosen() {
    let mut host = window();
    click(&mut host, 0, 1, 1, &ctx());
    let moved = r#"[480000,"verse","", 1440000,"intro","", 9600000,"","", 960000,"solo",""]"#;
    set_prop(&mut host, 60, "markers", moved);
    assert_eq!(rows(&mut host)[2], "3|intro|0:30.000");
    assert_eq!(chosen(&host), "[2]");
}

/// **The ones chosen are removed together**, one report; and with none
/// chosen Delete is refused and reaches nothing behind the list.
#[test]
fn the_markers_chosen_are_removed_together() {
    let mut host = window();
    let mut shift = ctx();
    shift.shift = true;
    click(&mut host, 0, 1, 1, &ctx());
    click(&mut host, 2, 1, 1, &shift);
    host.focus(1, 80);
    let mut g = Gestures::default();
    let out = g.command(&mut host, &ctx(), "delete");
    assert_eq!(emitted(&out, 60).len(), 1, "{out:?}");
    assert_eq!(rows(&mut host), ["1||3:20.000"]);
    let out = g.command(&mut host, &ctx(), "delete");
    assert!(has_emit_tag(&out, 80, "refused"), "{out:?}");
}

/// **A double click on the tag opens the marker's card**, the ruler's.
#[test]
fn a_tag_opens_the_markers_card() {
    let mut host = window();
    click(&mut host, 1, 0, 2, &ctx());
    let (says, _) = crate::host::ruler_card::card_of(&host, 1).expect("a card");
    assert!(says.values().any(|v| v == "verse"), "{says:?}");
}
