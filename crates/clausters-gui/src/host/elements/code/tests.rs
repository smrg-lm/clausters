//! The code element's tests: keys and the hand on the text, the dirty
//! marker it reports, and what a frame draws of a long file.

use super::*;
use crate::host::clipboard::Clip;
use crate::host::widget::element::Mods;
use crate::host::world::World;
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::theme::Theme;

const RECT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 480.0,
    h: 240.0,
};

fn view(json: &str) -> CodeView {
    CodeView::new(&serde_json::from_str(json).unwrap())
}

/// Presses `keys` with `mods` held, through the element's own `key`, and
/// answers the last one's events.
fn press(v: &mut CodeView, clip: &mut Clip, mods: Mods, keys: &[Key]) -> Option<Events> {
    let mut last = None;
    for k in keys {
        let mut input = KeyInput {
            mods,
            clipboard: &mut *clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        last = v.key(k, &mut input);
    }
    last
}

fn typed(s: &str) -> Vec<Key> {
    s.chars()
        .map(|c| if c == '\n' { Key::Enter } else { Key::Char(c) })
        .collect()
}

const CTRL: Mods = Mods {
    shift: false,
    ctrl: true,
    alt: false,
};
const SHIFT: Mods = Mods {
    shift: true,
    ctrl: false,
    alt: false,
};

/// **Typing, selecting, cutting, pasting, undoing and indenting**, through
/// the keys, the text after each step what it should be.
#[test]
fn the_keys_edit_the_text() {
    let mut v = view(r#"{"language": "python"}"#);
    let mut clip = Clip::default();
    let none = Mods::default();
    press(&mut v, &mut clip, none, &typed("def f():\nreturn 1"));
    assert_eq!(v.code.text(), "def f():\n    return 1");
    // select "1" and cut it
    press(&mut v, &mut clip, SHIFT, &[Key::Left]);
    press(&mut v, &mut clip, CTRL, &[Key::Char('x')]);
    assert_eq!(v.code.text(), "def f():\n    return ");
    assert_eq!(clip.text(), "1");
    press(&mut v, &mut clip, CTRL, &[Key::Char('v'), Key::Char('v')]);
    assert_eq!(v.code.text(), "def f():\n    return 11");
    press(&mut v, &mut clip, CTRL, &[Key::Char('z')]);
    assert_eq!(v.code.text(), "def f():\n    return 1");
    // Shift+Tab takes the level off, Tab puts it back
    press(&mut v, &mut clip, SHIFT, &[Key::Tab]);
    assert_eq!(v.code.text(), "def f():\nreturn 1");
    press(&mut v, &mut clip, none, &[Key::Home, Key::Tab]);
    assert_eq!(v.code.text(), "def f():\n    return 1");
    press(&mut v, &mut clip, none, &[Key::End, Key::Tab]);
    assert_eq!(
        v.code.text(),
        "def f():\n    return 1    ",
        "Tab inserts a level"
    );
}

/// **The dirty marker is reported when it moves**, and an undo back to the
/// text as set clears it.
#[test]
fn dirty_is_reported_as_it_moves() {
    let mut v = view(r#"{"text": "x"}"#);
    let mut clip = Clip::default();
    let e = press(
        &mut v,
        &mut clip,
        Mods::default(),
        &[Key::End, Key::Char('y')],
    )
    .unwrap();
    assert!(!e.is_empty(), "dirty now");
    let e = press(&mut v, &mut clip, Mods::default(), &[Key::Char('z')]).unwrap();
    assert!(e.is_empty(), "still dirty: nothing to say");
    let e = press(&mut v, &mut clip, CTRL, &[Key::Char('z')]).unwrap();
    assert!(!e.is_empty(), "clean again");
    assert_eq!(v.code.text(), "x");
}

fn input<'a>(m: &'a Metrics, clicks: u32) -> Input<'a> {
    Input {
        metrics: m,
        indent: 0.0,
        rect: RECT,
        scale: 1.0,
        mods: Mods::default(),
        viewport: (480.0, 240.0),
        clicks,
        time: None,
        header: None,
    }
}

/// **A press lands on the character under it; two select a word; a drag
/// selects to where it is.**
#[test]
fn the_hand_selects() {
    let m = Metrics::default();
    let mut v = view(r#"{"text": "alpha beta\ngamma"}"#);
    let g = v.geometry(RECT, 1.0, &m);
    let at = |col: f32, row: f32| {
        (
            f64::from(g.text.x + col * g.cell + 1.0),
            f64::from(g.text.y + (row + 0.5) * g.row_h),
        )
    };
    v.press(at(6.0, 0.0), &input(&m, 1));
    v.drag(at(3.0, 1.0), &input(&m, 1));
    v.release(at(3.0, 1.0), true, &input(&m, 1));
    assert_eq!(v.selected_text().as_deref(), Some("beta\ngam"));
    v.press(at(1.0, 1.0), &input(&m, 2));
    assert_eq!(v.selected_text().as_deref(), Some("gamma"));
}

/// **A frame of a long file draws the rows in view**, and the caret
/// brought into view scrolls it.
#[test]
fn a_frame_draws_the_rows_in_view() {
    let m = Metrics::default();
    let text: String = (0..5000).map(|i| format!("line {i}\n")).collect();
    let mut v = CodeView::new(&Map::new());
    v.set("text", &Value::from(text));
    let mut clip = Clip::default();
    press(&mut v, &mut clip, CTRL, &[Key::End]);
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
        focused: true,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let started = std::time::Instant::now();
    let mut mesh = Mesh::new();
    v.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
    eprintln!("a frame of 5000 lines: {:?}", started.elapsed());
    let (_, sy) = v.scroll.get();
    let g = v.geometry(RECT, 1.0, &m);
    assert!(
        sy > 4990.0 * g.row_h - g.text.h,
        "scrolled to the end: {sy}"
    );
}

/// **What is said of a whole line reaches the view's edge**: the line the
/// caret is on, in a grey that is not the gutter's, and a line selected past
/// its end, both under the scroll bar's slot.
#[test]
fn a_whole_line_is_marked_to_the_edge() {
    let m = Metrics::default();
    let mut v = view(r#"{"text": "one\ntwo\nthree"}"#);
    let world = World::default();
    let ctx = Ctx {
        world: &world,
        metrics: &m,
        rect: RECT,
        indent: 0.0,
        clip: None,
        scale: 1.0,
        time: None,
        focused: true,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let g = v.geometry(RECT, 1.0, &m);
    for look in ["dark", "light"] {
        let theme = Theme::look(look).unwrap();
        let pixel = |v: &CodeView, x: f32, row: usize| {
            let mut mesh = Mesh::new();
            v.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
            let seen = mesh.rasterize(RECT.w as u32, RECT.h as u32);
            let y = (g.text.y + (row as f32 + 0.5) * g.row_h) as usize;
            let at = (y * RECT.w as usize + x as usize) * 4;
            [seen[at], seen[at + 1], seen[at + 2]]
        };
        let edge = RECT.w - 1.0;
        let middle = g.text.x + g.text.w * 0.5;
        v.code.place(0, false);
        let line = pixel(&v, middle, 0);
        assert_eq!(pixel(&v, edge, 0), line, "{look}: the caret's line");
        assert_ne!(line, pixel(&v, middle, 1), "{look}: the ground");
        assert_ne!(line, pixel(&v, 1.0, 1), "{look}: the gutter");
        // the first line selected with its end, and a part of the second
        v.code.place(5, true);
        let selected = pixel(&v, middle, 0);
        assert_ne!(selected, pixel(&v, middle, 1), "{look}: a part of a line");
        assert_eq!(pixel(&v, edge, 0), selected, "{look}: a selected line");
        // to the end of what is written on the second, with no end of line
        v.code.place(7, true);
        assert_eq!(pixel(&v, edge, 1), selected, "{look}: the last line");
    }
}

/// **A line pasted until it is thirty thousand is colored in the frame after
/// the paste**, code or not, indented or not, and nothing is left to do at
/// rest: what is parsed is what is seen, whatever the length of the text.
#[cfg(feature = "highlight")]
#[test]
fn a_paste_is_colored_in_its_frame_whatever_the_length() {
    let m = Metrics::default();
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
        focused: true,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    for line in [
        "x = f(alpha, [1, 2.5], 'text')  # note\n",
        "a long line that is not code, 'and goes on and on (with 1, 2\n",
        "    a long line that is not code, and goes on and on, with 1, 2\n",
    ] {
        let mut v = view(r#"{"language": "python"}"#);
        v.set("text", &Value::from(line));
        while v.code.lines() < 30_000 {
            let all = v.code.text().to_string();
            v.code.select(all.len(), all.len());
            v.code.paste(&all);
            v.changed();
            let started = std::time::Instant::now();
            v.draw(&mut Draw::new(&mut Mesh::new(), &m, &theme), &ctx);
            let took = started.elapsed();
            assert!(!v.needs().animated, "{line:?}: a parse left at rest");
            #[cfg(not(debug_assertions))]
            assert!(took < std::time::Duration::from_millis(30), "{took:?}");
            let _ = took;
        }
        let lines = v.code.lines();
        assert!(!v.code.spans(lines - 5..lines).is_empty(), "{line:?}");
    }
}

/// **A key and the frame after it, in 5,000 lines of Python**: the edit
/// told to the tree, the rows in view parsed again and highlighted, and
/// drawn, with the find bar open on two thousand matches. The first frame
/// parses what it shows and is timed apart. The budget is 4 ms a key; a
/// release build is held to it.
#[test]
fn a_key_and_its_frame_in_five_thousand_lines_of_python() {
    let m = Metrics::default();
    let text: String = (0..1000)
        .map(|i| {
            format!(
                "def step_{i}(x, y=None):\n    \"\"\"Doc {i}.\"\"\"\n    if x > {i}:\n        return f\"{{x}}\" + 'a\\n'  # note\n    return compute(x, [1, 2.5])\n"
            )
        })
        .collect();
    let mut v = view(r#"{"language": "python"}"#);
    v.set("text", &Value::from(text));
    assert_eq!(v.code.lines(), 5001);
    let mut clip = Clip::default();
    // the caret in the middle of the file, in view
    v.code.place(v.code.line(2502).unwrap().0 + 8, false);
    v.reveal.set(true);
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
        focused: true,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let frame = |v: &CodeView| {
        let mut mesh = Mesh::new();
        v.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
        mesh
    };
    let started = std::time::Instant::now();
    let first = frame(&v);
    eprintln!("the first frame: {:?}", started.elapsed());
    // the find bar open on a word of every function, the keys the text's:
    // its matches are found again after every key
    v.bar.open_find(Some("return"));
    v.bar.unfocus();
    let mut worst = std::time::Duration::ZERO;
    let mut keys = typed("if (y): z = 'q' # w\n");
    keys.extend(std::iter::repeat_n(Key::Backspace, 6));
    for k in &keys {
        let started = std::time::Instant::now();
        press(&mut v, &mut clip, Mods::default(), std::slice::from_ref(k));
        frame(&v);
        worst = worst.max(started.elapsed());
    }
    eprintln!("the worst key and its frame in 5000 lines: {worst:?}");
    #[cfg(not(debug_assertions))]
    assert!(
        worst < std::time::Duration::from_millis(4),
        "{worst:?} a key"
    );
    // a parse left behind asks for the tick, and its ticks catch it up
    let live = Live {
        bus: None,
        sample_rate: 0.0,
        dt: 0.016,
        histories: &Default::default(),
    };
    let mut ticks = 0;
    let mut worst_tick = std::time::Duration::ZERO;
    while v.needs().animated {
        let started = std::time::Instant::now();
        v.tick(&live);
        frame(&v);
        worst_tick = worst_tick.max(started.elapsed());
        ticks += 1;
        assert!(ticks < 1000, "the parse catches up");
    }
    eprintln!("caught up in {ticks} ticks, the worst with its frame {worst_tick:?}");
    #[cfg(not(debug_assertions))]
    assert!(
        worst_tick < std::time::Duration::from_millis(4),
        "{worst_tick:?} a tick"
    );
    let mut fresh = Code::new(v.code.text());
    fresh.set_language(Language::Python);
    fresh.parse(None);
    assert_eq!(v.code.spans(0..5001), fresh.spans(0..5001));
    // the rows in view are drawn in more than one color
    #[cfg_attr(not(feature = "font-atlas"), allow(unused_mut))] // the glyphs' colors join it
    let mut colors: std::collections::HashSet<[u32; 4]> = first
        .colors_by_y()
        .map(|(_, c)| c.map(f32::to_bits))
        .collect();
    #[cfg(feature = "font-atlas")]
    colors.extend(
        first
            .glyph_vertices()
            .chunks(8)
            .map(|v| [v[4], v[5], v[6], v[7]].map(f32::to_bits)),
    );
    for role in [
        theme.syntax_keyword,
        theme.syntax_string,
        theme.syntax_comment,
    ] {
        assert_eq!(
            colors.contains(&role.map(f32::to_bits)),
            cfg!(feature = "highlight"),
            "{role:?} drawn with highlighting and only then"
        );
    }
}

/// **Tab is the element's**, so the focus ring leaves it on Ctrl+Tab.
#[test]
fn tab_is_kept() {
    let v = view("{}");
    assert!(v.takes_tab());
}

/// **A line's cells are counted the same by its bytes and by its
/// graphemes**: a tab to its stop either way.
#[test]
fn cells_count_a_tab_to_its_stop() {
    assert_eq!(cells("abc"), 3);
    assert_eq!(cells("a\tb"), TAB_COLS + 1);
    assert_eq!(cells("\u{e9}\tb"), TAB_COLS + 1);
    assert_eq!(cells("abcd\t"), 2 * TAB_COLS);
}

const CTRL_ALT: Mods = Mods {
    shift: false,
    ctrl: true,
    alt: true,
};

/// One frame of `v` in `RECT`, focused or not.
fn frame(v: &CodeView, focused: bool) -> Mesh {
    let m = Metrics::default();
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
        focused,
        hovered: false,
        clock: 0.0,
        text_fit: 1.0,
        covered: 0.0,
        header: None,
    };
    let mut mesh = Mesh::new();
    v.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
    mesh
}

/// Whether `mesh` fills something in `color`.
fn fills(mesh: &Mesh, color: Color) -> bool {
    mesh.colors_by_y().any(|(_, c)| c == color)
}

fn found(v: &CodeView) -> Value {
    v.info()
        .into_iter()
        .find(|(k, _)| k == "found")
        .map(|(_, v)| v)
        .unwrap()
}

/// **Ctrl+F opens the bar on the text selected; Enter finds the next match
/// and Shift+Enter the previous**, round past either end; Escape closes
/// it, and F3 goes on finding with it closed.
#[test]
fn the_bar_finds() {
    let mut v = view(r#"{"text": "one two one\nthree one"}"#);
    let mut clip = Clip::default();
    v.code.select(0, 3);
    press(&mut v, &mut clip, CTRL, &[Key::Char('f')]);
    assert_eq!(v.bar.mode(), Some(Mode::Find));
    assert_eq!(v.bar.finder().query().text, "one");
    assert_eq!(found(&v), 3);
    press(&mut v, &mut clip, Mods::default(), &[Key::Enter]);
    assert_eq!(v.code.caret().selection(), Some((8, 11)));
    press(&mut v, &mut clip, Mods::default(), &[Key::Enter]);
    assert_eq!(v.code.caret().selection(), Some((18, 21)));
    press(&mut v, &mut clip, Mods::default(), &[Key::Enter]);
    assert_eq!(
        v.code.caret().selection(),
        Some((0, 3)),
        "round past the end"
    );
    press(&mut v, &mut clip, SHIFT, &[Key::Enter]);
    assert_eq!(v.code.caret().selection(), Some((18, 21)));
    press(&mut v, &mut clip, Mods::default(), &[Key::Escape]);
    assert_eq!(v.bar.mode(), None);
    press(&mut v, &mut clip, Mods::default(), &[Key::F(3)]);
    assert_eq!(
        v.code.caret().selection(),
        Some((0, 3)),
        "F3, the bar closed"
    );
    press(&mut v, &mut clip, SHIFT, &[Key::F(3)]);
    assert_eq!(v.code.caret().selection(), Some((18, 21)));
    // the keys back to the text: typing replaces the selection
    press(&mut v, &mut clip, Mods::default(), &typed("1"));
    assert_eq!(v.code.text(), "one two one\nthree 1");
}

/// **Replace and All**: Tab moves to the replacement, Enter replaces the
/// match selected and selects the next, All replaces the rest as one step.
#[test]
fn the_bar_replaces() {
    let mut v = view(r#"{"text": "a1 a2 a3"}"#);
    let mut clip = Clip::default();
    let none = Mods::default();
    press(&mut v, &mut clip, CTRL, &[Key::Char('f')]);
    press(&mut v, &mut clip, none, &typed("a"));
    press(&mut v, &mut clip, none, &[Key::Enter]);
    assert_eq!(v.code.caret().selection(), Some((0, 1)));
    press(&mut v, &mut clip, none, &[Key::Tab]);
    press(&mut v, &mut clip, none, &typed("b"));
    let e = press(&mut v, &mut clip, none, &[Key::Enter]).unwrap();
    assert!(!e.is_empty(), "the text went dirty");
    assert_eq!(v.code.text(), "b1 a2 a3");
    assert_eq!(
        v.code.caret().selection(),
        Some((3, 4)),
        "the next selected"
    );
    let mut input = KeyInput {
        mods: none,
        clipboard: &mut clip,
        cursor: None,
        range: None,
        now_ms: 0.0,
    };
    v.command("replace_all", &mut input);
    assert_eq!(v.code.text(), "b1 b2 b3");
    assert_eq!(found(&v), 0);
    // the field's keys while it has them; the text's once the bar closes
    press(&mut v, &mut clip, CTRL, &[Key::Char('z')]);
    assert_eq!(v.code.text(), "b1 b2 b3");
    press(&mut v, &mut clip, none, &[Key::Escape]);
    press(&mut v, &mut clip, CTRL, &[Key::Char('z')]);
    assert_eq!(v.code.text(), "b1 a2 a3", "All was one step");
}

/// **Ctrl+Alt+G goes to a line**: the line typed, Enter, the caret there
/// and the bar gone.
#[test]
fn the_bar_goes_to_a_line() {
    let text: String = (1..=100).map(|n| format!("line {n}\n")).collect();
    let mut v = view("{}");
    v.set("text", &Value::from(text));
    let mut clip = Clip::default();
    press(&mut v, &mut clip, CTRL_ALT, &[Key::Char('g')]);
    assert_eq!(v.bar.mode(), Some(Mode::Line));
    press(&mut v, &mut clip, Mods::default(), &typed("60:2"));
    press(&mut v, &mut clip, Mods::default(), &[Key::Enter]);
    assert_eq!(v.code.line_col(), (59, 2));
    assert_eq!(v.bar.mode(), None);
    frame(&v, true);
    let g = v.geometry(RECT, 1.0, &Metrics::default());
    let (_, sy) = v.scroll.get();
    let middle = sy + g.text.h * 0.5;
    assert!(
        (middle - 59.5 * g.row_h).abs() < g.row_h,
        "the line in the middle of the view"
    );
}

/// **The bar answers the hand**: a press on its field gives it the keys,
/// on a switch turns it, on the next match finds it; a press on the text
/// gives the text the keys back.
#[test]
fn the_bar_is_pressed() {
    let m = Metrics::default();
    let mut v = view(r#"{"text": "Ab ab AB"}"#);
    let mut clip = Clip::default();
    press(&mut v, &mut clip, CTRL, &[Key::Char('f')]);
    let layout = v.bar.layout(RECT, &m).unwrap();
    let centre = |part: Part| {
        let r = layout.rect_of(part).unwrap();
        (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5))
    };
    press(&mut v, &mut clip, Mods::default(), &[Key::Escape]);
    press(&mut v, &mut clip, CTRL, &[Key::Char('f')]);
    v.press(centre(Part::Field(Field::Find)), &input(&m, 1));
    press(&mut v, &mut clip, Mods::default(), &typed("ab"));
    assert_eq!(found(&v), 3, "case does not count");
    v.press(centre(Part::Case), &input(&m, 1));
    assert_eq!(found(&v), 1, "it does now");
    v.press(centre(Part::Next), &input(&m, 1));
    assert_eq!(v.code.caret().selection(), Some((3, 5)));
    let g = v.geometry(RECT, 1.0, &m);
    let on_text = (f64::from(g.text.x + 1.0), f64::from(g.text.y + 1.0));
    v.press(on_text, &input(&m, 1));
    v.release(on_text, true, &input(&m, 1));
    press(&mut v, &mut clip, Mods::default(), &typed("x"));
    assert_eq!(v.code.text(), "xAb ab AB", "the text's keys");
    v.press(centre(Part::Close), &input(&m, 1));
    assert_eq!(v.bar.mode(), None);
}

/// **The text changes under a held press, and the drag goes on**: a letter
/// typed, one of two bytes, an undo, the file read again and a shorter text
/// set all leave the drag selecting places of the text there is.
#[test]
fn the_text_changes_during_a_drag() {
    let m = Metrics::default();
    let at = |v: &CodeView, column: f32| {
        let g = v.geometry(RECT, 1.0, &m);
        let x = g.text.x + g.cell * column + 1.0;
        (f64::from(x), f64::from(g.text.y + 1.0))
    };
    type Way = fn(&mut CodeView, &mut Clip);
    let ways: [(Way, &str); 6] = [
        (
            |v, c| drop(press(v, c, Mods::default(), &typed("x"))),
            "cdef",
        ),
        (
            |v, c| drop(press(v, c, Mods::default(), &typed("\u{e9}"))),
            "cdef",
        ),
        (
            |v, c| drop(press(v, c, Mods::default(), &[Key::Backspace])),
            "def",
        ),
        (
            |v, c| drop(press(v, c, CTRL, &[Key::Char('a'), Key::Backspace])),
            "",
        ),
        (
            |v, _| v.set("text", &Value::from("\u{e9}")).then_some(()).unwrap(),
            "",
        ),
        (
            |v, _| assert!(v.code.read_again("\u{e9}\u{e9}abcdef")),
            "cdef",
        ),
    ];
    for (n, (way, selected)) in ways.into_iter().enumerate() {
        let mut v = view(r#"{"text": "abcdef"}"#);
        let mut clip = Clip::default();
        v.press(at(&v, 2.0), &input(&m, 1));
        way(&mut v, &mut clip);
        for column in [0.0, 1.0, 3.0, 40.0] {
            v.drag(at(&v, column), &input(&m, 1));
            v.code.occurrences(0..1);
            assert!(v.code.text().is_char_boundary(v.code.caret().pos));
        }
        let got = v.code.selected().unwrap_or_default();
        assert!(got.ends_with(selected), "way {n}: {got:?}");
        press(&mut v, &mut clip, Mods::default(), &typed("z"));
    }
}

/// **Code is typed as code**: a bracket brings its closer and is typed
/// over, and Ctrl+/ comments the line and uncomments it.
#[test]
fn the_keys_type_code() {
    let mut v = view(r#"{"language": "python"}"#);
    let mut clip = Clip::default();
    let none = Mods::default();
    press(&mut v, &mut clip, none, &typed("f("));
    assert_eq!(v.code.text(), "f()");
    press(&mut v, &mut clip, none, &typed("x)"));
    assert_eq!(v.code.text(), "f(x)");
    assert_eq!(v.code.caret().pos, 4);
    press(&mut v, &mut clip, CTRL, &[Key::Char('/')]);
    assert_eq!(v.code.text(), "# f(x)");
    press(&mut v, &mut clip, CTRL, &[Key::Char('/')]);
    assert_eq!(v.code.text(), "f(x)");
}

/// **The marks are drawn**: the matches in their color and the selected
/// one in its own, the other places the selected text stands, the bracket
/// by the caret with its pair (or alone, in its own color), and that
/// only while the element has the keys.
#[test]
fn the_marks_are_drawn() {
    let theme = Theme::default();
    let mut clip = Clip::default();
    let mut v = view(r#"{"text": "f(x) + x\nx", "language": "python"}"#);
    v.code.select(2, 3);
    let mesh = frame(&v, true);
    assert!(fills(&mesh, with_alpha(theme.selection, 0.2)), "the others");
    press(&mut v, &mut clip, CTRL, &[Key::Char('f')]);
    press(&mut v, &mut clip, Mods::default(), &[Key::Enter]);
    let mesh = frame(&v, true);
    assert!(fills(&mesh, theme.find_match));
    assert!(fills(&mesh, theme.find_current));
    press(&mut v, &mut clip, Mods::default(), &[Key::Escape]);
    v.code.place(4, false);
    assert!(fills(&frame(&v, true), theme.bracket_match));
    assert!(
        !fills(&frame(&v, false), theme.bracket_match),
        "not focused"
    );
    let mut v = view(r#"{"text": "f(x", "language": "python"}"#);
    v.code.place(2, false);
    assert!(fills(&frame(&v, true), theme.bracket_mismatch));
}

/// The message `e` reports, its arguments as text and numbers.
fn message(e: &Events) -> Vec<String> {
    e.clone()
        .into_messages()
        .into_iter()
        .next()
        .unwrap_or_default()
        .into_iter()
        .map(|a| match a {
            OscType::String(s) => s,
            OscType::Int(i) => i.to_string(),
            other => format!("{other:?}"),
        })
        .collect()
}

/// **Shift+Enter tells the owner the line, Ctrl+Enter the block and moves
/// past it**, Ctrl+. asks for an interrupt, and what was evaluated flashes
/// until the tick takes it away.
#[test]
fn the_keys_evaluate_by_telling_the_owner() {
    let mut v =
        view(r#"{"language": "python", "text": "a = 1\n\ndef f():\n    return a\n\nf()\n"}"#);
    let mut clip = Clip::default();
    let e = press(&mut v, &mut clip, SHIFT, &[Key::Enter]).unwrap();
    assert_eq!(message(&e), ["evaluate", "a = 1", "1"]);
    assert_eq!(
        v.code.text(),
        "a = 1\n\ndef f():\n    return a\n\nf()\n",
        "no line broken"
    );
    v.code.place(v.code.line(3).unwrap().0 + 4, false);
    let e = press(&mut v, &mut clip, CTRL, &[Key::Enter]).unwrap();
    #[cfg(feature = "highlight")]
    assert_eq!(message(&e), ["evaluate", "def f():\n    return a", "3"]);
    #[cfg(not(feature = "highlight"))]
    assert_eq!(message(&e), ["evaluate", "    return a", "4"]);
    assert_eq!(v.code.line_col(), (4, 0), "past the block");
    assert!(v.needs().animated, "it flashes");
    let e = press(&mut v, &mut clip, CTRL, &[Key::Char('.')]).unwrap();
    assert_eq!(message(&e), ["interrupt"]);
    std::thread::sleep(FLASH);
    let live = Live {
        bus: None,
        sample_rate: 0.0,
        dt: 0.016,
        histories: &Default::default(),
    };
    assert!(v.tick(&live), "the flash goes");
    assert!(!v.needs().animated);
    // with `paragraph`, the statements no blank line separates
    let mut v =
        view(r#"{"language": "python", "paragraph": 1, "text": "x = 1\ny = 2\n\nz = 3\n"}"#);
    let e = press(&mut v, &mut clip, CTRL, &[Key::Enter]).unwrap();
    #[cfg(feature = "highlight")]
    assert_eq!(message(&e), ["evaluate", "x = 1\ny = 2", "1"]);
    let _ = e;
}

const CTRL_SHIFT: Mods = Mods {
    shift: true,
    ctrl: true,
    alt: false,
};

/// **A name begun asks the owner for completions, once**: what arrives is
/// shown under the word, filtered as it goes on, walked by the keys and
/// taken by Enter in place of what was typed.
#[test]
fn completions_are_asked_once_filtered_and_taken() {
    let mut v = view(r#"{"language": "python"}"#);
    let mut clip = Clip::default();
    let none = Mods::default();
    let e = press(&mut v, &mut clip, none, &typed("x = p")).unwrap();
    assert_eq!(message(&e), ["complete", "x = p", "1", "5", "0"]);
    v.set(
        "completions",
        &Value::from(
            r#"[{"name": "print", "kind": "function", "typed": 1},
                {"name": "property", "kind": "class", "typed": 1},
                {"name": "pow", "kind": "function", "typed": 1}]"#,
        ),
    );
    let m = Metrics::default();
    let own = v.own_popups(RECT, 1.0, &m).expect("a list");
    let list = own.list.unwrap();
    assert_eq!(list.entries.len(), 3);
    assert_eq!(list.entries[0].key.as_deref(), Some("function"));
    let e = press(&mut v, &mut clip, none, &typed("r")).unwrap();
    assert!(message(&e).is_empty(), "filtered, not asked again");
    let names: Vec<_> = v
        .own_popups(RECT, 1.0, &m)
        .unwrap()
        .list
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.label)
        .collect();
    assert_eq!(names, ["print", "property"]);
    press(&mut v, &mut clip, none, &[Key::Down, Key::Enter]);
    assert_eq!(v.code.text(), "x = property");
    assert!(v.own_popups(RECT, 1.0, &m).is_none(), "taken, gone");
    // Ctrl+Space asks wherever the caret is; an answer after the caret
    // left the word is let go
    let e = press(&mut v, &mut clip, CTRL, &[Key::Char(' ')]).unwrap();
    assert_eq!(message(&e)[4], "1", "explicit");
    press(&mut v, &mut clip, none, &[Key::Home]);
    v.set(
        "completions",
        &Value::from(r#"[{"name": "property", "kind": "class", "typed": 8}]"#),
    );
    assert!(v.own_popups(RECT, 1.0, &m).is_none());
    // a press on a row takes it; the answer counts from where it was
    // asked, the typing that went on since filtering it
    let mut v = view(r#"{"language": "python"}"#);
    press(&mut v, &mut clip, none, &typed("pr"));
    v.set(
        "completions",
        &Value::from(r#"[{"name": "print", "kind": "", "typed": 1}, {"name": "property", "kind": "", "typed": 1}]"#),
    );
    v.pick_own(1);
    assert_eq!(v.code.text(), "property");
}

/// **A call is followed from its bracket**: the owner is asked at every
/// change while the caret is in it, its answer is a note with the current
/// parameter marked, and Escape takes it down.
#[test]
fn the_call_is_followed_and_noted() {
    let mut v = view(r#"{"language": "python"}"#);
    let mut clip = Clip::default();
    let none = Mods::default();
    let e = press(&mut v, &mut clip, none, &typed("f(")).unwrap();
    assert_eq!(message(&e)[0], "signatures");
    v.set(
        "signature",
        &Value::from(r#"{"name": "f", "params": ["a", "b=1"], "index": 0, "bracket": [1, 1], "doc": "Adds."}"#),
    );
    let note = v
        .own_popups(RECT, 1.0, &Metrics::default())
        .unwrap()
        .note
        .unwrap();
    let marked: Vec<_> = note
        .head
        .iter()
        .filter(|r| r.1)
        .map(|r| r.0.as_str())
        .collect();
    assert_eq!(marked, ["a"]);
    assert_eq!(note.doc, "Adds.");
    let e = press(&mut v, &mut clip, none, &typed("1,")).unwrap();
    assert_eq!(message(&e)[0], "signatures", "asked again");
    press(&mut v, &mut clip, none, &[Key::Escape]);
    assert!(v.own_popups(RECT, 1.0, &Metrics::default()).is_none());
    let e = press(&mut v, &mut clip, CTRL_SHIFT, &[Key::Char(' ')]).unwrap();
    assert_eq!(message(&e)[0], "signatures", "asked for by hand");
    v.set("signature", &Value::from(""));
    assert!(!v.help.calling, "an answer of none ends it");
}

/// **One floating thing at a time, the one asked for**: with the
/// completions of a name being typed up, the pointer resting on a name
/// closes them and asks what the name is; a card asked for before they
/// opened does not cover them.
#[test]
fn a_rest_replaces_the_completions() {
    let m = Metrics::default();
    let mut v = view(r#"{"language": "python"}"#);
    let mut clip = Clip::default();
    press(&mut v, &mut clip, Mods::default(), &typed("x = p")).unwrap();
    let offers = r#"[{"name": "print", "kind": "function", "typed": 1}]"#;
    v.set("completions", &Value::from(offers));
    assert!(
        v.help.completing.as_ref().is_some_and(|c| c.showing()),
        "the list is up"
    );
    // a card already held: the list is what shows
    v.help.resting = Some((0, 1, None));
    v.set(
        "inspected",
        &Value::from(r#"{"name": "x", "kind": "instance", "signature": "x: int"}"#),
    );
    let own = v.own_popups(RECT, 1.0, &m).unwrap();
    assert!(own.list.is_some() && own.note.is_none());
    // the hand rests on a name: the card it asks for replaces the list
    let g = v.geometry(RECT, 1.0, &m);
    let over = (
        f64::from(g.text.x + 0.5 * g.cell),
        f64::from(g.text.y + 0.5 * g.row_h),
    );
    let e = v.rest(Some(over), &input(&m, 1)).unwrap();
    assert_eq!(message(&e)[0], "inspect");
    assert!(
        !v.help.completing.as_ref().is_some_and(|c| c.showing()),
        "the list closed"
    );
}

/// **Only a pointer on the name asks what it is**: past the end of its
/// line, or under the last line, where the nearest place is still the
/// name's end, nothing is asked.
#[test]
fn a_rest_off_the_name_asks_nothing() {
    let m = Metrics::default();
    let mut v = view(r#"{"language": "python", "text": "session"}"#);
    let g = v.geometry(RECT, 1.0, &m);
    let x = |cells: f32| f64::from(g.text.x + cells * g.cell);
    let y = |rows: f32| f64::from(g.text.y + rows * g.row_h);
    assert!(
        v.rest(Some((x(3.5), y(0.5))), &input(&m, 1)).is_some(),
        "on it"
    );
    v.rest(None, &input(&m, 1));
    for (at, place) in [
        ((x(3.5), y(1.5)), "the row under it"),
        ((x(3.5), y(4.5)), "further down"),
        ((x(12.5), y(0.5)), "past the end of its line"),
    ] {
        assert!(v.rest(Some(at), &input(&m, 1)).is_none(), "{place}");
    }
}

/// **Ctrl+D asks for help on the name at the caret**, and the pointer
/// resting on a name asks what it is, noted until it moves on.
#[test]
fn help_and_what_a_name_is() {
    let m = Metrics::default();
    let mut v = view(r#"{"language": "python", "text": "import math\nmath.sqrt(2)\n"}"#);
    let mut clip = Clip::default();
    v.code.place(14, false);
    let e = press(&mut v, &mut clip, CTRL, &[Key::Char('d')]).unwrap();
    assert_eq!(
        message(&e),
        ["help", "math", "import math\nmath.sqrt(2)\n", "2", "4"]
    );
    let g = v.geometry(RECT, 1.0, &m);
    let over = (
        f64::from(g.text.x + 6.5 * g.cell),
        f64::from(g.text.y + 1.5 * g.row_h),
    );
    let e = v.rest(Some(over), &input(&m, 1)).unwrap();
    assert_eq!(message(&e)[0], "inspect");
    assert_eq!(message(&e)[2..], ["2", "9"], "at the end of sqrt");
    v.set(
        "inspected",
        &Value::from(r#"{"name": "sqrt", "kind": "function", "signature": "sqrt(x, /)", "doc": "Return the square root of x."}"#),
    );
    let note = v.own_popups(RECT, 1.0, &m).unwrap().note.unwrap();
    assert_eq!(note.head[0].0, "sqrt(x, /)");
    assert_eq!(note.aside, "function");
    // a signature printed over several lines is one flowing line in the card
    v.set(
        "inspected",
        &Value::from(r#"{"name": "engine", "signature": "engine(): Promise<{\n    shm: string;\n    share: [number, number];\n}>"}"#),
    );
    let note = v.own_popups(RECT, 1.0, &m).unwrap().note.unwrap();
    assert_eq!(
        note.head_text(),
        "engine(): Promise<{ shm: string; share: [number, number]; }>"
    );
    v.rest(None, &input(&m, 1));
    assert!(v.own_popups(RECT, 1.0, &m).is_none());
}

/// **Shift turns the wheel sideways only where the text scrolls
/// sideways**: over lines that fit, it is the wheel, and it scrolls down.
#[test]
fn shift_and_the_wheel_scrolls_down_where_nothing_is_wider() {
    let text: Vec<String> = (0..200).map(|i| format!("x = {i}")).collect();
    let mut v = view(&serde_json::json!({ "text": text.join("\n") }).to_string());
    let m = Metrics::default();
    let input = Input {
        mods: SHIFT,
        ..input(&m, 1)
    };
    assert!(v.wheel((10.0, 10.0), (0.0, -1.0), &input).is_some());
    let (sx, sy) = v.scroll.get();
    assert_eq!(sx, 0.0, "nothing is wider than the text");
    assert!(sy > 0.0, "it went down");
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

/// **Files let go over the text insert their paths at the caret drawn**:
/// relative to `base` for a file inside it, absolute for one outside, one a
/// line, undone in one step; any other carry is refused.
#[test]
fn a_file_dropped_inserts_its_path_at_the_caret_drawn() {
    use crate::host::widget::element::Proxy;
    let m = Metrics::default();
    let mut v = view(r#"{"text": "x = ''\n", "base": "/p/work"}"#);
    let g = v.geometry(RECT, 1.0, &m);
    let at = (
        f64::from(g.text.x + 5.0 * g.cell + 1.0),
        f64::from(g.text.y + 0.5 * g.row_h),
    );
    let files = Carry::new(
        "files",
        serde_json::json!(["/p/work/takes/a.wav", "/elsewhere/b.wav"]),
        Proxy::default(),
    );
    let sources = Carry::new("sources", serde_json::json!([1]), Proxy::default());
    assert!(!v.carry_over(&sources, at, &input(&m, 1)));
    assert!(v.carry_over(&files, at, &input(&m, 1)));
    assert_eq!(v.drop_at, Some(5), "the caret drawn between the quotes");
    assert!(fills(&frame(&v, false), Theme::default().selection));
    v.carry_dropped(&files, at, &input(&m, 1));
    v.carry_gone();
    assert_eq!(v.code.text(), "x = 'takes/a.wav\n/elsewhere/b.wav'\n");
    assert!(v.drop_at.is_none());
    let mut clip = Clip::default();
    press(&mut v, &mut clip, CTRL, &[Key::Char('z')]);
    assert_eq!(v.code.text(), "x = ''\n", "one step undoes it");
}
