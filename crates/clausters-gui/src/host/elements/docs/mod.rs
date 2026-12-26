//! `docs` -- the documentation: the books a session's packages carry, read
//! as the current editor's documentation panel reads them.
//!
//! The model is [`crate::host::graphics::docs`]: a document read once into
//! blocks, laid out at the panel's width, and searched. What this file adds
//! is the panel: the strip along its top (back, forward, the start page,
//! where the page is, find), the find bar, the page scrolled under them,
//! and the hand on it.
//!
//! **What it reads is given to it.** The owner sets `books` (each book's
//! table of contents) and `documents` (each document's Markdown, by its
//! path), natively and in a page alike, and the panel holds them: so a
//! search across every document and help on a name are answered at once,
//! with nothing asked back. A link out of the documentation is reported
//! (`"link" url`) for the owner to open.
//!
//! **Pages**: the start page lists every book and its chapters; a book's
//! page its whole contents; a document; the results of a search; and a text
//! the owner gave for a name no document has (a session's own help). Back
//! and forward walk them, each kept where it was scrolled.
//!
//! **Finding**: Ctrl+F finds in the page, the matches marked and the
//! current one brought into view; Ctrl+Shift+F searches every document
//! ([`Index`]); and `help` opens the section that is the name asked about,
//! a document named after it, or the section that says it most -- else the
//! text the owner sent with it.

use crate::host::scroll::{self, Notch};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use clausters_core::wire::osc::OscType;
use serde_json::{Map, Value};

use crate::host::elements::text::edit_key;
use crate::host::graphics::controls::{self, ButtonLook};
use crate::host::graphics::docs::index::{Hit, Index, talking_about};
use crate::host::graphics::docs::layout::{
    Ink, Item, Laid, Measured, Place, draw_items_with, lay_with, line_box,
};
use crate::host::graphics::docs::markdown::{Block, Run, parse, pictures, slugify};
use crate::host::graphics::textedit::{self, Caret};
use crate::host::pointer::Pointer;
use crate::host::popup::{Flow, NoteLine, rows_of};
use crate::host::widget::TextSize;
use crate::host::widget::element::{Claim, Ctx, Element, Events, Input, Key, KeyInput, Verb};
use crate::host::widget::parse as props;
use crate::host::widget::size::{Natural, control_box, text_box};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::{Color, Theme};

/// A link to a page the panel writes itself: a book's contents, a document.
const INTERNAL: &str = "clausters-docs:";

/// The most results a search lists.
const MOST: usize = 200;

/// A chapter of a book's contents.
#[derive(Clone, Debug, PartialEq)]
struct Chapter {
    title: String,
    /// Its document; none for a chapter not written yet.
    path: Option<String>,
    children: Vec<Chapter>,
}

/// A book: what its documents' paths start with, its title, its parts.
#[derive(Clone, Debug, PartialEq)]
struct Book {
    prefix: String,
    title: String,
    parts: Vec<(Option<String>, Vec<Chapter>)>,
}

fn chapter(v: &Value) -> Chapter {
    Chapter {
        title: v
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        path: v.get("path").and_then(Value::as_str).map(str::to_string),
        children: v
            .get("children")
            .and_then(Value::as_array)
            .map(|c| c.iter().map(chapter).collect())
            .unwrap_or_default(),
    }
}

fn book(v: &Value) -> Book {
    Book {
        prefix: v
            .get("prefix")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        title: v
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        parts: v
            .get("parts")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .map(|p| {
                        (
                            p.get("title").and_then(Value::as_str).map(str::to_string),
                            p.get("chapters")
                                .and_then(Value::as_array)
                                .map(|c| c.iter().map(chapter).collect())
                                .unwrap_or_default(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// A value that is a structure, or the JSON text of one.
fn structure(v: &Value) -> Option<Value> {
    match v {
        Value::String(s) => serde_json::from_str(s).ok(),
        other => Some(other.clone()),
    }
}

/// One page the panel shows.
#[derive(Clone, Debug, PartialEq)]
enum Page {
    Home,
    Book(String),
    Doc {
        path: String,
        anchor: Option<String>,
    },
    /// A text the owner gave: a session's help for a name.
    Text {
        title: String,
        text: String,
        source: String,
    },
    Search {
        query: String,
        hits: Vec<Hit>,
    },
}

/// A page in the history, and where it was left.
#[derive(Clone, Debug)]
struct Visit {
    page: Page,
    scroll: Option<f32>,
    /// The place in its text that was at the top, for a page come back to at
    /// another width.
    place: Option<Place>,
}

/// What the find bar searches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Page,
    All,
}

/// A part of the strips along the top, for the hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Back,
    Forward,
    Home,
    /// The book on the trail: its contents.
    Book,
    Find,
    /// The documentation folder: the verb its owner names performed.
    Folder,
    Field,
    Previous,
    Next,
    InPage,
    Everywhere,
    Close,
}

/// Where the parts of the panel are.
#[derive(Clone, Debug)]
struct Geometry {
    strip: Rect,
    bar: Option<Rect>,
    page: Rect,
    /// The page's text, inside its margins.
    text: Rect,
    parts: Vec<(Part, Rect)>,
    /// Where the trail is written.
    trail: Rect,
    /// Where the count of matches is written.
    count: Option<Rect>,
    ui: f32,
    size: f32,
}

/// **A page laid out**: which page, at which width and size, with how many
/// pictures read, and the blocks it was laid out from.
#[derive(Clone, Debug)]
struct Kept {
    page: Page,
    width: f32,
    size: f32,
    pictures: u64,
    blocks: Rc<Vec<Block>>,
    laid: Rc<Laid>,
}

/// The documentation panel.
#[derive(Debug, Clone)]
pub struct DocsView {
    text_size: TextSize,
    books: Vec<Book>,
    /// Every document's Markdown, by its path.
    documents: HashMap<String, String>,
    history: Vec<Visit>,
    pos: usize,
    scroll: Cell<f32>,
    /// The scroll bar's thumb a press holds.
    thumb: Option<controls::ThumbGrip>,
    /// The part of the strips a press holds, drawn held until the release.
    pressed: Option<Part>,
    /// **A code block's bar a press holds**: the block, and its thumb.
    pan_thumb: Option<(usize, controls::ThumbGrip)>,
    /// The copy button a press holds, drawn held until the release.
    copy_held: Option<usize>,
    /// A place to be brought to the top once the page is laid out.
    reveal: RefCell<Option<String>>,
    /// The page laid out.
    laid: RefCell<Option<Kept>>,
    /// What the page's words and code measure, which its width does not
    /// change.
    measured: RefCell<Measured>,
    /// **The place in the text the top of the view was put at** when the page
    /// was last laid out again, and where that scrolled it: kept until the
    /// reader scrolls, so a window dragged narrower and wider again ends
    /// where it began instead of a line further at each step.
    place: Cell<Option<(Place, f32)>>,
    /// The search index, built at the first search.
    index: RefCell<Option<Rc<Index>>>,
    find_open: bool,
    /// The verb the header's folder button performs, when its owner
    /// offers a choice of folder (`folder`); no button without one.
    folder: Option<String>,
    scope: Scope,
    find: String,
    caret: Caret,
    /// Whether the find field has the keys.
    find_focus: bool,
    /// The current match of the page's.
    current: usize,
    /// The match to bring into view at the next frame.
    reveal_match: Cell<bool>,
    /// What a press on a copy button left to copy.
    copy: Option<String>,
    /// **Where the documents were read from** (`roots`): the directory of
    /// the documents whose path starts with each prefix, where a picture a
    /// document names is read from.
    roots: Vec<(String, String)>,
    /// **The pictures the pages name**, by the file each is read from.
    pictures: RefCell<HashMap<String, Picture>>,
    /// Moved whenever a picture was read, which lays the page out again.
    pictures_read: Cell<u64>,
    /// The page whose pictures were last looked for: a page shown is read
    /// for its pictures once, when it comes up.
    pictures_of: Option<Page>,
    /// The roots or the documents changed since the page was looked at.
    roots_moved: bool,
    /// **How far each code block of the page is scrolled across**, by its
    /// place among the page's blocks wider than it ([`Laid::pans`]).
    pans: RefCell<HashMap<usize, f32>>,
    /// **What of the page's text is selected**: from where it was started
    /// to where it reaches, as places in the page's text read as one
    /// ([`Flow`]). A page laid out again lets it go.
    select: Cell<Option<(usize, usize)>>,
    /// What the press selected and by what unit, while a drag grows it.
    held: Option<((usize, usize), textedit::Unit)>,
    /// The page's rows read as one text, for the laid page it was read from.
    flow: RefCell<Option<(Rc<Laid>, Rc<Flow>)>>,
}

/// **Where a picture of a page stands.**
#[derive(Clone, Debug)]
enum Picture {
    /// Named by a page laid out, and not asked for yet.
    Wanted,
    /// Asked to be read, under this ticket.
    Asked(u64),
    /// Read and decoded: its key in the sheet of pictures, and its texels,
    /// kept to be packed again when the sheet is.
    Read {
        key: u64,
        width: u32,
        height: u32,
        rgba: Rc<Vec<u8>>,
    },
    /// It could not be read or decoded: its description is written.
    Failed,
}

pub(super) fn build(
    p: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(DocsView::new(p)))
}

impl DocsView {
    fn new(p: &Map<String, Value>) -> DocsView {
        let mut view = DocsView {
            text_size: props::text_size(p),
            books: Vec::new(),
            documents: HashMap::new(),
            history: vec![Visit {
                page: Page::Home,
                scroll: None,
                place: None,
            }],
            pos: 0,
            scroll: Cell::new(0.0),
            thumb: None,
            pressed: None,
            pan_thumb: None,
            copy_held: None,
            reveal: RefCell::new(None),
            laid: RefCell::new(None),
            measured: RefCell::new(Measured::default()),
            place: Cell::new(None),
            index: RefCell::new(None),
            find_open: false,
            folder: None,
            scope: Scope::Page,
            find: String::new(),
            caret: Caret::default(),
            find_focus: false,
            current: 0,
            reveal_match: Cell::new(false),
            copy: None,
            roots: Vec::new(),
            pictures: RefCell::new(HashMap::new()),
            pictures_read: Cell::new(0),
            pictures_of: None,
            roots_moved: false,
            pans: RefCell::new(HashMap::new()),
            select: Cell::new(None),
            held: None,
            flow: RefCell::new(None),
        };
        for (key, value) in p {
            view.set(key, value);
        }
        view
    }
}

/// The link a run of a page the panel writes follows.
fn internal(kind: &str, what: &str) -> Option<String> {
    Some(format!("{INTERNAL}{kind}:{what}"))
}

fn run(text: &str) -> Run {
    Run {
        text: text.to_string(),
        ..Run::default()
    }
}

fn linked(text: &str, link: Option<String>) -> Run {
    Run {
        text: text.replace('`', ""),
        link,
        ..Run::default()
    }
}

/// `rel`, a link written in document `from`, as a path from the books' root.
fn resolve(from: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for seg in rel.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "" | "." => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

impl DocsView {
    fn page(&self) -> &Page {
        &self.history[self.pos].page
    }

    /// Where the page on screen is left, kept in the history.
    fn leave(&mut self) {
        let place = self.standing();
        let visit = &mut self.history[self.pos];
        visit.scroll = Some(self.scroll.get());
        visit.place = place;
    }

    /// **The place in the page's text at the top of the view**: the one it
    /// was last put at, while the reader has not scrolled since, else the one
    /// there. `None` at the page's top, which is its top at any width.
    fn standing(&self) -> Option<Place> {
        let scroll = self.scroll.get();
        if let Some((place, at)) = self.place.get()
            && at == scroll
        {
            return Some(place);
        }
        let kept = self.laid.borrow();
        let kept = kept.as_ref().filter(|k| k.page == *self.page())?;
        (scroll > 0.0).then(|| kept.laid.place_at(scroll)).flatten()
    }

    /// **Going to `page`**: where the page on screen was left is kept, and
    /// what was ahead of it goes.
    fn go(&mut self, page: Page) {
        self.leave();
        self.history.truncate(self.pos + 1);
        if let Page::Doc {
            anchor: Some(a), ..
        } = &page
        {
            self.reveal.replace(Some(a.clone()));
        }
        self.history.push(Visit {
            page,
            scroll: None,
            place: None,
        });
        self.pos = self.history.len() - 1;
        self.scroll.set(0.0);
        self.place.set(None);
        self.current = 0;
        self.reveal_match.set(self.find_open);
    }

    /// One step back (`-1`) or forward (`1`) through the history, each page
    /// where it was left.
    fn step(&mut self, by: isize) -> bool {
        let to = self.pos as isize + by;
        if to < 0 || to as usize >= self.history.len() {
            return false;
        }
        self.leave();
        self.pos = to as usize;
        let visit = &self.history[self.pos];
        let scroll = visit.scroll.unwrap_or(0.0);
        self.scroll.set(scroll);
        self.place.set(visit.place.map(|place| (place, scroll)));
        if visit.scroll.is_none()
            && let Page::Doc {
                anchor: Some(a), ..
            } = &visit.page
        {
            self.reveal.replace(Some(a.clone()));
        }
        true
    }

    /// The book a document belongs to: the one whose prefix it starts with,
    /// else the one with none.
    fn book_of(&self, path: &str) -> Option<&Book> {
        self.books
            .iter()
            .find(|b| !b.prefix.is_empty() && path.starts_with(&b.prefix))
            .or_else(|| self.books.iter().find(|b| b.prefix.is_empty()))
    }

    /// A document's title as its book's contents give it, else its file's.
    fn chapter_title(&self, path: &str) -> String {
        fn find(chapters: &[Chapter], path: &str) -> Option<String> {
            chapters.iter().find_map(|c| {
                (c.path.as_deref() == Some(path))
                    .then(|| c.title.clone())
                    .or_else(|| find(&c.children, path))
            })
        }
        self.books
            .iter()
            .flat_map(|b| &b.parts)
            .find_map(|(_, chapters)| find(chapters, path))
            .unwrap_or_else(|| {
                path.rsplit('/')
                    .next()
                    .unwrap_or(path)
                    .trim_end_matches(".md")
                    .to_string()
            })
            .replace('`', "")
    }

    /// **The trail**: the book the page is in, and where in it.
    fn trail(&self) -> (Option<String>, String) {
        match self.page() {
            Page::Home => (None, "Documentation".into()),
            Page::Book(prefix) => (
                self.books
                    .iter()
                    .find(|b| &b.prefix == prefix)
                    .map(|b| b.title.clone()),
                String::new(),
            ),
            Page::Doc { path, .. } => (
                self.book_of(path).map(|b| b.title.clone()),
                self.chapter_title(path),
            ),
            Page::Text { title, source, .. } => (None, format!("{title} ({source})")),
            Page::Search { query, .. } => (None, format!("Search: \"{query}\"")),
        }
    }

    /// A chapter as a link, or its title alone when it has no page yet.
    fn chapter_run(c: &Chapter) -> Run {
        linked(&c.title, c.path.as_ref().and_then(|p| internal("doc", p)))
    }

    /// **The blocks of the page on screen.**
    fn blocks(&self) -> Vec<Block> {
        let heading = |level: u8, runs: Vec<Run>| Block::Heading {
            level,
            id: slugify(&crate::host::graphics::docs::markdown::plain(&runs)),
            runs,
        };
        match self.page() {
            Page::Home => {
                let mut out = vec![heading(1, vec![run("Documentation")])];
                for b in &self.books {
                    out.push(heading(
                        2,
                        vec![linked(&b.title, internal("book", &b.prefix))],
                    ));
                    for (title, chapters) in &b.parts {
                        if let Some(t) = title {
                            out.push(heading(4, vec![linked(t, None)]));
                        }
                        out.push(Block::List {
                            start: None,
                            items: chapters
                                .iter()
                                .map(|c| vec![Block::Para(vec![Self::chapter_run(c)])])
                                .collect(),
                        });
                    }
                }
                if self.books.is_empty() {
                    out.push(Block::Para(vec![run("No documentation is loaded.")]));
                }
                out
            }
            Page::Book(prefix) => {
                let Some(b) = self.books.iter().find(|b| &b.prefix == prefix) else {
                    return vec![Block::Para(vec![run("No such book.")])];
                };
                fn list(chapters: &[Chapter]) -> Block {
                    Block::List {
                        start: None,
                        items: chapters
                            .iter()
                            .map(|c| {
                                let mut item = vec![Block::Para(vec![DocsView::chapter_run(c)])];
                                if !c.children.is_empty() {
                                    item.push(list(&c.children));
                                }
                                item
                            })
                            .collect(),
                    }
                }
                let mut out = vec![heading(1, vec![linked(&b.title, None)])];
                for (title, chapters) in &b.parts {
                    if let Some(t) = title {
                        out.push(heading(2, vec![linked(t, None)]));
                    }
                    out.push(list(chapters));
                }
                out
            }
            Page::Doc { path, .. } => match self.documents.get(path) {
                Some(source) => parse(source),
                None => vec![Block::Para(vec![run(&format!(
                    "No document {path} is loaded."
                ))])],
            },
            Page::Text { text, .. } => vec![Block::Code {
                lang: String::new(),
                text: text.clone(),
            }],
            Page::Search { query, hits } => {
                let summary = if hits.is_empty() {
                    format!("Nothing in the documentation matches \"{query}\".")
                } else {
                    let n = hits.len();
                    format!(
                        "\"{query}\": {n} {}{}, the most relevant first.",
                        if n == 1 { "section" } else { "sections" },
                        if n >= MOST { " (the first 200)" } else { "" }
                    )
                };
                let mut out = vec![Block::Para(vec![run(&summary)])];
                for h in hits {
                    let book = self
                        .book_of(&h.path)
                        .map(|b| b.title.clone())
                        .unwrap_or_default();
                    let mut title = format!("{book} \u{203A} {}", self.chapter_title(&h.path));
                    if let Some(heading) = &h.heading {
                        title.push_str(&format!(" \u{203A} {heading}"));
                    }
                    let target = match &h.anchor {
                        Some(anchor) => format!("{}#{anchor}", h.path),
                        None => h.path.clone(),
                    };
                    let mut item = vec![Block::Para(vec![Run {
                        strong: true,
                        ..linked(&title, internal("doc", &target))
                    }])];
                    if !h.line.is_empty() {
                        item.push(Block::Quote(vec![Block::Para(vec![run(&h.line)])]));
                    }
                    out.push(Block::List {
                        start: None,
                        items: vec![item],
                    });
                }
                out
            }
        }
    }

    /// **The page laid out** at `width` and `size`, kept while neither nor
    /// the page changes. The same page laid out again keeps the place in its
    /// text the view is at, and how far its code blocks are scrolled across.
    fn laid(&self, width: f32, size: f32) -> Rc<Laid> {
        let read = self.pictures_read.get();
        let blocks = match self.laid.borrow().as_ref() {
            Some(k) if k.page == *self.page() => {
                if k.width == width && k.size == size && k.pictures == read {
                    return k.laid.clone();
                }
                Some(k.blocks.clone())
            }
            _ => None,
        };
        let standing = self.standing();
        // a picture's pixels at the page's scale: its size over the panel's
        // own text size is the display's
        let scale = size / self.text_size.declared().max(0.01);
        let pictures = |url: &str| {
            let file = self.picture_file(url)?;
            let mut pictures = self.pictures.borrow_mut();
            match pictures.entry(file).or_insert(Picture::Wanted) {
                Picture::Read { width, height, .. } => {
                    Some((*width as f32 * scale, *height as f32 * scale))
                }
                _ => None,
            }
        };
        let blocks = blocks.unwrap_or_else(|| {
            // another page: its code blocks start where their lines start,
            // and what the last one measured goes with it
            self.pans.borrow_mut().clear();
            self.measured.replace(Measured::default());
            Rc::new(self.blocks())
        });
        self.select.set(None);
        let mut measured = self.measured.borrow_mut();
        let laid = Rc::new(lay_with(&blocks, width, size, &pictures, &mut measured));
        if let Some(place) = standing
            && let Some(top) = laid.top_of(&place)
        {
            let top = top.max(0.0);
            self.scroll.set(top);
            self.place.set(Some((place, top)));
        }
        *self.laid.borrow_mut() = Some(Kept {
            page: self.page().clone(),
            width,
            size,
            pictures: read,
            blocks,
            laid: laid.clone(),
        });
        laid
    }

    /// **The file a picture the page shown names is read from**: `url`,
    /// written in the document shown, from the root its path starts with
    /// (`roots`). `None` for a picture on the web, on a page that is not a
    /// document, or under no root.
    fn picture_file(&self, url: &str) -> Option<String> {
        if url.contains("://") || url.starts_with("data:") {
            return None;
        }
        let Page::Doc { path, .. } = self.page() else {
            return None;
        };
        let key = if let Some(abs) = url.strip_prefix('/') {
            abs.to_string()
        } else {
            resolve(path, url)
        };
        let (prefix, dir) = self
            .roots
            .iter()
            .filter(|(prefix, _)| key.starts_with(prefix.as_str()))
            .max_by_key(|(prefix, _)| prefix.len())?;
        let rest = &key[prefix.len()..];
        Some(format!("{}/{rest}", dir.trim_end_matches('/')))
    }

    /// Where picture `url` of the page shown is in the sheet of pictures,
    /// packed again where the sheet let it go.
    fn picture_uv(&self, url: &str) -> Option<[f32; 4]> {
        let file = self.picture_file(url)?;
        let pictures = self.pictures.borrow();
        let Some(Picture::Read {
            key,
            width,
            height,
            rgba,
        }) = pictures.get(&file)
        else {
            return None;
        };
        clausters_gui_draw::image::with(|sheet| {
            sheet
                .get(*key)
                .or_else(|| sheet.insert(*key, *width, *height, rgba))
                .map(|placed| placed.uv)
        })
    }

    /// Where the parts are in `rect`, the strip along its top -- or in
    /// `header`, the slot of its window's header, when its window took the
    /// strip as its header ([`crate::host::header`]).
    fn geometry(&self, rect: Rect, scale: f32, m: &Metrics, header: Option<Rect>) -> Geometry {
        let ui = m.text_scale;
        let size = self.text_size.at(m, scale);
        let row = control_box(ui, m);
        let (strip, mut top) = match header {
            Some(slot) => (slot, rect.y),
            None => {
                let strip = Rect::new(rect.x, rect.y, rect.w, row.min(rect.h));
                (strip, strip.y + strip.h)
            }
        };
        // the strip's controls, a line of control centred in it
        let sy = strip.y + ((strip.h - row) * 0.5).max(0.0);
        let mut parts = Vec::new();
        let square = row;
        let mut x = strip.x;
        for part in [Part::Back, Part::Forward, Part::Home] {
            parts.push((part, Rect::new(x, sy, square, row)));
            x += square;
        }
        // find, then the folder at the end, as the reference's header
        let mut end = strip.x + strip.w;
        if self.folder.is_some() {
            end -= square;
            parts.push((Part::Folder, Rect::new(end, sy, square, row)));
        }
        let find = Rect::new(end - square, sy, square, row);
        parts.push((Part::Find, find));
        let (book, _) = self.trail();
        let trail_x = x + m.pad;
        if let Some(b) = &book {
            let w = (font::width(b, ui) + 2.0 * m.pad).min((find.x - trail_x).max(0.0));
            parts.push((Part::Book, Rect::new(trail_x, sy, w, row)));
        }
        let trail = Rect::new(trail_x, sy, (find.x - trail_x - m.pad).max(0.0), row);
        let mut count = None;
        // **The find bar**, as the reference's: `find_h` high, its field and
        // its controls `find_field_h` high in its middle, a gap between them
        let bar = self.find_open.then(|| {
            let bar = Rect::new(
                rect.x,
                top,
                rect.w,
                m.find_h.min((rect.y + rect.h - top).max(0.0)),
            );
            let row = m.find_field_h.min(bar.h);
            let y = bar.y + ((bar.h - row) * 0.5).max(0.0);
            let square = row;
            let gap = m.pad;
            let close = Rect::new(bar.x + bar.w - m.pad - square, y, square, row);
            let all_w = text_box("All documents", ui, m) + m.pad;
            let page_w = text_box("Page", ui, m) + m.pad;
            let mut right = close.x - gap - all_w;
            parts.push((Part::Everywhere, Rect::new(right, y, all_w, row)));
            right -= page_w;
            parts.push((Part::InPage, Rect::new(right, y, page_w, row)));
            right -= gap;
            if self.scope == Scope::Page {
                right -= square;
                parts.push((Part::Next, Rect::new(right, y, square, row)));
                right -= square;
                parts.push((Part::Previous, Rect::new(right, y, square, row)));
                let count_w = text_box("000/000", ui, m);
                right -= count_w;
                count = Some(Rect::new(right, y, count_w, row));
                right -= gap;
            }
            parts.push((Part::Close, close));
            let left = bar.x + m.pad;
            parts.push((
                Part::Field,
                Rect::new(left, y, (right - left).max(1.0), row),
            ));
            top += bar.h;
            bar
        });
        let page = Rect::new(rect.x, top, rect.w, (rect.y + rect.h - top).max(1.0));
        let margin = (font::height(size) / 0.727 * 1.25).round();
        let text = Rect::new(
            page.x + margin,
            page.y + margin * 0.6,
            (page.w - 2.0 * margin).max(1.0),
            (page.h - margin * 0.6).max(1.0),
        );
        Geometry {
            strip,
            bar,
            page,
            text,
            parts,
            trail,
            count,
            ui,
            size,
        }
    }

    /// The scroll kept inside the page, and where it is asked to be: at a
    /// heading or an anchor, or at the current match.
    fn settle(&self, g: &Geometry) -> (f32, Rc<Laid>) {
        let laid = self.laid(g.text.w, g.size);
        let mut s = self.scroll.get();
        if let Some(id) = self.reveal.take()
            && let Some(y) = laid.anchor(&id)
        {
            s = y;
        }
        if self.reveal_match.replace(false)
            && let Some((m, _)) = self.matches(&laid).get(self.current)
        {
            let (top, bottom) = (m.y - g.text.y, m.y + m.h);
            if top < s || bottom > s + g.text.h {
                s = (m.y - g.text.h * 0.4).max(0.0);
            }
        }
        let most = (laid.height - g.text.h * 0.5).max(0.0);
        let kept = s.clamp(0.0, most);
        // a page too short here to stand at its place still knows it
        if let Some((place, at)) = self.place.get()
            && at == s
        {
            self.place.set(Some((place, kept)));
        }
        s = kept;
        self.scroll.set(s);
        (s, laid)
    }

    /// **The scroll bar**, down the page's right edge, where there is more
    /// than is seen.
    fn bar(&self, g: &Geometry, m: &Metrics) -> Option<controls::ScrollBar> {
        let (scroll, laid) = self.settle(g);
        let w = m.scrollbar_w;
        let track = Rect::new(g.page.x + g.page.w - w, g.page.y, w, g.page.h);
        let span = (laid.height - g.text.h * 0.5).max(0.0);
        controls::ScrollBar::new(true, track, g.text.h, span, scroll, m)
    }

    /// **The page's rows read as one text** ([`Flow`]), from `laid`.
    fn flow(&self, laid: &Rc<Laid>) -> Rc<Flow> {
        if let Some((of, flow)) = self.flow.borrow().as_ref()
            && Rc::ptr_eq(of, laid)
        {
            return flow.clone();
        }
        let flow = Rc::new(Flow::of(rows_of(laid)));
        *self.flow.borrow_mut() = Some((laid.clone(), flow.clone()));
        flow
    }

    /// How far row `row` of the page is scrolled across: its code block's.
    fn row_pan(&self, laid: &Laid, row: &NoteLine) -> f32 {
        laid.block_at(row.y)
            .map_or(0.0, |i| self.pan_of(i).clamp(0.0, laid.pans[i].most()))
    }

    /// **The place in the page's text at `at`**: the row it is on, or the
    /// last above it, and the character nearest it there.
    fn text_at(&self, g: &Geometry, at: (f64, f64)) -> (Rc<Flow>, usize) {
        let (scroll, laid) = self.settle(g);
        let flow = self.flow(&laid);
        let row = flow.row_at(at.1 as f32 - g.text.y + scroll);
        let byte = flow.rows.get(row).map_or(0, |r| {
            r.byte_at(at.0 as f32 - g.text.x + self.row_pan(&laid, r))
        });
        let at = flow.offset((row, byte));
        (flow, at)
    }

    /// The text selected, when something is.
    fn selected(&self) -> Option<String> {
        let (a, b) = self.select.get().filter(|(a, b)| a != b)?;
        let laid = self.laid.borrow().as_ref()?.laid.clone();
        let flow = self.flow(&laid);
        flow.text().get(a.min(b)..a.max(b)).map(str::to_string)
    }

    /// How far code block `i` of the page is scrolled across.
    fn pan_of(&self, i: usize) -> f32 {
        self.pans.borrow().get(&i).copied().unwrap_or(0.0)
    }

    /// **Where the find bar's text stands on the page**, as rectangles from
    /// the page's top left: every piece of text that holds it, case aside,
    /// each as tall as its line, as a selection marks it. Beside each, the
    /// item it is in.
    fn matches(&self, laid: &Laid) -> Vec<(Rect, usize)> {
        let sought = self.find.trim().to_lowercase();
        if !self.find_open || self.scope != Scope::Page || sought.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (i, item) in laid.items.iter().enumerate() {
            let Item::Text {
                x,
                y,
                line,
                text,
                family,
                size,
                pan,
                ..
            } = item
            else {
                continue;
            };
            let x = x - pan.map_or(0.0, |i| self.pan_of(i));
            let (top, h) = line_box(*y, *size, *line);
            let lower = text.to_lowercase();
            // only where lowering kept the bytes, so a place is the text's
            if lower.len() != text.len() {
                continue;
            }
            for (at, _) in lower.match_indices(&sought) {
                let from = font::width_in(*family, &text[..at], *size);
                let w = font::width_in(*family, &text[at..at + sought.len()], *size);
                out.push((Rect::new(x + from, top, w, h), i));
            }
        }
        out
    }

    /// The index of every document, built the first time it is asked for.
    fn index(&self) -> Rc<Index> {
        if let Some(i) = self.index.borrow().as_ref() {
            return i.clone();
        }
        let mut docs: Vec<(&str, &str)> = self
            .documents
            .iter()
            .map(|(p, s)| (p.as_str(), s.as_str()))
            .collect();
        docs.sort();
        let index = Rc::new(Index::build(docs));
        *self.index.borrow_mut() = Some(index.clone());
        index
    }

    /// **A search of every document** for the find bar's text.
    fn search_all(&mut self) {
        let query = self.find.trim().to_string();
        if query.is_empty() {
            return;
        }
        let hits = self.index().search(&query, MOST);
        self.go(Page::Search { query, hits });
    }

    /// The find bar opened, on the page or on every document.
    fn open_find(&mut self, scope: Scope) {
        self.find_open = true;
        self.scope = scope;
        self.find_focus = true;
        textedit::select_all(&self.find.clone(), &mut self.caret);
        self.reveal_match.set(true);
        if scope == Scope::All {
            self.search_all();
        }
    }

    /// One step through the page's matches, round past either end.
    fn step_match(&mut self, by: isize, total: usize) {
        if total > 0 {
            self.current = (self.current as isize + by).rem_euclid(total as isize) as usize;
            self.reveal_match.set(true);
        }
    }

    /// The number of the page's matches, laid out as last drawn.
    fn match_count(&self) -> usize {
        self.laid
            .borrow()
            .as_ref()
            .map_or(0, |k| self.matches(&k.laid).len())
    }

    /// **A link followed**: a page the panel writes, a document of the books
    /// (relative to the one on screen), a place in it -- or, out of the
    /// documentation, reported for the owner to open.
    fn follow(&mut self, href: &str) -> Events {
        if let Some(rest) = href.strip_prefix(INTERNAL) {
            if let Some(prefix) = rest.strip_prefix("book:") {
                self.go(Page::Book(prefix.to_string()));
            } else if let Some(target) = rest.strip_prefix("doc:") {
                let (path, anchor) = match target.split_once('#') {
                    Some((p, a)) => (p, Some(a.to_string())),
                    None => (target, None),
                };
                if let Page::Search { query, .. } = self.page() {
                    // from the results, the word searched is found in the page
                    self.find = query.split_whitespace().next().unwrap_or("").to_string();
                    self.scope = Scope::Page;
                }
                self.go(Page::Doc {
                    path: path.to_string(),
                    anchor,
                });
            }
            return Events::none();
        }
        let scheme = href.split_once(':').is_some_and(|(s, _)| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        });
        if scheme {
            return Events::message(vec![
                OscType::String("link".into()),
                OscType::String(href.to_string()),
            ]);
        }
        let (path, anchor) = match href.split_once('#') {
            Some((p, a)) => (p, Some(a.to_string())),
            None => (href, None),
        };
        let from = match self.page() {
            Page::Doc { path, .. } => Some(path.clone()),
            _ => None,
        };
        let path = match (path.is_empty(), &from) {
            (true, Some(f)) => f.clone(),
            (false, Some(f)) => resolve(f, path),
            (_, None) => path.to_string(),
        };
        self.go(Page::Doc { path, anchor });
        Events::none()
    }

    /// **Help on a name**: the entry anchored by its full name (an API
    /// page writes `<a id="module.Class.member">`), the section that is it,
    /// a document named after it, the section that says it most -- or the
    /// text the owner sent.
    ///
    /// A qualified name (`Stream.play`, or one whose full name says its
    /// module) is looked for as itself and never guessed at: a section about
    /// some other `play`, or one that only mentions it, is not help on this
    /// one, and the owner's text is.
    fn help(&mut self, v: &Value) {
        let text_of = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let (name, qualname, fullname) =
            (text_of("name"), text_of("qualname"), text_of("fullname"));
        if name.is_empty() {
            return;
        }
        let term = if qualname.is_empty() {
            &name
        } else {
            &qualname
        };
        let qualified = term.contains('.') || fullname.contains('.');
        let anchored = (!fullname.is_empty())
            .then(|| {
                let tag = format!("<a id=\"{fullname}\">");
                let mut paths: Vec<&String> = self.documents.keys().collect();
                paths.sort();
                paths.into_iter().find(|p| {
                    self.documents[*p]
                        .lines()
                        .any(|l| l.trim_start().starts_with(&tag))
                })
            })
            .flatten();
        let docs: Vec<(&str, &str)> = self
            .documents
            .iter()
            .map(|(p, s)| (p.as_str(), s.as_str()))
            .collect();
        let hits = talking_about(docs.iter().copied(), term);
        let open = |hit: &crate::host::graphics::docs::index::Named| Page::Doc {
            path: hit.path.clone(),
            anchor: hit.anchor.clone(),
        };
        let named_file = || {
            let file = format!("{}.md", term.to_lowercase());
            let mut paths: Vec<&String> = self.documents.keys().collect();
            paths.sort();
            paths
                .into_iter()
                .find(|d| d.to_lowercase().rsplit('/').next() == Some(file.as_str()))
                .map(|path| Page::Doc {
                    path: path.clone(),
                    anchor: None,
                })
        };
        let page = if let Some(path) = anchored {
            Page::Doc {
                path: path.clone(),
                anchor: Some(fullname.clone()),
            }
        } else if let Some(hit) = hits.first().filter(|h| h.named) {
            open(hit)
        } else if let Some(page) = (!qualified).then(named_file).flatten() {
            page
        } else if let Some(hit) = hits.first().filter(|_| !qualified) {
            open(hit)
        } else {
            Page::Text {
                title: if fullname.is_empty() {
                    name.clone()
                } else {
                    fullname
                },
                text: text_of("text"),
                source: text_of("source"),
            }
        };
        self.go(page);
    }

    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        let g = self.geometry(ctx.rect, ctx.scale, ctx.metrics, ctx.header);
        let (scroll, laid) = self.settle(&g);
        let kept = d.mesh.clip();
        let clip = |r: Rect| kept.map_or(r, |k| k.intersect(r));
        // what the strip may draw on: its own rect, and the header's slot
        let strip_clip = ctx.header.map_or(ctx.rect, |h| h.union(ctx.rect));
        {
            let (mesh, m, theme) = d.parts();
            mesh.set_clip(Some(clip(ctx.rect)));
            mesh.rect(ctx.rect, theme.background);
            // the page
            mesh.set_clip(Some(clip(g.page)));
            let (left, top) = (g.text.x, g.text.y - scroll);
            let marks = self.matches(&laid);
            let page = clip(g.page);
            // what is marked goes over the code blocks' grounds and under the
            // letters, cut to its block as they are: the selection, then the
            // matches, as in the code view
            let mut marked = |mesh: &mut clausters_gui_draw::paint::Mesh| {
                let cut = |block: Option<usize>, y: f32, size: f32| {
                    block
                        .and_then(|i| laid.line_cut(i, y, size, (left, top)))
                        .map_or(page, |r| page.intersect(r))
                };
                if let Some((a, b)) = self.select.get().filter(|(a, b)| a != b) {
                    let flow = self.flow(&laid);
                    let fill = clausters_gui_draw::theme::with_alpha(theme.selection, 0.35);
                    for (i, from, to, on) in flow.spans(a, b) {
                        let row = &flow.rows[i];
                        let pan = self.row_pan(&laid, row);
                        let x0 = row.x_of(from);
                        let mut x1 = row.x_of(to);
                        if on && let Some(r) = row.runs.last() {
                            x1 += font::width_in(r.family, " ", r.size);
                        }
                        let size = row.runs.first().map_or(g.size, |r| r.size);
                        mesh.set_clip(Some(cut(laid.block_at(row.y), row.y, size)));
                        mesh.rect(
                            Rect::new(left + x0 - pan, top + row.y, (x1 - x0).max(0.0), row.h),
                            fill,
                        );
                    }
                }
                for (i, (r, item)) in marks.iter().enumerate() {
                    let color = if i == self.current {
                        theme.find_current
                    } else {
                        theme.find_match
                    };
                    if let Some(Item::Text { y, size, pan, .. }) = laid.items.get(*item) {
                        mesh.set_clip(Some(cut(*pan, *y, *size)));
                    }
                    mesh.rect(Rect::new(left + r.x, top + r.y, r.w, r.h), color);
                }
            };
            draw_items_with(
                mesh,
                &laid,
                (left, top),
                g.page,
                |ink| ink_held(theme, ink, self.copy_held),
                &|url| self.picture_uv(url),
                &|i| self.pan_of(i),
                &mut marked,
            );
            // a code block wider than the page says how far across it is
            laid.draw_pan_bars(mesh, (left, top), &|i| self.pan_of(i), m, theme);
            // the scroll bar, where there is more than is seen
            if let Some(bar) = self.bar(&g, m) {
                controls::scroll_thumb(mesh, bar.thumb, m, theme);
            }
            // the strip along the top, or in the window's header, whose
            // ground and line the header draws
            mesh.set_clip(Some(clip(strip_clip)));
            if ctx.header.is_none() {
                mesh.rect(g.strip, theme.status_bar);
                mesh.rect(
                    Rect::new(
                        g.strip.x,
                        g.strip.y + g.strip.h - m.divider_w,
                        g.strip.w,
                        m.divider_w,
                    ),
                    theme.separator,
                );
            }
            let (book, label) = self.trail();
            let ty = g.trail.y + (g.trail.h - font::height(g.ui)) * 0.5;
            let mut x = g.trail.x + m.pad;
            if let Some(b) = &book {
                let w = font::width(b, g.ui);
                font::text_ellipsis(
                    mesh,
                    b,
                    x,
                    ty,
                    (g.trail.w - m.pad).max(0.0),
                    g.ui,
                    theme.text,
                );
                x += w + m.pad;
                if !label.is_empty() {
                    let sep = "\u{203A}";
                    font::text(mesh, sep, x, ty, g.ui, theme.text_dim);
                    x += font::width(sep, g.ui) + m.pad;
                }
            }
            let room = (g.trail.x + g.trail.w - x).max(0.0);
            font::text_ellipsis(mesh, &label, x, ty, room, g.ui, theme.text);
            if let Some(bar) = g.bar {
                mesh.rect(bar, theme.status_bar);
                mesh.rect(
                    Rect::new(bar.x, bar.y + bar.h - m.divider_w, bar.w, m.divider_w),
                    theme.separator,
                );
            }
            if let Some(r) = g.count {
                let total = marks.len();
                let text = if total > 0 {
                    format!("{}/{total}", self.current.min(total - 1) + 1)
                } else if self.find.trim().is_empty() {
                    String::new()
                } else {
                    "0/0".to_string()
                };
                // the specification's count: 12, in tabular figures, so
                // stepping through the matches never moves the arrows' text
                let small = font::em_scale(font::Family::Ui, m.type_xs);
                let w = font::width_in(font::Family::Figures, &text, small);
                font::text_in(
                    mesh,
                    font::Family::Figures,
                    &text,
                    r.x + (r.w - w) * 0.5,
                    r.y + (r.h - font::height(small)) * 0.5,
                    small,
                    theme.text_dim,
                );
            }
        }
        let flat = ButtonLook {
            flat: true,
            ..ButtonLook::default()
        };
        d.mesh.set_clip(Some(clip(strip_clip)));
        for (part, r) in &g.parts {
            let inset = |r: &Rect| {
                let p = (d.m.pad * 0.5).round();
                Rect::new(
                    r.x + p,
                    r.y + p,
                    (r.w - 2.0 * p).max(1.0),
                    (r.h - 2.0 * p).max(1.0),
                )
            };
            match part {
                Part::Back
                | Part::Find
                | Part::Folder
                | Part::Forward
                | Part::Home
                | Part::Previous
                | Part::Next
                | Part::Close => {
                    let (symbol, live) = match part {
                        Part::Back => (
                            controls::icon("arrow-left", font::symbol::LEFT),
                            self.pos > 0,
                        ),
                        Part::Forward => (
                            controls::icon("arrow-right", font::symbol::RIGHT),
                            self.pos + 1 < self.history.len(),
                        ),
                        Part::Home => (controls::icon("house", '\u{2302}'), true),
                        Part::Find => (controls::icon("search", '?'), true),
                        Part::Folder => (controls::icon("folder", '/'), true),
                        Part::Previous => (controls::icon("chevron-up", font::symbol::UP), true),
                        Part::Next => (controls::icon("chevron-down", font::symbol::DOWN), true),
                        _ => (controls::icon("x", font::symbol::CLOSE), true),
                    };
                    if live {
                        let look = ButtonLook {
                            held: self.pressed == Some(*part),
                            ..flat
                        };
                        controls::button(d, None, Some(symbol), inset(r), look, g.ui);
                    } else {
                        let (mesh, _, theme) = d.parts();
                        font::text_centered(
                            mesh,
                            &symbol.to_string(),
                            inset(r),
                            g.ui,
                            theme.text_disabled,
                        );
                    }
                }
                // where to look, as one toggle group of two: drawn once, at
                // its first segment
                Part::InPage => {
                    let all = g
                        .parts
                        .iter()
                        .find(|(p, _)| *p == Part::Everywhere)
                        .map_or(*r, |(_, a)| *a);
                    let (page, all) = (inset(r), inset(&all));
                    let well = Rect::new(
                        page.x.min(all.x),
                        page.y,
                        (page.x + page.w).max(all.x + all.w) - page.x.min(all.x),
                        page.h,
                    );
                    let (mesh, m, theme) = d.parts();
                    crate::host::graphics::choice::draw_segments(
                        mesh,
                        m,
                        theme,
                        well,
                        &[("Page", page), ("All documents", all)],
                        usize::from(self.scope == Scope::All),
                        None,
                        g.ui,
                    );
                }
                Part::Everywhere => {}
                Part::Field => {
                    let caret = (ctx.focused && self.find_focus).then_some(self.caret);
                    let placeholder = match self.scope {
                        Scope::Page => "Find in this page",
                        Scope::All => "Search every document (Enter)",
                    };
                    controls::field_with(
                        d,
                        &self.find,
                        None,
                        *r,
                        g.ui,
                        false,
                        caret,
                        controls::FieldLook {
                            placeholder: Some(placeholder),
                            ..controls::FieldLook::default()
                        },
                    );
                }
                Part::Book => {}
            }
        }
        d.mesh.set_clip(kept);
    }
}

/// The color an ink is drawn in: its theme role.
pub(crate) fn ink_color(theme: &Theme, ink: Ink) -> Color {
    match ink {
        Ink::Text => theme.text,
        Ink::Dim => theme.text_dim,
        Ink::Code(None) => theme.text,
        Ink::Code(Some(kind)) => crate::host::elements::code::role(theme, kind),
        Ink::CodeGround => theme.field,
        Ink::Line => theme.separator,
        // at rest a copy button has no ground of its own
        Ink::Button(_) => [0.0; 4],
    }
}

/// [`ink_color`], with copy button `held` drawn held down, as a button the
/// hand holds is ([`controls::ButtonLook::held`]).
pub(crate) fn ink_held(theme: &Theme, ink: Ink, held: Option<usize>) -> Color {
    match ink {
        Ink::Button(i) if held == Some(i) => theme.toggled,
        ink => ink_color(theme, ink),
    }
}

impl Element for DocsView {
    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "books" => structure(v)
                .and_then(|v| v.as_array().map(|b| b.iter().map(book).collect()))
                .map(|books| {
                    self.books = books;
                    self.laid.replace(None);
                })
                .is_some(),
            "documents" => structure(v)
                .and_then(|v| v.as_object().cloned())
                .map(|docs| {
                    for (path, text) in docs {
                        match text.as_str() {
                            Some(t) => {
                                self.documents.insert(path, t.to_string());
                            }
                            None => {
                                self.documents.remove(&path);
                            }
                        }
                    }
                    self.index.replace(None);
                    self.place.set(None);
                    self.roots_moved = true;
                    self.laid.replace(None);
                })
                .is_some(),
            "roots" => structure(v)
                .and_then(|v| v.as_object().cloned())
                .map(|roots| {
                    self.roots = roots
                        .into_iter()
                        .filter_map(|(prefix, dir)| Some((prefix, dir.as_str()?.to_string())))
                        .collect();
                    self.pictures.borrow_mut().clear();
                    self.roots_moved = true;
                    self.laid.replace(None);
                })
                .is_some(),
            "open" => v
                .as_str()
                .map(|target| {
                    if target.is_empty() {
                        self.go(Page::Home);
                    } else {
                        let (path, anchor) = match target.split_once('#') {
                            Some((p, a)) => (p.to_string(), Some(a.to_string())),
                            None => (target.to_string(), None),
                        };
                        self.go(Page::Doc { path, anchor });
                    }
                })
                .is_some(),
            "help" => structure(v).map(|v| self.help(&v)).is_some(),
            "folder" => {
                self.folder = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
                true
            }
            "text_size" => props::set_size(&mut self.text_size, v),
            "id" | "type" | "name" => true,
            _ => false,
        }
    }

    /// What a set does rather than keeps: going somewhere, asking for help.
    fn writes(&self, key: &str) -> bool {
        matches!(key, "open" | "help")
    }

    fn wants_files(&mut self) -> Vec<crate::host::files::Ask> {
        // the page's pictures, looked for when it comes up rather than when
        // it is first drawn: a window that draws only when it is asked to
        // (headless, checked by a script) has them read by then
        if self.pictures_of.as_ref() != Some(self.page()) || self.roots_moved {
            self.roots_moved = false;
            self.pictures_of = Some(self.page().clone());
            let blocks = self.blocks();
            let files: Vec<String> = pictures(&blocks)
                .into_iter()
                .filter_map(|url| self.picture_file(url))
                .collect();
            let mut held = self.pictures.borrow_mut();
            for file in files {
                held.entry(file).or_insert(Picture::Wanted);
            }
        }
        let mut asks = Vec::new();
        for (path, picture) in self.pictures.borrow_mut().iter_mut() {
            if matches!(picture, Picture::Wanted) {
                let ticket = crate::host::files::ticket();
                *picture = Picture::Asked(ticket);
                asks.push(crate::host::files::Ask {
                    ticket,
                    path: path.clone(),
                });
            }
        }
        asks
    }

    fn read(&mut self, ticket: u64, bytes: Result<Vec<u8>, String>) -> bool {
        use std::hash::{Hash, Hasher};
        let mut pictures = self.pictures.borrow_mut();
        let Some((path, picture)) = pictures
            .iter_mut()
            .find(|(_, p)| matches!(p, Picture::Asked(t) if *t == ticket))
        else {
            return false;
        };
        *picture = match bytes.and_then(|b| crate::host::picture::decode(&b)) {
            Ok((width, height, rgba)) => {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                path.hash(&mut hasher);
                Picture::Read {
                    key: hasher.finish(),
                    width,
                    height,
                    rgba: Rc::new(rgba),
                }
            }
            Err(why) => {
                crate::host::diag::warn!("docs: the picture {path} was not drawn: {why}");
                Picture::Failed
            }
        };
        self.pictures_read.set(self.pictures_read.get() + 1);
        true
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        self.paint(d, ctx);
    }

    fn natural(&self, _m: &Metrics, _scale: f32) -> Natural {
        Natural::default()
    }

    fn value(&self) -> Option<OscType> {
        None
    }

    fn info(&self) -> Vec<(String, Value)> {
        let page = match self.page() {
            Page::Home => "home".to_string(),
            Page::Book(p) => format!("book:{p}"),
            Page::Doc { path, anchor } => match anchor {
                Some(a) => format!("doc:{path}#{a}"),
                None => format!("doc:{path}"),
            },
            Page::Text { title, .. } => format!("text:{title}"),
            Page::Search { query, .. } => format!("search:{query}"),
        };
        let results = match self.page() {
            Page::Search { hits, .. } => hits.len(),
            _ => 0,
        };
        vec![
            ("page".into(), Value::from(page)),
            ("results".into(), Value::from(results)),
            ("found".into(), Value::from(self.match_count())),
            ("documents".into(), Value::from(self.documents.len())),
        ]
    }

    /// Its way back, its start page, where the page is and find: a strip a
    /// window may take as its header.
    fn strip(&self) -> bool {
        true
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn takes_text(&self) -> bool {
        self.find_focus
    }

    /// The page's bar, and the bar of each code block wider than the page.
    fn bars(&self, input: &Input) -> Vec<controls::ScrollBar> {
        let g = self.geometry(input.rect, input.scale, input.metrics, input.header);
        let (scroll, laid) = self.settle(&g);
        let origin = (g.text.x, g.text.y - scroll);
        let blocks = (0..laid.pans.len())
            .filter_map(|i| laid.pan_bar(i, origin, self.pan_of(i), input.metrics));
        self.bar(&g, input.metrics)
            .into_iter()
            .chain(blocks)
            .collect()
    }

    /// **The hand over a link**, which a press follows, and the I-beam over
    /// the page's text and the find field, where a press selects; the arrow
    /// over the header's buttons, a code block's copy button and the page's
    /// empty space (over its bars the host answers it, [`Element::bars`]).
    fn pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        let g = self.geometry(input.rect, input.scale, input.metrics, input.header);
        if let Some(&(part, _)) = g.parts.iter().find(|(_, r)| r.contains(at.0, at.1)) {
            return Some(if part == Part::Field {
                Pointer::Text
            } else {
                Pointer::Default
            });
        }
        if !g.page.contains(at.0, at.1) {
            return Some(Pointer::Default);
        }
        let (scroll, laid) = self.settle(&g);
        let (px, py) = (at.0 as f32 - g.text.x, at.1 as f32 - g.text.y + scroll);
        if laid.copy_at(px, py).is_some() {
            return Some(Pointer::Default);
        }
        if laid.link_at(px, py).is_some() {
            return Some(Pointer::Hand);
        }
        let flow = self.flow(&laid);
        let on_text = flow.rows.iter().any(|r| {
            let dx = px + self.row_pan(&laid, r);
            py >= r.y && py < r.y + r.h && dx >= r.x_of(0) && dx <= r.x_of(r.text.len())
        });
        Some(if on_text {
            Pointer::Text
        } else {
            Pointer::Default
        })
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        let g = self.geometry(input.rect, input.scale, input.metrics, input.header);
        if let Some(&(part, r)) = g.parts.iter().find(|(_, r)| r.contains(at.0, at.1)) {
            self.find_focus = part == Part::Field;
            self.pressed = Some(part);
            match part {
                Part::Back => {
                    self.step(-1);
                }
                Part::Forward => {
                    self.step(1);
                }
                Part::Home => self.go(Page::Home),
                Part::Book => {
                    if let Page::Doc { path, .. } = self.page()
                        && let Some(prefix) = self.book_of(path).map(|b| b.prefix.clone())
                    {
                        self.go(Page::Book(prefix));
                    }
                }
                Part::Find => self.open_find(Scope::Page),
                Part::Folder => {
                    if let Some(verb) = &self.folder {
                        return Claim::events(Events::none().and_command(verb));
                    }
                }
                Part::Field => {
                    let pos = controls::caret_at(
                        r,
                        &self.find,
                        false,
                        g.ui,
                        false,
                        self.caret,
                        at.0,
                        at.1,
                        input.metrics,
                    );
                    self.caret = Caret { pos, anchor: None };
                }
                Part::Previous => self.step_match(-1, self.match_count()),
                Part::Next => self.step_match(1, self.match_count()),
                Part::InPage => {
                    self.scope = Scope::Page;
                    if matches!(self.page(), Page::Search { .. }) {
                        self.step(-1);
                    }
                    self.reveal_match.set(true);
                }
                Part::Everywhere => {
                    self.scope = Scope::All;
                    self.search_all();
                }
                Part::Close => {
                    self.find_open = false;
                    self.find_focus = false;
                }
            }
            return Claim::take();
        }
        self.find_focus = false;
        if !g.page.contains(at.0, at.1) {
            return Claim::take();
        }
        // the scroll bar's: its thumb in hand
        if let Some(bar) = self.bar(&g, input.metrics)
            && let Some((grip, offset)) = bar.press(at, self.scroll.get())
        {
            self.thumb = Some(grip);
            self.scroll.set(offset);
            return Claim::take();
        }
        let (scroll, laid) = self.settle(&g);
        // a code block's bar: its thumb in hand, or a page of it across
        let origin = (g.text.x, g.text.y - scroll);
        if let Some((i, grip, to)) = laid.pan_press(origin, at, &|i| self.pan_of(i), input.metrics)
        {
            self.pans.borrow_mut().insert(i, to);
            self.pan_thumb = Some((i, grip));
            return Claim::take();
        }
        let (px, py) = (at.0 as f32 - g.text.x, at.1 as f32 - g.text.y + scroll);
        if let Some(i) = laid.copy_index_at(px, py) {
            self.copy = Some(laid.copies[i].1.clone());
            self.copy_held = Some(i);
            return Claim::events(Events::none().and_command("copy"));
        }
        if let Some(href) = laid.link_at(px, py).map(str::to_string) {
            return Claim::events(self.follow(&href));
        }
        // **The text selects as text does everywhere**: one click places
        // the start, two take a word, three the paragraph, Shift extends
        // what is selected, and the drag grows it by the same unit.
        let (flow, pos) = self.text_at(&g, at);
        if input.mods.shift
            && input.clicks == 1
            && let Some((anchor, _)) = self.select.get()
        {
            self.held = Some(((anchor, anchor), textedit::Unit::Char));
            self.select.set(Some((anchor, pos)));
            return Claim::take();
        }
        let unit = textedit::Unit::of_clicks(input.clicks);
        let span = textedit::unit_at(flow.text(), pos, unit);
        self.held = Some((span, unit));
        self.select.set(Some(span));
        Claim::take()
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        let g = self.geometry(input.rect, input.scale, input.metrics, input.header);
        if let Some(grip) = self.thumb {
            if let Some(bar) = self.bar(&g, input.metrics) {
                self.scroll.set(bar.drag(grip, at));
            }
            return Events::none();
        }
        if let Some((i, grip)) = self.pan_thumb {
            let (scroll, laid) = self.settle(&g);
            let origin = (g.text.x, g.text.y - scroll);
            if let Some(bar) = laid.pan_bar(i, origin, self.pan_of(i), input.metrics) {
                self.pans.borrow_mut().insert(i, bar.drag(grip, at));
            }
            return Events::none();
        }
        let Some((held, unit)) = self.held else {
            return Events::none();
        };
        // past the top or the bottom, the page comes to the pointer
        let line = font::line_advance(g.size);
        let y = at.1 as f32;
        if y < g.text.y {
            self.scroll.set((self.scroll.get() - line).max(0.0));
        } else if y > g.text.y + g.text.h {
            self.scroll.set(self.scroll.get() + line);
        }
        let (flow, pos) = self.text_at(&g, at);
        let caret = textedit::extend_by(flow.text(), held, pos, unit);
        self.select
            .set(Some((caret.anchor.unwrap_or(caret.pos), caret.pos)));
        Events::none()
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, _input: &Input) -> Events {
        self.thumb = None;
        self.held = None;
        self.pressed = None;
        self.pan_thumb = None;
        self.copy_held = None;
        Events::none()
    }

    fn selected_text(&self) -> Option<String> {
        self.selected()
    }

    fn holds_selection(&self) -> Option<crate::host::widget::element::Holding> {
        Some(crate::host::widget::element::Holding::things(
            self.selected().is_some(),
        ))
    }

    fn wheel(&mut self, at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        let g = self.geometry(input.rect, input.scale, input.metrics, input.header);
        let line = font::line_advance(g.size) * 1.4;
        // **across a code block wider than the page**: a sideways wheel, or
        // Shift with the wheel, over it
        let block = ((input.mods.shift || delta.0.abs() > delta.1.abs()) && !input.mods.ctrl)
            .then(|| {
                let (scroll, laid) = self.settle(&g);
                let (left, top) = (g.text.x, g.text.y - scroll);
                let (x, y) = (f64::from(at.0 as f32), f64::from(at.1 as f32));
                laid.pans
                    .iter()
                    .enumerate()
                    .find(|(_, b)| {
                        b.most() > 0.0
                            && Rect::new(left + b.rect.x, top + b.rect.y, b.rect.w, b.rect.h)
                                .contains(x, y)
                    })
                    .map(|(i, b)| (i, b.most()))
            })
            .flatten();
        // Ctrl+wheel is the size of the text, not a scroll: declined, the
        // window's own zoom takes it.
        let steps = match scroll::notch(delta, input.mods.ctrl, input.mods.shift, block.is_some()) {
            Notch::Zoom => return None,
            Notch::Across(steps) => {
                let (i, most) = block?;
                let before = self.pan_of(i);
                let after = (before - steps as f32 * scroll::NOTCH_LINES * line).clamp(0.0, most);
                self.pans.borrow_mut().insert(i, after);
                return (after != before).then(Events::none);
            }
            Notch::Down(steps) => steps,
        };
        let before = self.scroll.get();
        self.scroll
            .set(before - steps as f32 * scroll::NOTCH_LINES * line);
        let (after, _) = self.settle(&g);
        (after != before).then(Events::none)
    }

    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        let mods = input.mods;
        match key {
            Key::Char(c) if mods.ctrl && !mods.alt && c.eq_ignore_ascii_case(&'f') => {
                self.open_find(if mods.shift { Scope::All } else { Scope::Page });
                return Some(Events::none());
            }
            Key::Left if mods.alt => {
                self.step(-1);
                return Some(Events::none());
            }
            Key::Right if mods.alt => {
                self.step(1);
                return Some(Events::none());
            }
            Key::Escape if self.find_open => {
                self.find_open = false;
                self.find_focus = false;
                return Some(Events::none());
            }
            _ => {}
        }
        if self.find_focus {
            if *key == Key::Enter {
                match self.scope {
                    Scope::All => self.search_all(),
                    Scope::Page => {
                        self.step_match(if mods.shift { -1 } else { 1 }, self.match_count())
                    }
                }
                return Some(Events::none());
            }
            let changed = edit_key(&mut self.find, &mut self.caret, false, key, input)?;
            if changed {
                self.current = 0;
                self.reveal_match.set(true);
            }
            return Some(Events::none());
        }
        // the page as it was last laid out, its width and its text's size
        let (page, size) = self
            .laid
            .borrow()
            .as_ref()
            .map_or((400.0, self.text_size.declared()), |k| (k.width, k.size));
        let page = page.max(1.0);
        let line = font::line_advance(size) * 1.4;
        let s = self.scroll.get();
        let to = match key {
            Key::Up => s - line,
            Key::Down => s + line,
            Key::PageUp => s - page * 0.8,
            Key::PageDown => s + page * 0.8,
            Key::Home => 0.0,
            Key::End => f32::MAX,
            _ => return None,
        };
        self.scroll.set(to.max(0.0));
        Some(Events::none())
    }

    /// The code a copy button was pressed on, or the page's selection, to
    /// the clipboard; Select All selects the page.
    fn verb(&mut self, verb: Verb, input: &mut KeyInput) -> Option<Events> {
        match verb {
            // a code block's copy button, or what is selected of the page
            Verb::Copy => {
                if let Some(text) = self.copy.take().or_else(|| self.selected()) {
                    input.clipboard.set_text(&text);
                }
                Some(Events::none())
            }
            Verb::SelectAll if !self.find_focus => {
                let laid = self.laid.borrow().as_ref().map(|k| k.laid.clone());
                let all = laid.map(|laid| self.flow(&laid).text().len());
                self.select.set(all.map(|n| (0, n)));
                Some(Events::none())
            }
            _ => None,
        }
    }

    /// The panel's commands, for a menu or a verb.
    fn command(&mut self, name: &str, _input: &mut KeyInput) -> Option<Events> {
        match name {
            "find" => self.open_find(Scope::Page),
            "search" => self.open_find(Scope::All),
            "back" => {
                self.step(-1);
            }
            "forward" => {
                self.step(1);
            }
            "home" => self.go(Page::Home),
            _ => return None,
        }
        Some(Events::none())
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests;
