//! `files` -- a directory's entries, to choose a file from.
//!
//! The chooser is drawn by the host, the same in a window and in a page: its
//! rows are a directory listed by the front -- the disk natively, the page's
//! own storage in a tab ([`crate::host::files`]) -- so neither client lists
//! anything. It is the [`Rows`] of a `table` over that listing: a `..` row when
//! there is a directory above (unless its `parent` prop is false, for an
//! owner that goes up by a control of its own), the directories, then the
//! files that pass the `filter`.
//!
//! What the chooser is doing -- the directory, the ask it waits on, an error
//! -- is a [`Chooser`]; this element is that state drawn as rows, with the
//! table's selection, focus and scrolling.
//!
//! What it reports: its **value** is the path of the file selected, so a
//! `text` field bound to it follows the selection, and `"select" <path>...`
//! names every file selected, which reaches the owner whether or not the
//! value is bound; a double click or Enter on a file reports `"pick" <path>`, and on a directory it goes into it, reported
//! as `"path" <directory>`. Those two are what the hand did, so they reach the
//! script whether or not the value is bound elsewhere.
//!
//! Its columns are the name, the size and the date each entry was last
//! changed, in local time ([`crate::host::dates`]). A press on a header
//! orders the entries by that column, the other way on the one it is
//! ordered by, directories first whatever the order, and reports
//! `"sort" <column> <"up"|"down">`; its `sort` prop gives the order, as a
//! `table`'s does. The hidden entries (a name starting with a dot) are left
//! out unless its `show_hidden` prop is on, and a name typed over the rows
//! selects the first that starts with it.
//!
//! **It changes the storage it lists**, as its owner asks (its `change`
//! prop, a [`Change`]): the front carries the change out, the chooser
//! reports `"changed" <why>` (empty when it went well) and lists its
//! directory again. In a page it also says, under its rows, how much of the
//! storage is used of what the browser gives the page.

use crate::host::pointer::Pointer;
use crate::host::scroll::{self, Notch};
use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use crate::host::dates;
use crate::host::files::{self, Ask, Change, ChangeAsk, Chooser, DirEntry, Listing, Order, Usage};
use crate::host::graphics::table::{Column, Row};
use crate::host::widget::element::{Claim, Ctx, Element, Events, HitArea, Input, Key, KeyInput};
use crate::host::widget::size::Natural;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use super::table::{Hit, Rows};

/// The room around a sized column's text, in logical pixels: the pad on
/// either side of a cell and the hairline between columns.
const CELL_PAD: f32 = 16.0;

/// A file chooser: what it is doing ([`Chooser`]) and the rows it is drawn as.
#[derive(Debug, Clone)]
pub struct Files {
    chooser: Chooser,
    /// The `parent` prop: whether a `..` row leads up where there is a
    /// directory above.
    parent: bool,
    /// Whether the rows start with `..`.
    up: bool,
    rows: Rows,
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

fn from_props(props: &Map<String, Value>) -> Files {
    let mut rows = Rows::from_props(props);
    rows.columns = vec![
        Column {
            title: "name".into(),
            w: None,
        },
        // As wide as the widest size it writes, at the text size it is drawn
        // at -- a fixed number cut "70.2 kB" short at the default size.
        Column {
            title: "size".into(),
            w: Some(clausters_gui_draw::font::width("000.0 kB", rows.text_size) + CELL_PAD),
        },
        // and the widest date
        Column {
            title: "modified".into(),
            w: Some(
                dates::WIDEST
                    .iter()
                    .map(|d| clausters_gui_draw::font::width(d, rows.text_size))
                    .fold(0.0, f32::max)
                    + CELL_PAD,
            ),
        },
    ];
    let mut files = Files {
        chooser: Chooser::new(
            props.get("path").and_then(Value::as_str).unwrap_or("."),
            filter_of(props.get("filter")),
        ),
        parent: props
            .get("parent")
            .and_then(crate::host::widget::parse::truthy)
            .unwrap_or(true),
        up: false,
        rows,
    };
    if let Some(on) = props
        .get("show_hidden")
        .and_then(crate::host::widget::parse::truthy)
    {
        files.chooser.set_show_hidden(on);
    }
    files.order(props.get("sort").and_then(Order::read).unwrap_or_default());
    files.refill();
    files
}

/// **The extensions a `filter` names**: a list, or one extension alone --
/// and a list rides `/gui_set` as its JSON, OSC having no list argument, so
/// a string that is a JSON list is that list.
fn filter_of(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(Value::String(one)) => match serde_json::from_str::<Value>(one) {
            Ok(list @ Value::Array(_)) => filter_of(Some(&list)),
            _ => vec![one.clone()],
        },
        _ => Vec::new(),
    }
}

/// **What a page's storage holds**, as the line under the rows says it.
fn usage_text(usage: Usage) -> String {
    format!(
        "{} used of {}",
        size_text(usage.used),
        size_text(usage.quota)
    )
}

/// A size as a reader reads one.
fn size_text(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} kB", b as f64 / (1u64 << 10) as f64),
        b => format!("{b} B"),
    }
}

impl Files {
    /// The height of the line that says the storage's use, under the rows,
    /// where the storage says it: none on the disk.
    fn usage_height(&self, rect_h: f32, scale: f32, m: &Metrics) -> f32 {
        let size = self.rows.text_size * scale;
        if self.chooser.usage().is_none() {
            return 0.0;
        }
        let line = clausters_gui_draw::font::height(size) + 2.0 * m.pad;
        if rect_h > 3.0 * line { line } else { 0.0 }
    }

    /// The rect the rows are drawn in: the placement, less the usage line.
    fn rows_rect(&self, rect: Rect, scale: f32, m: &Metrics) -> Rect {
        let foot = self.usage_height(rect.h, scale, m);
        Rect::new(rect.x, rect.y, rect.w, (rect.h - foot).max(0.0))
    }

    /// `input` with its rect the rows'.
    fn placed<'a>(&self, input: &Input<'a>) -> Input<'a> {
        Input {
            rect: self.rows_rect(input.rect, input.scale, input.metrics),
            ..*input
        }
    }

    /// **Orders the entries by `order`**, its column's header marked.
    fn order(&mut self, order: Order) {
        self.chooser.set_order(order);
        self.rows.sort = Some((order.column(), order.up));
    }

    /// Rebuilds the rows from what the chooser shows; nothing stays selected.
    fn refill(&mut self) {
        self.up = self.parent && self.chooser.up().is_some();
        let now = dates::now();
        let date = |e: &DirEntry| {
            e.modified
                .map(|t| dates::text(t, now, dates::local_offset))
                .unwrap_or_default()
        };
        let mut rows = Vec::new();
        if self.up {
            rows.push(Row {
                cells: vec!["..".into(), String::new(), String::new()],
                ..Row::default()
            });
        }
        rows.extend(self.chooser.shown().iter().map(|e| Row {
            cells: if e.dir {
                vec![format!("{}/", e.name), String::new(), date(e)]
            } else {
                vec![e.name.clone(), size_text(e.size), date(e)]
            },
            ..Row::default()
        }));
        self.rows.replace_rows(rows);
        self.rows.selected.clear();
    }

    /// The entry row `i` stands for, or `None` for the `..` row.
    fn entry(&self, i: usize) -> Option<DirEntry> {
        let k = i.checked_sub(usize::from(self.up))?;
        self.chooser.shown().get(k).map(|e| (*e).clone())
    }

    /// The path of the file selected, if a file is.
    fn selected_file(&self) -> Option<String> {
        let i = *self.rows.selected.last()?;
        self.entry(i)
            .filter(|e| !e.dir)
            .map(|e| files::join(self.chooser.path(), &e.name))
    }

    fn selected_files(&self) -> Vec<OscType> {
        self.rows
            .selected
            .iter()
            .filter_map(|&i| self.entry(i))
            .filter(|e| !e.dir)
            .map(|e| OscType::String(files::join(self.chooser.path(), &e.name)))
            .collect()
    }

    /// **`change` made, and the rows refilled with the entries selected
    /// kept**: what a new order or the hidden entries shown or left out
    /// moves, the hand's selection staying on the same files.
    fn keeping(&mut self, change: impl FnOnce(&mut Self)) {
        let kept: Vec<String> = self
            .rows
            .selected
            .iter()
            .filter_map(|&i| self.entry(i))
            .map(|e| e.name)
            .collect();
        change(self);
        self.refill();
        let up = usize::from(self.up);
        let shown = self.chooser.shown();
        self.rows.selected = shown
            .iter()
            .enumerate()
            .filter(|(_, e)| kept.contains(&e.name))
            .map(|(k, _)| k + up)
            .collect();
    }

    /// **A press on column `column`'s header**: the entries ordered by it,
    /// and the order reported for an owner that keeps it.
    fn sort_by(&mut self, column: usize) -> Events {
        let Some(order) = self.chooser.order().pressed(column) else {
            return Events::none();
        };
        self.keeping(|f| f.order(order));
        Events::none().and_interface(vec![
            OscType::String("sort".into()),
            OscType::Int(order.column() as i32),
            OscType::String(if order.up { "up" } else { "down" }.into()),
        ])
    }

    /// Goes into directory `to`, which is asked for and reported.
    fn go(&mut self, to: String) -> Events {
        self.chooser.go(to.clone());
        self.refill();
        Events::none().and_interface(vec![OscType::String("path".into()), OscType::String(to)])
    }

    /// Acts on row `i`: into a directory, up, or the pick of a file.
    fn open(&mut self, i: usize) -> Events {
        match self.entry(i) {
            None if self.up && i == 0 => match self.chooser.up() {
                Some(up) => self.go(up),
                None => Events::none(),
            },
            Some(e) if e.dir => {
                let to = files::join(self.chooser.path(), &e.name);
                self.go(to)
            }
            Some(e) => {
                let path = files::join(self.chooser.path(), &e.name);
                let picked = if self.rows.multiple {
                    self.selected_files()
                } else {
                    vec![OscType::String(path.clone())]
                };
                Events::value(OscType::String(path)).and_interface(
                    std::iter::once(OscType::String("pick".into()))
                        .chain(picked)
                        .collect(),
                )
            }
            None => Events::none(),
        }
    }

    /// What a selection change reports: the selected file's path as the value,
    /// and every file selected as `"select" path...` -- also choosing one,
    /// since a value bound to a field goes to the field and not to the
    /// owner, which still has to know what is selected (a dialog's rename
    /// and download act on it).
    fn selection(&self) -> Events {
        let events = match self.selected_file().map(OscType::String) {
            Some(value) => Events::value(value),
            None => Events::none(),
        };
        events.and_interface(
            std::iter::once(OscType::String("select".into()))
                .chain(self.selected_files())
                .collect(),
        )
    }
}

impl Element for Files {
    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "path" => match v.as_str() {
                Some(p) => {
                    self.go(p.to_string());
                    true
                }
                None => false,
            },
            "filter" => {
                self.chooser.set_filter(filter_of(Some(v)));
                self.refill();
                true
            }
            "change" => match Change::read(v) {
                Ok(change) => {
                    self.chooser.ask_change(change);
                    true
                }
                Err(why) => {
                    crate::host::diag::warn!("files: {why}");
                    false
                }
            },
            "sort" => match Order::read(v) {
                Some(order) => {
                    self.keeping(|f| f.order(order));
                    true
                }
                None => false,
            },
            "show_hidden" => match crate::host::widget::parse::truthy(v) {
                Some(on) => {
                    self.keeping(|f| f.chooser.set_show_hidden(on));
                    true
                }
                None => false,
            },
            "parent" => match crate::host::widget::parse::truthy(v) {
                Some(on) => {
                    self.parent = on;
                    self.refill();
                    true
                }
                None => false,
            },
            "text_size" | "multiple" => self.rows.set(key, v),
            _ => false,
        }
    }

    /// A change asked for is carried out once and kept nowhere: a window
    /// built again from what it was set to must not do it again.
    fn writes(&self, key: &str) -> bool {
        key == "change"
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        let rect = self.rows_rect(ctx.rect, ctx.scale, ctx.metrics);
        self.rows
            .draw(d, &Ctx { rect, ..*ctx }, self.chooser.placeholder());
        if let (Some(usage), true) = (self.chooser.usage(), rect.h < ctx.rect.h) {
            let size = self.rows.text_size * ctx.scale;
            let (mesh, m, theme) = d.parts();
            clausters_gui_draw::font::text_ellipsis_in(
                mesh,
                clausters_gui_draw::font::Family::Ui,
                &usage_text(usage),
                ctx.rect.x + m.pad,
                rect.y + rect.h + m.pad,
                (ctx.rect.w - 2.0 * m.pad).max(0.0),
                size,
                theme.text_dim,
            );
        }
    }

    fn natural(&self, _m: &Metrics, _scale: f32) -> Natural {
        (None, None)
    }

    fn value(&self) -> Option<OscType> {
        self.selected_file().map(OscType::String)
    }

    fn info(&self) -> Vec<(String, Value)> {
        let mut out = vec![
            ("path".into(), Value::from(self.chooser.path())),
            ("sort".into(), self.chooser.order().to_value()),
            (
                "show_hidden".into(),
                Value::from(self.chooser.shows_hidden()),
            ),
        ];
        if let Some(file) = self.selected_file() {
            out.push(("selected".into(), Value::from(file)));
        }
        if let Some(usage) = self.chooser.usage() {
            out.push(("used".into(), Value::from(usage.used)));
            out.push(("quota".into(), Value::from(usage.quota)));
        }
        out
    }

    fn hit_area(&self, input: &Input) -> HitArea {
        self.rows.hit_area(&self.placed(input))
    }

    fn bars(&self, input: &Input) -> Vec<crate::host::graphics::controls::ScrollBar> {
        self.rows.bars(input)
    }

    /// The arrow: a press picks a row, or sorts by a column.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        let input = &self.placed(input);
        if self.rows.press_bar(at, input) {
            return Claim::take();
        }
        match self.rows.hit(at, input) {
            Some(Hit::Row(i)) => {
                let changed = self.rows.click(i, input.mods, input.clicks);
                if changed.activate.is_some() {
                    return Claim::events(self.open(i));
                }
                Claim::events(if changed.selection {
                    self.selection()
                } else {
                    Events::none()
                })
            }
            Some(Hit::Header(c)) => Claim::events(self.sort_by(c)),
            _ => Claim::take(),
        }
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        let input = &self.placed(input);
        self.rows.drag_bar(at, input);
        Events::none()
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, _input: &Input) -> Events {
        self.rows.release_bar();
        Events::none()
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        let changed = self.rows.key(key, input.mods, input.now_ms)?;
        if let Some(i) = changed.activate {
            return Some(self.open(i));
        }
        Some(if changed.selection {
            self.selection()
        } else {
            Events::none()
        })
    }

    fn wheel(&mut self, _at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        let input = &self.placed(input);
        if !self.rows.scrolls(input) {
            return None;
        }
        // Ctrl and the wheel is the window's text size, never a scroll.
        let Notch::Down(steps) = scroll::notch(delta, input.mods.ctrl, input.mods.shift, false)
        else {
            return None;
        };
        self.rows.wheel(steps, input);
        Some(Events::none())
    }

    fn wants_listing(&mut self) -> Option<Ask> {
        self.chooser.ask()
    }

    fn listed(&mut self, ticket: u64, listing: Result<Listing, String>) -> bool {
        let taken = self.chooser.listed(ticket, listing);
        if taken {
            self.refill();
        }
        taken
    }

    fn wants_change(&mut self) -> Option<ChangeAsk> {
        self.chooser.take_change()
    }

    fn changed(&mut self, ticket: u64, relists: bool) -> bool {
        let taken = self.chooser.changed(ticket, relists);
        if taken && relists {
            self.refill();
        }
        taken
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::Mods;
    use clausters_gui_draw::rect::Rect;

    fn input(m: &Metrics) -> Input<'_> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 300.0, 300.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 400.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    fn chooser(json: &str) -> Files {
        let props: Map<String, Value> = serde_json::from_str(json).unwrap();
        assert!(build(&props, &[]).is_ok());
        from_props(&props)
    }

    fn listing() -> Listing {
        Listing::ordered(
            "/takes".into(),
            vec![
                DirEntry {
                    name: "old".into(),
                    dir: true,
                    size: 0,
                    modified: None,
                },
                DirEntry {
                    name: "kick.wav".into(),
                    dir: false,
                    size: 2048,
                    modified: None,
                },
                DirEntry {
                    name: "notes.txt".into(),
                    dir: false,
                    size: 10,
                    modified: None,
                },
            ],
        )
    }

    fn on_row(f: &Files, m: &Metrics, k: usize) -> (f64, f64) {
        let g = f.rows.geometry(input(m).rect, 1.0, m);
        let r = g.row(k, 0.0);
        ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64)
    }

    /// Answers the chooser's ask with `listing`, as a front does.
    fn answer(f: &mut Files, listing: Result<Listing, String>) -> bool {
        let ask = f.wants_listing().expect("an ask");
        f.listed(ask.ticket, listing)
    }

    #[test]
    fn it_asks_once_and_shows_what_the_listing_resolved() {
        let mut f = chooser(r#"{"path":"takes","filter":["wav"]}"#);
        let ask = f.wants_listing().expect("asked");
        assert_eq!(ask.path, "takes");
        assert_eq!(f.wants_listing(), None, "asked once");
        assert!(
            !f.listed(ask.ticket + 1, Ok(listing())),
            "an answer to another ask"
        );
        assert!(f.listed(ask.ticket, Ok(listing())));
        assert_eq!(f.chooser.path(), "/takes");
        let names: Vec<&str> = f.rows.rows().iter().map(|r| r.cells[0].as_str()).collect();
        assert_eq!(
            names,
            vec!["..", "old/", "kick.wav"],
            "filtered, with the way up"
        );
        assert_eq!(f.rows.rows()[2].cells[1], "2.0 kB");
    }

    /// **With `parent` off there is no `..` row**, for an owner that goes
    /// up by a control of its own; a double click on the first row opens
    /// the first entry.
    #[test]
    fn parent_off_leaves_the_way_up_out() {
        let mut f = chooser(r#"{"path":"takes","filter":["wav"],"parent":false}"#);
        let ask = f.wants_listing().expect("asked");
        assert!(f.listed(ask.ticket, Ok(listing())));
        let names: Vec<&str> = f.rows.rows().iter().map(|r| r.cells[0].as_str()).collect();
        assert_eq!(names, vec!["old/", "kick.wav"]);
        assert_eq!(f.entry(0).map(|e| e.name), Some("old".to_string()));
        assert!(f.set("parent", &Value::from(true)));
        assert_eq!(f.rows.rows()[0].cells[0], "..");
    }

    /// **A folder longer than the chooser says so**: a scroll bar down its
    /// edge, which a press on the track moves to and a drag of the thumb
    /// moves with; one that fits has none.
    #[test]
    fn a_long_folder_has_a_scroll_bar_the_hand_drags() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(listing()));
        assert_eq!(f.rows.scrolled(&input(&m)).1, None, "three rows fit");
        let many = (0..60)
            .map(|i| DirEntry {
                name: format!("take{i:02}.wav"),
                dir: false,
                size: 10,
                modified: None,
            })
            .collect();
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(Listing::ordered("/takes".into(), many)));
        let (scroll, bar) = f.rows.scrolled(&input(&m));
        let (track, thumb) = bar.expect("a bar");
        assert_eq!(scroll, 0.0);
        assert!(thumb.h < track.h && thumb.y == track.y);
        // a press low on the track brings the thumb there and holds it
        let x = f64::from(track.x + track.w * 0.5);
        let low = f64::from(track.y + track.h - 2.0);
        assert!(matches!(f.press((x, low), &input(&m)), Claim::Take(_)));
        let (pressed, _) = f.rows.scrolled(&input(&m));
        assert!(pressed > 0.0, "the list moved down");
        assert_eq!(f.value(), None, "a press on the bar selects nothing");
        // a drag up takes the list back to the top
        f.drag((x, f64::from(track.y) - 400.0), &input(&m));
        assert_eq!(f.rows.scrolled(&input(&m)).0, 0.0);
        f.release((x, 0.0), true, &input(&m));
        f.drag((x, low), &input(&m));
        assert_eq!(
            f.rows.scrolled(&input(&m)).0,
            0.0,
            "let go, it holds no thumb"
        );
    }

    #[test]
    fn a_click_selects_a_file_as_the_value_and_a_double_click_picks_it() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(listing()));
        let e = f.press(on_row(&f, &m, 2), &input(&m));
        let kick = OscType::String("/takes/kick.wav".into());
        // the value, and what is selected for an owner whose value is bound
        assert_eq!(
            e,
            Claim::events(
                Events::value(kick.clone())
                    .and_interface(vec![OscType::String("select".into()), kick.clone()])
            )
        );
        assert_eq!(f.value(), Some(kick));
        let double = Input {
            clicks: 2,
            ..input(&m)
        };
        let Claim::Take(mut take) = f.press(on_row(&f, &m, 2), &double) else {
            panic!("taken");
        };
        assert_eq!(
            take.events.take_interface(),
            vec![vec![
                OscType::String("pick".into()),
                OscType::String("/takes/kick.wav".into())
            ]]
        );
    }

    #[test]
    fn a_double_click_on_a_directory_goes_into_it_and_up_goes_back() {
        let m = Metrics::default();
        let double = Input {
            clicks: 2,
            ..input(&m)
        };
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(listing()));
        let Claim::Take(mut take) = f.press(on_row(&f, &m, 1), &double) else {
            panic!("taken");
        };
        assert_eq!(
            take.events.take_interface()[0][1],
            OscType::String("/takes/old".into())
        );
        let ask = f.wants_listing().expect("the directory gone into");
        assert_eq!(ask.path, "/takes/old");
        f.listed(
            ask.ticket,
            Ok(Listing::ordered("/takes/old".into(), Vec::new())),
        );
        f.press(on_row(&f, &m, 0), &double);
        assert_eq!(f.wants_listing().map(|a| a.path).as_deref(), Some("/takes"));
    }

    /// **Navigation while loading**: the way up is there before the listing
    /// is, and the listing of the directory left behind, coming back after,
    /// neither replaces the rows nor selects anything.
    #[test]
    fn climbing_while_a_directory_is_listed_leaves_its_answer_stale() {
        let m = Metrics::default();
        let double = Input {
            clicks: 2,
            ..input(&m)
        };
        let mut f = chooser(r#"{"path":"/takes/old"}"#);
        let slow = f.wants_listing().unwrap();
        assert_eq!(
            f.rows.rows()[0].cells[0],
            "..",
            "the way up, before the listing"
        );
        f.press(on_row(&f, &m, 0), &double);
        let up = f.wants_listing().unwrap();
        assert_eq!(up.path, "/takes");
        assert!(!f.listed(slow.ticket, Ok(listing())), "stale");
        assert_eq!(f.chooser.path(), "/takes");
        assert_eq!(f.rows.rows().len(), 1, "only the way up while it waits");
        assert!(f.listed(up.ticket, Ok(listing())));
        assert_eq!(f.rows.rows().len(), 4);
    }

    /// **A chooser opened again**: its `path` set again reads the directory
    /// afresh, with nothing selected, and an answer to the ask before it is
    /// stale.
    #[test]
    fn setting_the_path_again_reads_it_afresh_with_nothing_selected() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"takes"}"#);
        answer(&mut f, Ok(listing()));
        f.press(on_row(&f, &m, 2), &input(&m));
        assert!(f.value().is_some());
        let before = f.wants_listing();
        assert_eq!(before, None, "nothing asked while nothing moved");
        assert!(f.set("path", &Value::from("/takes")));
        assert_eq!(f.value(), None, "the selection went with the listing");
        let fresh = f.wants_listing().expect("asked afresh");
        assert!(f.listed(fresh.ticket, Ok(listing())));
        assert_eq!(f.value(), None);
    }

    /// **A filter set over the wire is the list it carries**: `/gui_set`
    /// rides a list as its JSON, and taking that text for one extension
    /// let no file through.
    #[test]
    fn a_filter_carried_as_json_is_its_list() {
        let mut f = chooser(r#"{"path":"takes"}"#);
        assert!(f.set("filter", &Value::from(r#"["wav","flac"]"#)));
        assert_eq!(
            filter_of(Some(&Value::from(r#"["wav","flac"]"#))),
            ["wav", "flac"]
        );
        assert_eq!(filter_of(Some(&Value::from("wav"))), ["wav"]);
        assert!(answer(&mut f, Ok(listing())));
        assert!(f.chooser.shown().iter().any(|e| !e.dir), "a file passes");
    }

    #[test]
    fn a_directory_that_cannot_be_read_says_why() {
        let mut f = chooser(r#"{"path":"/nowhere"}"#);
        assert!(answer(&mut f, Err("/nowhere: not found".into())));
        assert_eq!(f.chooser.placeholder(), Some("/nowhere: not found"));
        assert_eq!(f.rows.rows()[0].cells[0], "..", "the way up is still there");
    }

    /// **A press on a header orders the entries by its column**, the
    /// other way on a second press, the selection kept on its file and the
    /// order reported; a `sort` set gives the order too.
    #[test]
    fn a_header_press_orders_the_entries_and_reports_the_order() {
        let m = Metrics::default();
        let mut f = chooser(r#"{"path":"takes","parent":false}"#);
        answer(&mut f, Ok(listing()));
        let names = |f: &Files| -> Vec<String> {
            f.rows.rows().iter().map(|r| r.cells[0].clone()).collect()
        };
        assert_eq!(names(&f), ["old/", "kick.wav", "notes.txt"]);
        assert_eq!(f.rows.sort, Some((0, true)), "the name's header marked");
        f.rows.click(2, Mods::default(), 1);
        let g = f.rows.geometry(input(&m).rect, 1.0, &m);
        let (x, w) = g.columns[1];
        let at = (
            f64::from(x + w * 0.5),
            f64::from(g.header.y + g.header.h * 0.5),
        );
        let Claim::Take(mut take) = f.press(at, &input(&m)) else {
            panic!("taken");
        };
        assert_eq!(
            take.events.take_interface(),
            vec![vec![
                OscType::String("sort".into()),
                OscType::Int(1),
                OscType::String("down".into())
            ]]
        );
        assert_eq!(
            names(&f),
            ["old/", "kick.wav", "notes.txt"],
            "the largest first"
        );
        assert_eq!(
            f.value(),
            Some(OscType::String("/takes/notes.txt".into())),
            "kept"
        );
        f.press(at, &input(&m));
        assert_eq!(names(&f), ["old/", "notes.txt", "kick.wav"]);
        assert_eq!(f.value(), Some(OscType::String("/takes/notes.txt".into())));
        assert!(f.set("sort", &Value::from(r#"[0,"down"]"#)));
        assert_eq!(names(&f), ["old/", "notes.txt", "kick.wav"]);
        assert_eq!(f.rows.sort, Some((0, false)));
    }

    /// **The hidden entries are shown on asking**, and a date is written
    /// for every entry the storage dated.
    #[test]
    fn hidden_entries_show_on_asking_and_each_entry_has_its_date() {
        let mut f = chooser(r#"{"path":"takes","parent":false}"#);
        let mut l = listing();
        l.entries.push(DirEntry {
            name: ".hum.wav".into(),
            dir: false,
            size: 1,
            modified: Some(crate::host::dates::now() - 60),
        });
        answer(&mut f, Ok(Listing::ordered(l.path, l.entries)));
        assert_eq!(f.rows.rows().len(), 3, "left out");
        assert!(f.set("show_hidden", &Value::from(true)));
        let hum = &f.rows.rows()[1];
        assert_eq!(hum.cells[0], ".hum.wav");
        assert_eq!(
            hum.cells[2].len(),
            5,
            "today, as a time: {:?}",
            hum.cells[2]
        );
        assert_eq!(f.rows.rows()[2].cells[2], "", "an entry with no date");
        let shown = chooser(r#"{"path":"takes","show_hidden":true}"#);
        assert!(shown.chooser.shows_hidden());
    }

    /// **A name typed over the chooser selects the entry it starts**, and
    /// reports it as a click does.
    #[test]
    fn a_name_typed_selects_the_entry_it_starts() {
        let mut f = chooser(r#"{"path":"takes","parent":false}"#);
        answer(&mut f, Ok(listing()));
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut keys = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            now_ms: 0.0,
        };
        let e = f.key(&Key::Char('n'), &mut keys).expect("answered");
        let notes = OscType::String("/takes/notes.txt".into());
        assert_eq!(
            e,
            Events::value(notes.clone())
                .and_interface(vec![OscType::String("select".into()), notes])
        );
    }

    #[test]
    fn the_size_column_holds_the_widest_size_it_writes() {
        let f = chooser(r#"{"path":"takes"}"#);
        let w = f.rows.columns[1].w.unwrap();
        assert!(w > clausters_gui_draw::font::width(&size_text(999 << 10), f.rows.text_size));
    }

    #[test]
    fn multiple_selection_reports_all_paths_and_excludes_directories() {
        let mut f = chooser(r#"{"path":"takes","multiple":true}"#);
        answer(&mut f, Ok(listing()));
        f.rows.click(1, Mods::default(), 1);
        f.rows.click(
            2,
            Mods {
                ctrl: true,
                ..Mods::default()
            },
            1,
        );
        f.rows.click(
            3,
            Mods {
                ctrl: true,
                ..Mods::default()
            },
            1,
        );
        let last = || Events::value(OscType::String("/takes/notes.txt".into()));
        assert_eq!(
            f.selection(),
            last().and_interface(vec![
                OscType::String("select".into()),
                OscType::String("/takes/kick.wav".into()),
                OscType::String("/takes/notes.txt".into())
            ]),
            "the value is the last file, so a bound field follows it"
        );
        assert_eq!(
            f.open(3),
            last().and_interface(vec![
                OscType::String("pick".into()),
                OscType::String("/takes/kick.wav".into()),
                OscType::String("/takes/notes.txt".into())
            ])
        );
    }
}
