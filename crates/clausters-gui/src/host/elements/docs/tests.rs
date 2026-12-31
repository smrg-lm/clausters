//! The documentation panel's tests: the books and documents it is given,
//! the pages it goes to, finding, and help on a name.

use super::*;
use crate::host::clipboard::Clip;
use crate::host::widget::element::Mods;

fn panel() -> DocsView {
    let books = serde_json::json!([{
        "prefix": "",
        "title": "The Book",
        "parts": [{"title": null, "chapters": [
            {"title": "Guide", "path": "guide.md", "children": [
                {"title": "Buffers", "path": "buffers.md", "children": []}
            ]},
            {"title": "Reference", "path": "ref.md", "children": []}
        ]}]
    }]);
    let documents = serde_json::json!({
        "guide.md": "# Guide\n\nRead [the buffers](buffers.md#reading) first.\n\nOut: [site](https://example.org).\n",
        "buffers.md": "# Buffers\n\nA buffer holds samples.\n\n## Reading\n\nA buffer is read.\n\n```python\nb = Buffer.read(path)\n```\n",
        "ref.md": "# Reference\n\n## `Buffer.read`\n\nReads a file into a buffer.\n",
    });
    let mut props = Map::new();
    props.insert("books".into(), Value::from(books.to_string()));
    props.insert("documents".into(), documents);
    DocsView::new(&props)
}

fn page(v: &DocsView) -> String {
    v.info()
        .into_iter()
        .find(|(k, _)| k == "page")
        .and_then(|(_, v)| v.as_str().map(str::to_string))
        .unwrap()
}

const RECT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 600.0,
    h: 400.0,
};

fn input(m: &Metrics) -> Input<'_> {
    Input {
        metrics: m,
        indent: 0.0,
        rect: RECT,
        scale: 1.0,
        mods: Mods::default(),
        viewport: (600.0, 400.0),
        clicks: 1,
        time: None,
        header: None,
    }
}

fn keys(v: &mut DocsView, clip: &mut Clip, mods: Mods, keys: &[Key]) {
    for k in keys {
        let mut input = KeyInput {
            mods,
            clipboard: &mut *clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        v.key(k, &mut input);
    }
}

/// The press that lands on the link `href` of the page on screen.
fn on_link(v: &DocsView, href: &str) -> (f64, f64) {
    let m = Metrics::default();
    let g = v.geometry(RECT, 1.0, &m, None);
    let (scroll, laid) = v.settle(&g);
    let (r, _) = laid
        .links
        .iter()
        .find(|(_, h)| h.ends_with(href))
        .expect("the link");
    (
        f64::from(g.text.x + r.x + 1.0),
        f64::from(g.text.y + r.y - scroll + r.h * 0.5),
    )
}

/// **The start page lists the books and their chapters; a chapter opens
/// its document, a link in it another at its heading, back and forward
/// walk them**, and a link out of the documentation is reported.
#[test]
fn pages_are_gone_to_and_back() {
    let m = Metrics::default();
    let mut v = panel();
    assert_eq!(page(&v), "home");
    let at = on_link(&v, "doc:guide.md");
    v.press(at, &input(&m));
    assert_eq!(page(&v), "doc:guide.md");
    let at = on_link(&v, "buffers.md#reading");
    v.press(at, &input(&m));
    assert_eq!(page(&v), "doc:buffers.md#reading");
    let g = v.geometry(RECT, 1.0, &m, None);
    let (scroll, laid) = v.settle(&g);
    // toward the heading, as far as a short page scrolls
    let most = (laid.height - g.text.h * 0.5).max(0.0);
    assert_eq!(
        scroll,
        laid.anchor("reading").unwrap().min(most),
        "at the heading"
    );
    assert!(scroll > 0.0);
    assert!(v.step(-1));
    assert_eq!(page(&v), "doc:guide.md");
    assert!(v.step(1));
    assert_eq!(page(&v), "doc:buffers.md#reading");
    v.step(-1);
    let at = on_link(&v, "https://example.org");
    let Claim::Take(t) = v.press(at, &input(&m)) else {
        panic!("taken")
    };
    let args = t.events.into_messages();
    assert_eq!(
        args[0],
        vec![
            OscType::String("link".into()),
            OscType::String("https://example.org".into())
        ]
    );
    assert_eq!(page(&v), "doc:guide.md", "the panel stays");
}

/// **Ctrl+F finds in the page and Ctrl+Shift+F in every document**: the
/// page's matches counted and stepped through, the search's results listed
/// and one opened, its word found there.
#[test]
fn finding_in_the_page_and_everywhere() {
    let mut v = panel();
    let mut clip = Clip::default();
    v.set("open", &Value::from("buffers.md"));
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    keys(&mut v, &mut clip, ctrl, &[Key::Char('f')]);
    keys(
        &mut v,
        &mut clip,
        Mods::default(),
        &"buffer".chars().map(Key::Char).collect::<Vec<_>>(),
    );
    let m = Metrics::default();
    let mut mesh = clausters_gui_draw::paint::Mesh::new();
    let theme = Theme::default();
    let world = crate::host::world::World::default();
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
    v.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
    assert!(v.match_count() >= 3, "{} in the page", v.match_count());
    assert!(mesh.colors_by_y().any(|(_, c)| c == theme.find_current));
    keys(&mut v, &mut clip, Mods::default(), &[Key::Enter]);
    assert_eq!(v.current, 1);
    keys(
        &mut v,
        &mut clip,
        Mods {
            shift: true,
            ..ctrl
        },
        &[Key::Char('F')],
    );
    assert_eq!(page(&v), "search:buffer");
    let Page::Search { hits, .. } = v.page() else {
        panic!()
    };
    assert!(hits.len() >= 2);
    let first = hits[0].clone();
    let target = format!(
        "{}#{}",
        first.path,
        first.heading.as_deref().map(slugify).unwrap_or_default()
    );
    let at = on_link(&v, &target);
    v.press(at, &input(&m));
    assert!(page(&v).starts_with(&format!("doc:{}", first.path)));
    assert_eq!(v.scope, Scope::Page, "its word found in the page");
}

/// **Help on a name opens the entry that is it**, else what the owner sent
/// with it.
#[test]
fn help_opens_the_entry_or_the_owners_text() {
    let mut v = panel();
    v.set(
        "help",
        &Value::from(r#"{"name": "read", "qualname": "Buffer.read"}"#),
    );
    assert_eq!(page(&v), "doc:ref.md#bufferread");
    v.set(
        "help",
        &Value::from(r#"{"name": "zzz", "text": "Help on zzz.", "source": "pydoc"}"#),
    );
    assert_eq!(page(&v), "text:zzz");
}

/// **Help on a qualified name is about that name**: the entry its full name
/// anchors first, and never a section about some other thing with its last
/// part -- the owner's text instead.
#[test]
fn help_on_a_qualified_name_never_falls_to_its_last_part() {
    let mut v = panel();
    v.set(
        "documents",
        &serde_json::json!({
            "verbs.md": "# Verbs\n\n## play\n\nThe verb, and `verb` said.\n",
            "api.md": "# api\n\n## Stream\n\n<a id=\"pkg.Stream.clock\"></a>\n\n#### clock\n\nIts clock.\n",
        }),
    );
    v.set(
        "help",
        &Value::from(
            r#"{"name": "clock", "qualname": "Stream.clock", "fullname": "pkg.Stream.clock"}"#,
        ),
    );
    assert_eq!(page(&v), "doc:api.md#pkg.Stream.clock");
    v.set(
        "help",
        &Value::from(
            r#"{"name": "play", "qualname": "Stream.play", "fullname": "pkg.Stream.play", "text": "Help on play.", "source": "pydoc"}"#,
        ),
    );
    assert_eq!(page(&v), "text:pkg.Stream.play");
    v.set(
        "help",
        &Value::from(r#"{"name": "verb", "qualname": "verb", "fullname": "pkg.verb", "text": "Help on verb."}"#),
    );
    assert_eq!(
        page(&v),
        "text:pkg.verb",
        "a page that only mentions it is no help"
    );
    v.set(
        "help",
        &Value::from(r#"{"name": "play", "qualname": "play"}"#),
    );
    assert_eq!(page(&v), "doc:verbs.md#play");
}

/// **A code block's copy button copies its code**, through the window's
/// copy.
#[test]
fn a_code_block_is_copied() {
    let m = Metrics::default();
    let mut v = panel();
    v.set("open", &Value::from("buffers.md"));
    let g = v.geometry(RECT, 1.0, &m, None);
    let (scroll, laid) = v.settle(&g);
    let (r, code) = laid.copies[0].clone();
    let at = (
        f64::from(g.text.x + r.x + 1.0),
        f64::from(g.text.y + r.y - scroll + 1.0),
    );
    let Claim::Take(mut t) = v.press(at, &input(&m)) else {
        panic!()
    };
    assert_eq!(t.events.take_command().as_deref(), Some("copy"));
    let mut clip = Clip::default();
    let mut ki = KeyInput {
        mods: Mods::default(),
        clipboard: &mut clip,
        cursor: None,
        range: None,
        now_ms: 0.0,
    };
    v.verb(Verb::Copy, &mut ki);
    assert_eq!(clip.text(), code);
}

/// **A picture a page names is read and drawn at its size**: laid out, the
/// page writes its description and asks for the file under the root its
/// document was read from; read, it lays the picture out at its own size,
/// narrowed to the page; a file that is not a picture keeps its description.
#[test]
fn a_picture_a_page_names_is_read_and_laid_out() {
    let mut props = Map::new();
    props.insert(
        "documents".into(),
        serde_json::json!({
            "book/ch/a.md": "# A\n\n![a dot](../img/dot.png)\n\n![wide](../img/wide.png)\n\n![none](../img/none.png)\n",
        }),
    );
    props.insert(
        "roots".into(),
        serde_json::json!({"book/": "/books/b", "": "/x"}),
    );
    let mut v = DocsView::new(&props);
    v.set("open", &Value::from("book/ch/a.md"));
    let laid = v.laid(300.0, 2.0);
    let pictures = |laid: &Laid| {
        laid.items
            .iter()
            .filter_map(|i| match i {
                Item::Picture { rect, url } => Some((url.clone(), rect.w, rect.h)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(pictures(&laid).is_empty(), "nothing read yet");
    let mut asks = v.wants_files();
    asks.sort_by(|a, b| a.path.cmp(&b.path));
    let paths: Vec<&str> = asks.iter().map(|a| a.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/books/b/img/dot.png",
            "/books/b/img/none.png",
            "/books/b/img/wide.png"
        ]
    );
    assert!(v.wants_files().is_empty(), "asked once");
    let png =
        |w: u32, h: u32| crate::host::png::encode_rgba(w, h, &vec![200; (w * h * 4) as usize]);
    assert!(v.read(asks[0].ticket, Ok(png(10, 6))));
    assert!(v.read(asks[1].ticket, Ok(b"not a picture".to_vec())));
    assert!(v.read(asks[2].ticket, Ok(png(600, 100))));
    assert!(!v.read(asks[2].ticket, Ok(png(1, 1))), "read once");
    let laid = v.laid(300.0, 2.0);
    let shown = pictures(&laid);
    // at the page's scale (its size over the panel's own text size), and
    // narrowed to the page in proportion
    let scale = 2.0 / v.text_size.declared();
    assert_eq!(
        shown[0],
        ("../img/dot.png".into(), 10.0 * scale, 6.0 * scale)
    );
    assert_eq!(shown[1].0, "../img/wide.png");
    assert!((shown[1].1 - 300.0).abs() < 1e-3 && (shown[1].2 - 50.0).abs() < 1e-3);
    assert_eq!(
        shown.len(),
        2,
        "the file that is not a picture keeps its description"
    );
    assert!(
        v.picture_uv("../img/dot.png").is_some(),
        "packed into the sheet"
    );
}

/// **A code block wider than the page scrolls across on its own**: Shift
/// with the wheel over it moves its lines and no further than its longest
/// one, the page stays where it was, and a block that fits does not move.
#[test]
fn a_long_code_line_scrolls_across_its_block() {
    let long = "x = ".to_string() + &"1 + ".repeat(80) + "1";
    let mut props = Map::new();
    props.insert(
        "documents".into(),
        serde_json::json!({
            "a.md": format!("# A\n\n```python\n{long}\n```\n\n```python\nshort = 1\n```\n"),
        }),
    );
    let mut v = DocsView::new(&props);
    v.set("open", &Value::from("a.md"));
    let m = Metrics::default();
    let mut input = input(&m);
    let g = v.geometry(RECT, 1.0, &m, None);
    let (scroll, laid) = v.settle(&g);
    assert_eq!(laid.pans.len(), 2);
    let (wide, fits) = (laid.pans[0], laid.pans[1]);
    assert!(wide.most() > 0.0 && fits.most() == 0.0, "{wide:?} {fits:?}");
    let (left, top) = (g.text.x, g.text.y - scroll);
    let over = |b: &crate::host::graphics::docs::layout::Pan| {
        (
            f64::from(left + b.rect.x + 10.0),
            f64::from(top + b.rect.y + b.rect.h * 0.5),
        )
    };
    input.mods.shift = true;
    assert!(v.wheel(over(&wide), (0.0, -1.0), &input).is_some());
    let moved = v.pan_of(0);
    assert!(moved > 0.0, "it moved across");
    assert_eq!(v.scroll.get(), scroll, "the page stayed");
    for _ in 0..500 {
        v.wheel(over(&wide), (0.0, -1.0), &input);
    }
    assert!(
        (v.pan_of(0) - wide.most()).abs() < 1e-3,
        "no further than its line"
    );
    assert!(v.wheel(over(&fits), (0.0, -1.0), &input).is_none() || v.pan_of(1) == 0.0);
    assert_eq!(v.pan_of(1), 0.0, "a block that fits does not move");
    // a sideways wheel, without Shift, moves it back
    input.mods.shift = false;
    v.wheel(over(&wide), (1.0, 0.0), &input);
    assert!(v.pan_of(0) < wide.most());
}

/// **A code block is used with the mouse as the page is**: its bar's
/// thumb dragged moves it across, its copy button is drawn held while the
/// hand holds it and copies its code, and its text is selected by a drag.
#[test]
fn a_code_block_is_dragged_copied_and_selected_by_the_mouse() {
    use crate::host::graphics::docs::layout::Ink;
    let long = "x = ".to_string() + &"1 + ".repeat(80) + "1";
    let mut props = Map::new();
    props.insert(
        "documents".into(),
        serde_json::json!({ "a.md": format!("# A\n\n```python\n{long}\n```\n") }),
    );
    let mut v = DocsView::new(&props);
    v.set("open", &Value::from("a.md"));
    let m = Metrics::default();
    let input = input(&m);
    let g = v.geometry(RECT, 1.0, &m, None);
    let (scroll, laid) = v.settle(&g);
    let origin = (g.text.x, g.text.y - scroll);
    // the bar's thumb, taken and dragged right
    let bar = laid.pan_bar(0, origin, 0.0, &m).expect("a bar");
    let on_thumb = (
        f64::from(bar.thumb.x + 1.0),
        f64::from(bar.thumb.y + bar.thumb.h * 0.5),
    );
    v.press(on_thumb, &input);
    v.drag((on_thumb.0 + 40.0, on_thumb.1), &input);
    assert!(v.pan_of(0) > 0.0, "the thumb moved it across");
    assert!(v.select.get().is_none(), "and selected nothing");
    v.release(on_thumb, true, &input);
    // the copy button: held while pressed, its code copied
    let (button, code) = laid.copies[0].clone();
    let on_button = (
        f64::from(origin.0 + button.x + 1.0),
        f64::from(origin.1 + button.y + 1.0),
    );
    v.press(on_button, &input);
    assert_eq!(v.copy_held, Some(0));
    assert_ne!(
        super::ink_held(&Default::default(), Ink::Button(0), v.copy_held)[3],
        0.0
    );
    assert_eq!(v.copy.as_deref(), Some(code.as_str()));
    v.release(on_button, true, &input);
    assert_eq!(v.copy_held, None, "at rest again");
    // its text, selected by a drag along its line
    let block = laid.pans[0];
    let line_y = laid
        .items
        .iter()
        .find_map(|i| match i {
            crate::host::graphics::docs::layout::Item::Text { y, text, .. }
                if text.starts_with("x") =>
            {
                Some(*y)
            }
            _ => None,
        })
        .expect("the code's first line");
    let row_y = f64::from(origin.1 + line_y + 2.0);
    let from = (f64::from(origin.0 + block.rect.x + 20.0), row_y);
    v.press(from, &input);
    v.drag((from.0 + 60.0, row_y), &input);
    v.release((from.0 + 60.0, row_y), true, &input);
    let picked = v.selected().expect("a selection");
    assert!(
        !picked.is_empty() && long.contains(picked.trim()),
        "{picked:?}"
    );
}

/// **The header ends in find and the folder**, as the reference's, when
/// its owner names the verb that chooses the folder; a press on it asks
/// for that verb, and with none named there is no button.
#[test]
fn the_folder_button_performs_its_owners_verb() {
    let m = Metrics::default();
    let mut v = panel();
    let tool = |v: &DocsView, verb: &str| {
        let slot = v.geometry(RECT, 1.0, &m, None).strip;
        v.placed(slot, &m).tool(verb)
    };
    assert_eq!(tool(&v, "docs_folder"), None);
    v.set("folder", &Value::from("docs_folder"));
    let (folder, find) = (tool(&v, "docs_folder").unwrap(), tool(&v, "find").unwrap());
    assert_eq!(folder.x + folder.w, RECT.w, "the folder ends the strip");
    assert_eq!(find.x + find.w, folder.x, "find stands before it");
    let at = (f64::from(folder.x + 2.0), f64::from(folder.y + 2.0));
    let Claim::Take(mut t) = v.press(at, &input(&m)) else {
        panic!()
    };
    assert_eq!(t.events.take_command().as_deref(), Some("docs_folder"));
}

/// Where `word` of the page's text stands on screen, just inside its
/// first letter.
fn on_word(v: &DocsView, word: &str) -> (f64, f64) {
    let m = Metrics::default();
    let g = v.geometry(RECT, 1.0, &m, None);
    let (scroll, laid) = v.settle(&g);
    let flow = v.flow(&laid);
    let row = flow
        .rows
        .iter()
        .find(|r| r.text.contains(word))
        .expect("the word");
    let at = row.text.find(word).unwrap();
    (
        f64::from(g.text.x + row.x_of(at) + 1.0),
        f64::from(g.text.y + row.y - scroll + row.h * 0.5),
    )
}

/// The page's selection, copied.
fn copied(v: &mut DocsView) -> String {
    let mut clip = Clip::default();
    let mut ki = KeyInput {
        mods: Mods::default(),
        clipboard: &mut clip,
        cursor: None,
        range: None,
        now_ms: 0.0,
    };
    v.verb(Verb::Copy, &mut ki);
    clip.text().to_string()
}

/// **The page's text selects as text does**: two clicks take a word, three
/// the paragraph, a drag from one paragraph into another takes both with
/// the break between them, and the copy key copies it. The pointer is the
/// I-beam over the text and the arrow beside it.
#[test]
fn the_pages_text_is_selected_and_copied() {
    let m = Metrics::default();
    let mut v = panel();
    v.set("open", &Value::from("buffers.md"));
    let holds = on_word(&v, "holds");
    let twice = Input {
        clicks: 2,
        ..input(&m)
    };
    v.press(holds, &twice);
    v.release(holds, true, &twice);
    assert_eq!(copied(&mut v), "holds");
    let thrice = Input {
        clicks: 3,
        ..input(&m)
    };
    v.press(holds, &thrice);
    v.release(holds, true, &thrice);
    assert_eq!(copied(&mut v), "A buffer holds samples.");
    let from = on_word(&v, "samples");
    let to = on_word(&v, "Reading");
    v.press(from, &input(&m));
    v.drag(to, &input(&m));
    v.release(to, true, &input(&m));
    assert_eq!(v.selected_text().as_deref(), Some("samples.\n"));
    assert_eq!(v.pointer(holds, &input(&m)), Some(Pointer::Text));
    assert_eq!(
        v.pointer((holds.0 + 500.0, holds.1), &input(&m)),
        Some(Pointer::Default),
        "beside the text"
    );
    let mut clip = Clip::default();
    let mut ki = KeyInput {
        mods: Mods::default(),
        clipboard: &mut clip,
        cursor: None,
        range: None,
        now_ms: 0.0,
    };
    v.verb(Verb::SelectAll, &mut ki);
    let all = v.selected_text().unwrap();
    assert!(
        all.starts_with("Buffers\nA buffer holds samples.\nReading\n"),
        "{all:?}"
    );
    assert!(all.ends_with("\nb = Buffer.read(path)"), "{all:?}");
    let button = clausters_gui_draw::font::outline::icon("copy")
        .map_or_else(|| "Copy".to_string(), String::from);
    assert!(!all.contains(&button), "the copy button is not text");
}

/// **A code block's text selects as the prose does**: two clicks on a word
/// of its line take the word, a drag across the line takes what it
/// crosses, and the pointer over it is the I-beam.
#[test]
fn a_code_blocks_text_is_selected_and_copied() {
    let m = Metrics::default();
    let mut v = panel();
    v.set("open", &Value::from("buffers.md"));
    let word = on_word(&v, "path)");
    let twice = Input {
        clicks: 2,
        ..input(&m)
    };
    v.press(word, &twice);
    v.release(word, true, &twice);
    assert_eq!(copied(&mut v), "path");
    assert_eq!(v.pointer(word, &input(&m)), Some(Pointer::Text));
    let from = on_word(&v, "b = ");
    v.press(from, &input(&m));
    v.drag(word, &input(&m));
    v.release(word, true, &input(&m));
    assert_eq!(v.selected_text().as_deref(), Some("b = Buffer.read("));
}

/// **A tool of the strip is drawn held while the hand holds it**, as
/// every button is, and up again at the release.
#[test]
fn a_tool_of_the_strip_is_drawn_held() {
    let m = Metrics::default();
    let theme = Theme::default();
    let world = crate::host::world::World::default();
    let mut v = panel();
    let lit = |v: &DocsView| {
        let mut mesh = clausters_gui_draw::paint::Mesh::new();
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
        v.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
        mesh.colors_by_y().any(|(_, c)| c == theme.toggled)
    };
    assert!(!lit(&v));
    let slot = v.geometry(RECT, 1.0, &m, None).strip;
    let home = v.placed(slot, &m).tool("home").unwrap();
    let at = (
        f64::from(home.x + home.w * 0.5),
        f64::from(home.y + home.h * 0.5),
    );
    v.press(at, &input(&m));
    assert!(lit(&v), "held");
    v.release(at, true, &input(&m));
    assert!(!lit(&v), "up again");
}

/// **A `text_size` set live is the one its def would give**: clamped to the
/// legible range, as every element's is.
#[test]
fn a_live_text_size_is_clamped_as_the_defs() {
    for n in [0.5, 40.0] {
        let from_def =
            DocsView::new(&serde_json::from_str(&format!(r#"{{"text_size":{n}}}"#)).unwrap());
        let mut live = panel();
        assert!(live.set("text_size", &serde_json::json!(n)));
        assert_eq!(live.text_size, from_def.text_size);
    }
}

/// A panel on a page of forty numbered paragraphs that wrap.
fn long_page() -> DocsView {
    let text: String = (0..40)
        .map(|i| format!("para{i} {}\n\n", "and some words after it ".repeat(12)))
        .collect();
    let mut props = Map::new();
    props.insert(
        "documents".into(),
        serde_json::json!({ "a.md": text, "b.md": "# B\n" }),
    );
    let mut v = DocsView::new(&props);
    v.set("open", &Value::from("a.md"));
    v
}

/// The page `v` shows in a panel `w` by `h`: where it is scrolled, and how
/// far down the view paragraph `n` begins.
fn seen_at(v: &DocsView, w: f32, h: f32, n: usize) -> (f32, f32) {
    let m = Metrics::default();
    let g = v.geometry(Rect::new(0.0, 0.0, w, h), 1.0, &m, None);
    let (scroll, laid) = v.settle(&g);
    let flow = v.flow(&laid);
    let start = format!("para{n} ");
    let row = flow.rows.iter().find(|r| r.text.starts_with(&start));
    (scroll, row.expect("the paragraph").y - scroll)
}

/// **A window made wider or narrower keeps the text at the top of its
/// page**, step by step and back to where it began, near the page's end and
/// for a page come back to.
#[test]
fn another_width_keeps_the_text_in_sight() {
    let mut v = long_page();
    let (_, down) = seen_at(&v, 600.0, 400.0, 20);
    v.scroll.set(down);
    let (from, at) = seen_at(&v, 600.0, 400.0, 20);
    assert!(at.abs() < 0.01, "at the top: {at}");
    let widths: Vec<f32> = (0..30).map(|i| 600.0 + 13.0 * i as f32).collect();
    for &w in widths.iter().chain(widths.iter().rev()) {
        let (_, at) = seen_at(&v, w, 400.0 + w * 0.2, 20);
        assert!(at.abs() < 0.01, "at {w}: {at}");
    }
    assert_eq!(seen_at(&v, 600.0, 400.0, 20).0, from);
    // the reader scrolls: that is the place now, a line inside a paragraph
    v.scroll.set(from + 30.0);
    seen_at(&v, 300.0, 400.0, 20);
    assert!((seen_at(&v, 600.0, 400.0, 20).0 - from - 30.0).abs() < 0.01);
    // another page, and back at another width
    v.scroll.set(from);
    seen_at(&v, 600.0, 400.0, 20);
    v.set("open", &Value::from("b.md"));
    let m = Metrics::default();
    v.settle(&v.geometry(Rect::new(0.0, 0.0, 320.0, 400.0), 1.0, &m, None));
    v.step(-1);
    let (_, at) = seen_at(&v, 320.0, 400.0, 20);
    assert!(at.abs() < 0.01, "come back to: {at}");
}

/// **A match is marked as tall as its line**, from over its accents to under
/// its tails, as a selection of it is and as the code view marks one.
#[test]
fn a_match_is_marked_as_tall_as_its_line() {
    let mut v = panel();
    v.set("open", &Value::from("buffers.md"));
    v.find_open = true;
    v.find = "buffer".into();
    let m = Metrics::default();
    let g = v.geometry(RECT, 1.0, &m, None);
    let (_, laid) = v.settle(&g);
    let flow = v.flow(&laid);
    let found = v.matches(&laid);
    assert!(found.len() >= 4, "{found:?}");
    for (r, item) in found {
        let Item::Text { y, size, .. } = &laid.items[item] else {
            panic!()
        };
        let (top, tall) = font::line_band(*y, *size);
        assert!(r.y <= top && r.y + r.h >= top + tall, "{r:?}");
        let row = &flow.rows[flow.row_at(r.y + r.h * 0.5)];
        assert_eq!((r.y, r.h), (row.y, row.h), "a selection's");
    }
}

/// **The way back is offered only when there is one**, in the strip and in
/// its panel's menu alike, and the verb each entry has is the one it performs.
#[test]
fn its_tools_say_what_can_be_done_now() {
    let m = Metrics::default();
    let mut v = panel();
    let live = |v: &DocsView, label: &str| {
        let entries = strip::entries(&v.strip_tools());
        entries.iter().find(|e| e.label == label).unwrap().enabled
    };
    v.go(Page::Home);
    let first = v.pos;
    assert!(live(&v, "Back") == (first > 0) && !live(&v, "Forward"));
    let mut clip = Clip::default();
    let mut command = |v: &mut DocsView, name: &str| {
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        v.command(name, &mut input).is_some()
    };
    let all: Vec<String> = (v.strip_tools().iter())
        .map(|tool| tool.verb.to_string())
        .collect();
    for verb in &all {
        assert!(command(&mut v, verb), "{verb} is its own");
    }
    // a press that finds nothing usable does nothing
    let slot = v.geometry(RECT, 1.0, &m, None).strip;
    let last = v.history.len();
    v.pos = last - 1;
    let forward = v.placed(slot, &m).tool("forward").unwrap();
    v.press(
        (f64::from(forward.x + 3.0), f64::from(forward.y + 3.0)),
        &input(&m),
    );
    assert_eq!((v.pos, v.held_tool), (last - 1, None));
}
