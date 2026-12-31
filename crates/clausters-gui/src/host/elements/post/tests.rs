//! The post window's tests: what a write shows, what a hand selects and
//! copies, where the wheel leaves the reader, and what ten thousand lines
//! at once cost.

use super::*;
use crate::host::clipboard::Clip;
use crate::host::widget::element::Mods;
use crate::host::world::World;
use clausters_gui_draw::font::Family;
use clausters_gui_draw::paint::Mesh;

const RECT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 400.0,
    h: 200.0,
};

fn view(json: &str) -> PostView {
    PostView::new(&serde_json::from_str(json).unwrap())
}

fn input<'a>(m: &'a Metrics, clicks: u32, shift: bool) -> Input<'a> {
    Input {
        metrics: m,
        indent: 0.0,
        rect: RECT,
        scale: 1.0,
        mods: Mods {
            shift,
            ..Mods::default()
        },
        viewport: (400.0, 200.0),
        clicks,
        time: None,
        header: None,
    }
}

fn geometry(v: &PostView, m: &Metrics) -> Geometry {
    v.geometry(RECT, 1.0, m, None)
}

/// The text of each row seen, top down.
fn seen(v: &PostView, m: &Metrics) -> Vec<String> {
    let g = geometry(v, m);
    v.visible(&g)
        .into_iter()
        .map(|(n, a, b, _)| v.post.line(n).unwrap().text[a..b].to_string())
        .collect()
}

fn write(v: &mut PostView, key: &str, text: &str) {
    assert!(v.set(key, &Value::from(text)));
}

/// **A write shows the newest lines**: the last line written is the last
/// row seen, and nothing past it.
#[test]
fn a_write_shows_the_newest_lines() {
    let m = Metrics::default();
    let mut v = view(r#"{}"#);
    for i in 0..100 {
        write(&mut v, "out", &format!("line {i}\n"));
    }
    write(&mut v, "result", "42");
    let rows = seen(&v, &m);
    assert_eq!(rows.last().unwrap(), "-> 42");
    assert_eq!(rows[rows.len() - 2], "line 99");
    assert!(rows.len() < 30, "only what fits: {}", rows.len());
}

/// **The wheel up leaves the reader where they read**, a write does not
/// move them, and coming back down to the end follows again.
#[test]
fn reading_up_stops_following_and_the_end_resumes_it() {
    let m = Metrics::default();
    let mut v = view(r#"{}"#);
    for i in 0..100 {
        write(&mut v, "out", &format!("line {i}\n"));
    }
    let inp = input(&m, 1, false);
    assert!(v.wheel((10.0, 10.0), (0.0, 5.0), &inp).is_some());
    assert!(!v.follow);
    let before = seen(&v, &m);
    write(&mut v, "out", "line 100\n");
    assert_eq!(seen(&v, &m), before, "a write does not move a reader");
    v.wheel((10.0, 10.0), (0.0, -50.0), &inp);
    assert!(v.follow, "back at the end, it follows");
    assert_eq!(seen(&v, &m).last().unwrap(), "line 100");
}

/// **The scroll bar is the host's one bar**: a press on its thumb holds it
/// where it was taken and leaves the view, a drag up reads back and stops
/// following, a drag back to the end follows again, and the thumb is no
/// shorter than a hand's grip.
#[test]
fn the_scroll_bar_is_held_by_its_thumb_and_the_end_follows() {
    let m = Metrics::default();
    let mut v = view(r#"{}"#);
    for i in 0..500 {
        write(&mut v, "out", &format!("line {i}\n"));
    }
    let inp = input(&m, 1, false);
    let g = geometry(&v, &m);
    let bar = v.bar(&g, &m).expect("more than is seen");
    assert!(
        bar.thumb.h >= m.handle_grip.min(bar.track.h),
        "a grip a hand can take"
    );
    assert_eq!(
        bar.thumb.y + bar.thumb.h,
        bar.track.y + bar.track.h,
        "following: at the end"
    );
    let on = (f64::from(bar.thumb.x + 1.0), f64::from(bar.thumb.y + 2.0));
    let before = seen(&v, &m);
    v.press(on, &inp);
    assert_eq!(seen(&v, &m), before, "a press on the thumb keeps the view");
    v.drag((on.0, on.1 - 60.0), &inp);
    assert!(!v.follow, "read back");
    assert_ne!(seen(&v, &m), before);
    v.drag((on.0, on.1 + 400.0), &inp);
    v.release((on.0, on.1 + 400.0), true, &inp);
    assert!(v.follow, "back at the end, it follows");
    assert_eq!(seen(&v, &m), before);
}

/// **A press and a drag select, and a copy is exactly that text**: across
/// lines, by character; two clicks take a word.
#[test]
fn a_drag_selects_and_a_copy_is_exactly_what_was_selected() {
    let m = Metrics::default();
    let mut v = view(r#"{"autoscroll": false}"#);
    write(&mut v, "out", "alpha beta\ngamma delta\nepsilon\n");
    let g = geometry(&v, &m);
    let rows = v.visible(&g);
    assert_eq!(rows.len(), 3);
    // from inside "beta" on the first row to inside "delta" on the second
    let x_of = |row: &str, at: usize| {
        f64::from(g.text.x + font::width_in(Family::Mono, &row[..at], g.size)) + 0.1
    };
    let y_of = |i: usize| f64::from(rows[i].3 + g.row_h * 0.5);
    let inp = input(&m, 1, false);
    v.press((x_of("alpha beta", 6), y_of(0)), &inp);
    v.drag((x_of("gamma delta", 8), y_of(1)), &inp);
    v.release((0.0, 0.0), true, &inp);
    let mut clip = Clip::default();
    let mut keys = KeyInput {
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        clipboard: &mut clip,
        cursor: None,
        range: None,
        now_ms: 0.0,
    };
    v.key(&Key::Char('c'), &mut keys).unwrap();
    assert_eq!(clip.text(), "beta\ngamma de");
    let two = input(&m, 2, false);
    v.press((x_of("epsilon", 2), y_of(2)), &two);
    assert_eq!(v.selected_text().as_deref(), Some("epsilon"));
}

/// **Ten thousand lines at once cost the rows seen**: the write measures
/// nothing, and a frame measures and draws only what fits.
#[test]
fn ten_thousand_lines_at_once_measure_only_the_rows_seen() {
    let m = Metrics::default();
    let mut v = view(r#"{}"#);
    let block: String = (0..10_000).map(|i| format!("line number {i}\n")).collect();
    let started = std::time::Instant::now();
    write(&mut v, "out", &block);
    assert_eq!(v.post.len(), 10_000);
    assert!(
        v.rows.borrow().lines.is_empty(),
        "the write measured nothing"
    );
    let theme = Theme::default();
    let world = World::default();
    let ctx = Ctx {
        world: &world,
        metrics: &m,
        rect: RECT,
        indent: 0.0,
        clip: None,
        scale: 1.0,
        time: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let mut mesh = Mesh::new();
    v.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
    let took = started.elapsed();
    // the frame budget, held where it is measured: an optimized build
    #[cfg(not(debug_assertions))]
    assert!(
        took < std::time::Duration::from_millis(16),
        "the write and a frame took {took:?}"
    );
    eprintln!("10000 lines written and drawn in {took:?}");
    let measured = v.rows.borrow().lines.len();
    assert!(measured < 40, "measured {measured} lines");
    assert_eq!(seen(&v, &m).last().unwrap(), "line number 9999");
}

/// **A line selected whole is marked to the view's edge**, as in the code
/// view, and the last one to where the selection stops.
#[test]
fn a_line_selected_whole_reaches_the_edge() {
    let m = Metrics::default();
    let mut v = view(r#"{}"#);
    write(&mut v, "out", "one\ntwo\n");
    let at = |line, byte| crate::host::graphics::post::Pos { line, byte };
    v.sel = Some((at(0, 0), at(1, 2)));
    let theme = Theme::default();
    let world = World::default();
    let ctx = Ctx {
        world: &world,
        metrics: &m,
        rect: RECT,
        indent: 0.0,
        clip: None,
        scale: 1.0,
        time: None,
        focused: false,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let mut mesh = Mesh::new();
    v.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
    let seen = mesh.rasterize(RECT.w as u32, RECT.h as u32);
    let g = v.geometry(RECT, 1.0, &m, None);
    let pixel = |row: usize| {
        let y = (g.text.y + (row as f32 + 0.5) * g.row_h) as usize;
        let at = (y * RECT.w as usize + RECT.w as usize - 1) * 4;
        [seen[at], seen[at + 1], seen[at + 2]]
    };
    assert_ne!(pixel(0), pixel(1), "only the line selected whole");
    assert_eq!(pixel(1), pixel(2), "the ground");
}

/// **The menu clears, and the oldest lines go past `keep`.**
#[test]
fn clear_and_keep() {
    let mut v = view(r#"{"keep": 3}"#);
    for i in 0..5 {
        write(&mut v, "out", &format!("{i}\n"));
    }
    assert_eq!(v.post.text(), "2\n3\n4");
    let m = Metrics::default();
    let (entries, _) = v.context_menu((0.0, 0.0), &input(&m, 1, false)).unwrap();
    assert!(entries.iter().any(|e| e.label == "Clear"));
    let mut clip = Clip::default();
    let mut keys = KeyInput {
        mods: Mods::default(),
        clipboard: &mut clip,
        cursor: None,
        range: None,
        now_ms: 0.0,
    };
    v.command("clear", &mut keys).unwrap();
    assert!(v.post.is_empty());
    assert!(v.set("clear", &Value::from(1)));
}

/// **A `text_size` set live is the one its def would give**: clamped to the
/// legible range, as every element's is.
#[test]
fn a_live_text_size_is_clamped_as_the_defs() {
    for n in [0.5, 40.0] {
        let from_def = view(&format!(r#"{{"text_size":{n}}}"#));
        let mut live = view("{}");
        assert!(live.set("text_size", &serde_json::json!(n)));
        assert_eq!(live.text_size, from_def.text_size);
    }
}

/// What is seen in a post window `w` by `h`: the text of each row.
fn seen_in(v: &PostView, m: &Metrics, w: f32, h: f32) -> Vec<String> {
    let g = v.geometry(Rect::new(0.0, 0.0, w, h), 1.0, m, None);
    v.drawn.set(Some(g));
    v.visible(&g)
        .into_iter()
        .map(|(n, a, b, _)| v.post.line(n).unwrap().text[a..b].to_string())
        .collect()
}

/// **A reader who is not following keeps their text at any size**: in the
/// middle of a line of many rows, step by step to another width and back,
/// and a window made taller at the end shows no room under it.
#[test]
fn another_size_keeps_what_is_read() {
    let m = Metrics::default();
    let mut v = view(r#"{"autoscroll": 0}"#);
    let long: String = (0..2000).map(|i| format!("w{i} ")).collect();
    for i in 0..40 {
        write(&mut v, "out", &format!("line {i}\n"));
    }
    write(&mut v, "out", &format!("{long}\n"));
    for i in 0..40 {
        write(&mut v, "out", &format!("after {i}\n"));
    }
    let g = geometry(&v, &m);
    v.stand((40, 9), &g);
    let before = seen_in(&v, &m, 400.0, 200.0);
    let word = before[0].split(' ').next().unwrap().to_string();
    assert!(word.starts_with('w') && word != "w0", "{word}");
    for step in (0..60).chain((0..60).rev()) {
        let w = 400.0 + 7.0 * step as f32;
        let rows = seen_in(&v, &m, w, 200.0 + step as f32);
        let held = rows[0].split(' ').any(|x| x == word);
        assert!(held, "at {w}: {word} not in {:?}", rows[0]);
    }
    assert_eq!(seen_in(&v, &m, 400.0, 200.0), before);
    // at the end, a taller window shows more above and nothing under it
    let end = v.end_top(&g);
    v.stand(end, &g);
    let short = seen_in(&v, &m, 400.0, 200.0);
    let tall = seen_in(&v, &m, 400.0, 400.0);
    assert!(tall.len() > short.len() + 5 && tall.last() == short.last());
    assert_eq!(seen_in(&v, &m, 400.0, 200.0), short);
}

/// **Autoscroll off never follows**: turned off it leaves the view where it
/// is, what is written after stays below, a clear does not follow again, and
/// the end is gone to and not followed.
#[test]
fn autoscroll_off_leaves_the_view_where_it_is() {
    let m = Metrics::default();
    let mut v = view(r#"{}"#);
    for i in 0..100 {
        write(&mut v, "out", &format!("line {i}\n"));
    }
    let at = |v: &PostView| seen_in(v, &m, 400.0, 200.0);
    let before = at(&v);
    assert_eq!(before.last().unwrap(), "line 99");
    v.toggle_autoscroll();
    assert_eq!(at(&v), before, "the button moves nothing");
    write(&mut v, "out", "line 100\nline 101\n");
    // what was empty at the foot fills, and no row moves
    assert!(at(&v).starts_with(&before), "nor does a write");
    let mut clip = Clip::default();
    let mut ki = KeyInput {
        mods: Mods::default(),
        clipboard: &mut clip,
        cursor: None,
        range: None,
        now_ms: 0.0,
    };
    v.key(&Key::End, &mut ki);
    let end = at(&v);
    assert_eq!(end.last().unwrap(), "line 101");
    write(&mut v, "out", "line 102\n");
    assert!(at(&v).starts_with(&end), "the end is gone to, not followed");
    v.clear();
    for i in 0..100 {
        write(&mut v, "out", &format!("again {i}\n"));
    }
    assert_eq!(at(&v)[0], "again 0");
    v.toggle_autoscroll();
    assert_eq!(at(&v).last().unwrap(), "again 99", "on, it follows");
    // the prop, as the button
    let before = at(&v);
    v.set("autoscroll", &Value::from(0));
    write(&mut v, "out", "more\n");
    assert!(at(&v).starts_with(&before));
}

/// **Where the tools are, a press finds them**: at the start of its own strip,
/// and at the end of a row under its panel's tabs; each held until the
/// release. Its context menu lists the same ones.
#[test]
fn its_tools_are_where_its_strip_is_placed() {
    let m = Metrics::default();
    let mut v = view(r#"{"tools": 1}"#);
    let row = Slot {
        rect: Rect::new(0.0, 0.0, 300.0, 30.0),
        row: true,
    };
    let mut inp = input(&m, 1, false);
    inp.header = Some(row);
    let end = (f64::from(row.rect.w - 4.0), 15.0);
    v.press(end, &inp);
    assert!(!v.autoscroll, "autoscroll is the last at the end");
    assert_eq!(v.held_tool, Some(1));
    v.release(end, true, &inp);
    assert_eq!(v.held_tool, None);
    v.press((4.0, 15.0), &inp);
    assert_eq!(v.held_tool, None, "nothing at the start of the row");
    let (entries, _) = v.context_menu((5.0, 60.0), &inp).expect("a menu");
    let labels: Vec<&str> = entries.iter().map(|e| &*e.label).collect();
    assert_eq!(labels[labels.len() - 2..], ["Clear", "Autoscroll"]);
}
