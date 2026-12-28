//! `table` -- rows of data: a list, a table and a tree, as one element.
//!
//! What it holds is the rows it was sent, which are open, which are selected
//! and which column the owner says they are ordered by. What a hand does to it
//! is reported in the owner's terms: `"select"` with the indices now selected,
//! `"activate"` on a double click or Enter, `"open"` when a branch folds or
//! unfolds, `"check"` when a row's check is pressed, `"sort"` when a column's
//! header is pressed. Ordering the rows is the
//! owner's -- the host holds no document -- so a header press moves the mark
//! and asks; folding a branch is drawn at once and reported, like a check in a
//! menu, because which branches are open is a prop. A name typed over the
//! rows selects the first whose first cell starts with it, as an open
//! list's letters find an entry (`host::type_ahead`).
//!
//! **Rows an owner lets go are carried** (`carry`): a row pressed and
//! dragged is a carry of the owner's kind holding the selected rows' items
//! (the one pressed alone when it is not selected), which the machine takes
//! to whatever element reads that kind. A press on a row of a selection of
//! several keeps the selection until the hand lets go without dragging, so
//! they can be carried together. **Rows an owner lets be put in order**
//! (`drops`, the kind of carry they take) show the gap a carry over them
//! would land in, and report `"dropped" kind items {"row"}`, the row it
//! lands before (the number of rows for after the last): the order is the
//! owner's to change.
//!
//! **Rows an owner lets be taken out answer Delete** (`deletes`): with the
//! focus on the list its key and its verb are about the rows selected and
//! never about what another view holds, reported as `"delete"` with their
//! indices. The rows go when the owner says so.
//!
//! The rows and their gestures are [`Rows`], which the file chooser
//! ([`super::files`]) is built over too, and a ruler's markers listed
//! ([`super::marker_list`]), which is this widget with `shows` `"markers"`.

use crate::host::keymap::Verb;
use crate::host::menu::{self, Entry};
use crate::host::pointer::Pointer;
use crate::host::scroll::{self, Notch};
use std::cell::{Cell, RefCell};

use serde_json::{Map, Value, json};

use clausters_core::wire::osc::OscType;
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};

use crate::host::graphics::controls;
use crate::host::graphics::table::{self, Column, ColumnW, Geometry, Look, Row};
use crate::host::type_ahead::TypeAhead;
use crate::host::widget::element::{
    Carry, Claim, Ctx, Element, Events, HitArea, Input, Key, KeyInput, Mods, PointTip, Proxy,
};
use crate::host::widget::size::{Natural, label_strip};
use crate::host::widget::{Length, TextSize, parse};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Tint;

/// Why Delete does nothing in a list with no row selected.
const NONE_SELECTED: &str = "nothing is selected in the list";

/// What a press landed on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Hit {
    /// A column's header.
    Header(usize),
    /// A branch's disclosure mark (the row, by index into the rows).
    Disclosure(usize),
    /// A row's check (the row, by index into the rows).
    Check(usize),
    /// A row.
    Row(usize),
}

/// What a gesture on the rows changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Changed {
    pub selection: bool,
    /// A row the hand asked to act on.
    pub activate: Option<usize>,
    /// A branch folded (`false`) or unfolded.
    pub open: Option<(usize, bool)>,
    /// A row's check turned on or off.
    pub check: Option<(usize, bool)>,
}

/// The columns' measures, and what they were measured in.
#[derive(Debug, Clone)]
struct Fits {
    size: f32,
    face: u64,
    widths: Vec<Option<f32>>,
}

/// The rows and the hand's state over them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Rows {
    pub columns: Vec<Column>,
    /// The rows, written through [`Rows::replace_rows`] alone, so the list of
    /// the ones a fold leaves showing is always theirs.
    rows: Vec<Row>,
    /// **The rows a reader sees**, by index into the rows: every one no
    /// folded branch hides ([`table::visible`]). Kept rather than walked for,
    /// because a draw, a press and a key each ask it, and walking the rows
    /// for each made a frame cost the length of the list and not of the
    /// window.
    shown: Vec<usize>,
    /// How wide each column measured by what it holds is, with the size and
    /// the face it was measured in: read by every draw and press, and
    /// measured once for the rows there are.
    fits: RefCell<Option<Fits>>,
    pub selected: Vec<usize>,
    pub multiple: bool,
    pub sort: Option<(usize, bool)>,
    /// **Whether its owner orders the rows by a column** (`sort` given, with a
    /// column or with none yet): else a header is a title and a press on it
    /// does nothing, since a mark would say an order nobody made.
    orders: bool,
    pub text_size: TextSize,
    /// How far the list is scrolled, in pixels. A `Cell` because it is
    /// settled where the list's height is known -- at the draw -- the way an
    /// open list keeps its hovered row in view.
    scroll: Cell<f32>,
    /// A row to bring into view at the next draw, by index into the rows.
    reveal: Cell<Option<usize>>,
    /// Where a Shift range is counted from, by index into the rows.
    anchor: Option<usize>,
    /// The scroll bar's thumb a press holds.
    thumb: Option<controls::ThumbGrip>,
    /// A name typed over the rows, which finds the first that is called so:
    /// by its cell in the first column with a title.
    typed: TypeAhead,
    /// **No name is typed over the rows** (`type_ahead` off): a letter is
    /// left to the window, whose shortcut it may be, and so are `Home` and
    /// `End`, which there go to the start and the end of what it plays.
    unsearched: bool,
}

/// A column off the wire: a title, or `{"title", "w"}`, whose width is a
/// length or `"fit"`.
fn column_of(v: &Value) -> Option<Column> {
    match v {
        Value::String(s) => Some(Column {
            title: s.clone(),
            w: ColumnW::Share,
        }),
        Value::Object(o) => Some(Column {
            title: o
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            w: match o.get("w") {
                Some(Value::String(fit)) if fit == "fit" => ColumnW::Fit,
                w => w
                    .and_then(Length::parse)
                    .map_or(ColumnW::Share, ColumnW::Fixed),
            },
        }),
        _ => None,
    }
}

/// A cell off the wire: a string, or a number written as one.
fn cell_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A row off the wire: its cells, or `{"cells", "depth", "open", "dim",
/// "check", "color"}`.
fn row_of(v: &Value) -> Option<Row> {
    match v {
        Value::Array(cells) => Some(Row {
            cells: cells.iter().map(cell_of).collect(),
            ..Row::default()
        }),
        Value::String(s) => Some(Row {
            cells: vec![s.clone()],
            ..Row::default()
        }),
        Value::Object(o) => Some(Row {
            cells: match o.get("cells") {
                Some(Value::Array(cells)) => cells.iter().map(cell_of).collect(),
                Some(one) => vec![cell_of(one)],
                None => Vec::new(),
            },
            depth: o.get("depth").and_then(Value::as_u64).unwrap_or(0) as u32,
            open: o.get("open").and_then(parse::truthy),
            dim: o.get("dim").and_then(parse::truthy).unwrap_or(false),
            check: o.get("check").and_then(parse::truthy),
            color: o.get("color").and_then(Value::as_str).and_then(Tint::parse),
        }),
        _ => None,
    }
}

/// A list off the wire, or its JSON string (the scalar wire).
fn list_of<T>(v: &Value, each: fn(&Value) -> Option<T>) -> Vec<T> {
    match v {
        Value::Array(items) => items.iter().filter_map(each).collect(),
        Value::String(s) => serde_json::from_str::<Value>(s)
            .ok()
            .filter(Value::is_array)
            .map(|v| list_of(&v, each))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `[column, "up"|"down"]` off the wire.
fn sort_of(v: &Value) -> Option<(usize, bool)> {
    let a = v.as_array()?;
    let c = a.first()?.as_u64()? as usize;
    let up = a.get(1).and_then(Value::as_str) != Some("down");
    Some((c, up))
}

fn row_to_json(r: &Row) -> Value {
    let mut o = Map::new();
    o.insert("cells".into(), Value::from(r.cells.clone()));
    if r.depth > 0 {
        o.insert("depth".into(), Value::from(r.depth));
    }
    if let Some(open) = r.open {
        o.insert("open".into(), Value::from(open));
    }
    if r.dim {
        o.insert("dim".into(), Value::from(true));
    }
    if let Some(check) = r.check {
        o.insert("check".into(), Value::from(check));
    }
    Value::Object(o)
}

impl Rows {
    pub(crate) fn from_props(props: &Map<String, Value>) -> Rows {
        let mut rows = Rows {
            columns: props
                .get("columns")
                .map(|v| list_of(v, column_of))
                .unwrap_or_default(),
            rows: props
                .get("rows")
                .map(|v| list_of(v, row_of))
                .unwrap_or_default(),
            multiple: props
                .get("multiple")
                .and_then(parse::truthy)
                .unwrap_or(false),
            sort: props.get("sort").and_then(sort_of),
            orders: props.contains_key("sort"),
            text_size: parse::text_size(props),
            unsearched: props.get("type_ahead").and_then(parse::truthy) == Some(false),
            ..Rows::default()
        };
        rows.shown = table::visible(&rows.rows);
        table::warn_past_the_wire(rows.rows.len());
        if let Some(v) = props.get("selected") {
            rows.set_selected(v);
            rows.reveal.set(rows.selected.first().copied());
        }
        rows
    }

    /// How many rows a reader sees.
    pub(crate) fn shown_len(&self) -> usize {
        self.shown.len()
    }

    /// The cells of row `i`, by index into the rows.
    pub(crate) fn row_cells(&self, i: usize) -> Option<&[String]> {
        self.rows.get(i).map(|row| row.cells.as_slice())
    }

    /// **What a hand made of the view of `was`, carried**: how far it is
    /// scrolled, and past that only for a row selected since.
    pub(crate) fn carry(&mut self, was: &Rows) {
        self.scroll.set(was.scroll.get());
        if self.selected == was.selected {
            self.reveal.set(was.reveal.get());
        }
    }

    /// Replaces the rows, and with them which are showing.
    pub(crate) fn replace_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        self.shown = table::visible(&self.rows);
        self.fits.take();
    }

    fn set_selected(&mut self, v: &Value) {
        let n = self.rows.len();
        // A list in a def, its JSON text in a `/gui_set` (read as `rows`
        // reads it), or one index.
        let mut picked: Vec<usize> = match v {
            Value::Number(i) => i.as_u64().map(|i| vec![i as usize]).unwrap_or_default(),
            _ => list_of(v, |i| i.as_u64().map(|i| i as usize)),
        };
        picked.retain(|&i| i < n);
        if !self.multiple {
            picked.truncate(1);
        }
        self.selected = picked;
    }

    /// Applies one `/gui_set` key to the rows.
    pub(crate) fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "columns" => {
                self.columns = list_of(v, column_of);
                self.fits.take();
                true
            }
            "rows" => {
                self.replace_rows(list_of(v, row_of));
                let n = self.rows.len();
                table::warn_past_the_wire(n);
                self.selected.retain(|&i| i < n);
                true
            }
            "selected" => {
                self.set_selected(v);
                if let Some(&i) = self.selected.first() {
                    self.reveal.set(Some(i));
                }
                true
            }
            "multiple" => parse::truthy(v).map(|b| self.multiple = b).is_some(),
            "type_ahead" => parse::truthy(v).map(|b| self.unsearched = !b).is_some(),
            "sort" => {
                self.sort = sort_of(v);
                self.orders = true;
                true
            }
            "text_size" => parse::set_size(&mut self.text_size, v),
            _ => false,
        }
    }

    pub(crate) fn info(&self) -> Vec<(String, Value)> {
        vec![
            ("selected".into(), Value::from(self.selected.clone())),
            (
                "rows".into(),
                Value::from(Value::Array(self.rows.iter().map(row_to_json).collect()).to_string()),
            ),
        ]
    }

    pub(crate) fn geometry(&self, rect: Rect, scale: f32, m: &Metrics) -> Geometry {
        let shown = self.shown.len();
        let size = self.text_size.at(m, scale);
        let fits = self.fits(size, m);
        Geometry::new(rect, &self.columns, &fits, shown, size, scale, m)
    }

    /// How wide each column measured by what it holds is, at `size`.
    fn fits(&self, size: f32, m: &Metrics) -> Vec<Option<f32>> {
        let face = clausters_gui_draw::font::generation();
        let mut kept = self.fits.borrow_mut();
        if let Some(fits) = kept.as_ref().filter(|f| f.size == size && f.face == face) {
            return fits.widths.clone();
        }
        let widths: Vec<Option<f32>> = (0..self.columns.len())
            .map(|c| table::measured(&self.columns, &self.rows, c, self.orders, size, m))
            .collect();
        *kept = Some(Fits {
            size,
            face,
            widths: widths.clone(),
        });
        widths
    }

    /// **Where cell `c` of row `i` is drawn**, and the list that cuts it, for
    /// an owner that draws something over a cell: the first one past its row's
    /// place in a tree. `None` for a row no list shows.
    pub(crate) fn cell(
        &self,
        i: usize,
        c: usize,
        rect: Rect,
        scale: f32,
        m: &Metrics,
    ) -> Option<(Rect, Rect)> {
        let g = self.geometry(rect, scale, m);
        let k = self.shown.iter().position(|&s| s == i)?;
        let row = g.row(k, self.scroll.get().clamp(0.0, g.max_scroll()));
        let (x, w) = *g.columns.get(c)?;
        let lead = table::Lead::of(&self.rows);
        let indent = match self.rows.get(i) {
            Some(row) if c == 0 => Geometry::indent(row, lead, self.text_size.at(m, scale), m),
            _ => 0.0,
        };
        Some((Rect::new(x + indent, row.y, w - indent, row.h), g.list))
    }

    /// **The rows on screen**, by index into the rows, in the list placed in
    /// `rect`: what an owner that draws over its cells draws for.
    pub(crate) fn on_screen(&self, rect: Rect, scale: f32, m: &Metrics) -> Vec<usize> {
        let g = self.geometry(rect, scale, m);
        let scroll = self.scroll.get().clamp(0.0, g.max_scroll());
        self.shown[g.on_screen(self.shown.len(), scroll)].to_vec()
    }

    /// Brings row `i` into view at the next draw.
    pub(crate) fn reveal(&self, i: usize) {
        self.reveal.set(Some(i));
    }

    /// The body the press is filtered by.
    pub(crate) fn hit_area(&self, input: &Input) -> HitArea {
        HitArea::Rect(input.rect)
    }

    /// Whether row `i` is a branch that is open.
    pub(crate) fn is_open(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(|row| row.open == Some(true))
    }

    /// What is under `at`.
    pub(crate) fn hit(&self, at: (f64, f64), input: &Input) -> Option<Hit> {
        let g = self.geometry(input.rect, input.scale, input.metrics);
        if let Some(c) = g.header_at(at.0, at.1) {
            return Some(Hit::Header(c));
        }
        let shown = &self.shown;
        let scroll = self.scroll.get().clamp(0.0, g.max_scroll());
        let k = g.row_at(shown.len(), scroll, at.0, at.1)?;
        let i = shown[k];
        let row = &self.rows[i];
        if row.open.is_some() {
            let size = self.text_size.at(input.metrics, input.scale);
            let mark = g.disclosure(g.row(k, scroll), row.depth, size, input.metrics);
            if mark.contains(at.0, at.1) {
                return Some(Hit::Disclosure(i));
            }
        }
        if row.check.is_some() {
            let (size, lead) = (
                self.text_size.at(input.metrics, input.scale),
                table::Lead::of(&self.rows),
            );
            let check = g.check(g.row(k, scroll), row, lead, size, input.metrics);
            if check.contains(at.0, at.1) {
                return Some(Hit::Check(i));
            }
        }
        Some(Hit::Row(i))
    }

    /// **The gap a carry at `at` would land in**, in the order shown: before
    /// the row whose upper half it is over, after the last under them all.
    /// `None` off the list.
    pub(crate) fn gap(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        let g = self.geometry(input.rect, input.scale, input.metrics);
        if !g.list.contains(at.0, at.1) || g.row_h <= 0.0 {
            return None;
        }
        let scroll = self.scroll.get().clamp(0.0, g.max_scroll());
        let y = at.1 as f32 - g.list.y + scroll;
        Some(((y / g.row_h).round().max(0.0) as usize).min(self.shown.len()))
    }

    /// **The row gap `gap` is before**, by index into the rows: their number
    /// for the one after the last.
    pub(crate) fn row_after(&self, gap: usize) -> usize {
        self.shown.get(gap).copied().unwrap_or(self.rows.len())
    }

    /// **The row lit under the pointer at `at`**, in the rows placed in
    /// `input.rect`: what the drawing lights and what the host repaints by
    /// (`Element::lit_part`).
    pub(crate) fn lit(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        let g = self.geometry(input.rect, input.scale, input.metrics);
        let scroll = self.scroll.get().clamp(0.0, g.max_scroll());
        self.row_lit(&g, scroll, at)
    }

    /// **A cell cut by its column says its text whole**, under the pointer.
    pub(crate) fn tip(&self, at: (f64, f64), input: &Input) -> Option<PointTip> {
        let (m, size) = (input.metrics, self.text_size.at(input.metrics, input.scale));
        let g = self.geometry(input.rect, input.scale, m);
        let scroll = self.scroll.get().clamp(0.0, g.max_scroll());
        let k = g.row_at(self.shown.len(), scroll, at.0, at.1)?;
        let i = self.shown[k];
        let c = (g.columns.iter())
            .position(|(x, w)| at.0 >= f64::from(*x) && at.0 < f64::from(*x + *w))?;
        let text = self.rows[i].cells.get(c).filter(|text| !text.is_empty())?;
        let (anchor, _) = self.cell(i, c, input.rect, input.scale, m)?;
        let room = (anchor.w - 2.0 * m.pad).max(0.0);
        (!clausters_gui_draw::font::fits(text, room, size)).then(|| PointTip {
            text: text.clone(),
            anchor,
        })
    }

    fn row_lit(&self, g: &Geometry, scroll: f32, at: (f64, f64)) -> Option<usize> {
        g.row_at(self.shown.len(), scroll, at.0, at.1)
            .map(|k| self.shown[k])
    }

    /// A press on row `i`, with the modifiers and the click count it came with.
    pub(crate) fn click(&mut self, i: usize, mods: Mods, clicks: u32) -> Changed {
        let before = self.selected.clone();
        if self.multiple && mods.ctrl {
            if let Some(at) = self.selected.iter().position(|&s| s == i) {
                self.selected.remove(at);
            } else {
                self.selected.push(i);
                self.selected.sort_unstable();
            }
            self.anchor = Some(i);
        } else if self.multiple && mods.shift && self.anchor.is_some() {
            self.select_range(self.anchor.unwrap_or(i), i);
        } else {
            self.selected = vec![i];
            self.anchor = Some(i);
        }
        Changed {
            selection: self.selected != before,
            activate: (clicks >= 2).then_some(i),
            ..Changed::default()
        }
    }

    /// **Whether a press on row `i` keeps the selection as it is** until
    /// the release: a lone press, with no Ctrl or Shift, on a row of a
    /// selection of several, so that a drag from it carries them all. Let
    /// go where nothing was dragged, it is a click.
    pub(crate) fn press_keeps(&self, i: usize, mods: Mods, clicks: u32) -> bool {
        clicks == 1
            && !mods.ctrl
            && !mods.shift
            && self.selected.len() > 1
            && self.selected.contains(&i)
    }

    /// **The rows shown that a rectangle from `from` to `to` crosses**, in
    /// the rows placed in `input.rect`, by index into the rows: a marquee's
    /// catch over a list, where a row is caught by any part of it.
    pub(crate) fn rows_in(&self, from: (f64, f64), to: (f64, f64), input: &Input) -> Vec<usize> {
        let g = self.geometry(input.rect, input.scale, input.metrics);
        let scroll = self.scroll.get().clamp(0.0, g.max_scroll());
        let (x0, x1) = (from.0.min(to.0) as f32, from.0.max(to.0) as f32);
        let (y0, y1) = (from.1.min(to.1) as f32, from.1.max(to.1) as f32);
        let (top, bottom) = (y0.max(g.list.y), y1.min(g.list.y + g.list.h));
        if x1 < g.list.x || x0 > g.list.x + g.list.w || top > bottom {
            return Vec::new();
        }
        self.shown
            .iter()
            .enumerate()
            .filter(|&(k, _)| {
                let row = g.row(k, scroll);
                row.y <= bottom && row.y + row.h >= top
            })
            .map(|(_, &i)| i)
            .collect()
    }

    /// How many rows there are, shown or folded.
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    /// Selects the visible rows from `a` to `b` (indices into the rows).
    fn select_range(&mut self, a: usize, b: usize) {
        let shown = &self.shown;
        let (pa, pb) = (
            shown.iter().position(|&s| s == a),
            shown.iter().position(|&s| s == b),
        );
        if let (Some(pa), Some(pb)) = (pa, pb) {
            let (lo, hi) = (pa.min(pb), pa.max(pb));
            self.selected = shown[lo..=hi].to_vec();
        }
    }

    /// Folds or unfolds branch `i`; a selected row that folding hides is let go
    /// of, since a selection a reader cannot see is a selection they will act
    /// on by accident.
    pub(crate) fn toggle(&mut self, i: usize) -> Changed {
        let Some(open) = self.rows.get(i).and_then(|r| r.open) else {
            return Changed::default();
        };
        self.rows[i].open = Some(!open);
        self.shown = table::visible(&self.rows);
        let shown = &self.shown;
        let before = self.selected.len();
        self.selected.retain(|s| shown.contains(s));
        Changed {
            selection: self.selected.len() != before,
            open: Some((i, !open)),
            ..Changed::default()
        }
    }

    /// Turns row `i`'s check the other way.
    pub(crate) fn check(&mut self, i: usize) -> Changed {
        let Some(check) = self.rows.get_mut(i).and_then(|r| r.check.as_mut()) else {
            return Changed::default();
        };
        *check = !*check;
        Changed {
            check: Some((i, *check)),
            ..Changed::default()
        }
    }

    /// A key, while the list holds the focus, at `now_ms`. `None` is a key
    /// it does not answer. A letter is a name typed over the rows: the
    /// first row whose first cell starts with it is selected, unless the
    /// list takes no typed names.
    pub(crate) fn key(&mut self, key: &Key, mods: Mods, now_ms: f64) -> Option<Changed> {
        let shown = self.shown.clone();
        if shown.is_empty() {
            return None;
        }
        let current = self
            .selected
            .last()
            .and_then(|s| shown.iter().position(|v| v == s));
        if let Key::Char(c) = key
            && !c.is_whitespace()
            && !mods.ctrl
            && !mods.alt
        {
            if self.unsearched {
                return None;
            }
            let rows = &self.rows;
            // the column the rows are called by: the first with a title,
            // since one with none holds a mark
            let titled = self.columns.iter().position(|c| !c.title.is_empty());
            let named = titled.unwrap_or(0);
            let found = self.typed.find(*c, now_ms, current, shown.len(), |k| {
                rows[shown[k]].cells.get(named).map(String::as_str)
            });
            let Some(k) = found else {
                return Some(Changed::default());
            };
            self.reveal.set(Some(shown[k]));
            return Some(self.click(shown[k], Mods::default(), 1));
        }
        let to = |k: usize| shown[k.min(shown.len() - 1)];
        let target = match key {
            Key::Down => to(current.map_or(0, |k| k + 1)),
            Key::Up => to(current.map_or(0, |k| k.saturating_sub(1))),
            Key::Home | Key::End if self.unsearched => return None,
            Key::Home => shown[0],
            Key::End => shown[shown.len() - 1],
            Key::Enter => {
                return Some(Changed {
                    activate: self.selected.last().copied(),
                    ..Changed::default()
                });
            }
            Key::Right | Key::Left => {
                let i = self.selected.last().copied()?;
                let row = &self.rows[i];
                return match (key, row.open) {
                    (Key::Right, Some(false)) | (Key::Left, Some(true)) => Some(self.toggle(i)),
                    (Key::Left, _) => {
                        let p = table::parent(&self.rows, i)?;
                        Some(self.click(p, Mods::default(), 1))
                    }
                    _ => Some(Changed::default()),
                };
            }
            _ => return None,
        };
        let changed = if self.multiple && mods.shift {
            let before = self.selected.clone();
            let anchor = self.anchor.unwrap_or(target);
            self.select_range(anchor, target);
            Changed {
                selection: self.selected != before,
                ..Changed::default()
            }
        } else {
            self.click(target, Mods::default(), 1)
        };
        self.reveal.set(Some(target));
        Some(changed)
    }

    /// The wheel: a notch of rows ([`Span::wheeled`](crate::host::scroll::Span::wheeled)). Answers
    /// whether the list moved.
    pub(crate) fn wheel(&mut self, steps: f64, input: &Input) -> bool {
        let g = self.geometry(input.rect, input.scale, input.metrics);
        let from = g.span().clamp(self.scroll.get());
        let to = g.span().wheeled(from, steps, g.row_h);
        self.scroll.set(to);
        (to - from).abs() > f32::EPSILON
    }

    /// **The scroll bar**, down the list's right edge, where it holds more
    /// rows than fit: what says there are more, and a hand's way to them.
    fn bar(&self, g: &Geometry, m: &Metrics) -> Option<controls::ScrollBar> {
        let w = m.scrollbar_w.min(g.list.w);
        let track = Rect::new(g.list.x + g.list.w - w, g.list.y, w, g.list.h);
        let scroll = self.scroll.get().clamp(0.0, g.max_scroll());
        controls::ScrollBar::new(true, track, g.list.h, g.max_scroll(), scroll, m)
    }

    /// Its scroll bar, laid out in `input`, where it holds more rows than fit.
    pub(crate) fn bars(&self, input: &Input) -> Vec<controls::ScrollBar> {
        let g = self.geometry(input.rect, input.scale, input.metrics);
        self.bar(&g, input.metrics).into_iter().collect()
    }

    /// **A press on the scroll bar**, which takes its thumb (bringing it to
    /// the pointer first when the press was off it); whether it was there.
    pub(crate) fn press_bar(&mut self, at: (f64, f64), input: &Input) -> bool {
        let g = self.geometry(input.rect, input.scale, input.metrics);
        let Some((grip, offset)) = self
            .bar(&g, input.metrics)
            .and_then(|bar| bar.press(at, self.scroll.get()))
        else {
            return false;
        };
        self.thumb = Some(grip);
        self.scroll.set(offset);
        true
    }

    /// The thumb held dragged to `at`; whether a thumb was held.
    pub(crate) fn drag_bar(&mut self, at: (f64, f64), input: &Input) -> bool {
        let Some(grip) = self.thumb else {
            return false;
        };
        let g = self.geometry(input.rect, input.scale, input.metrics);
        if let Some(bar) = self.bar(&g, input.metrics) {
            self.scroll.set(bar.drag(grip, at));
        }
        true
    }

    /// The thumb let go of.
    pub(crate) fn release_bar(&mut self) {
        self.thumb = None;
    }

    /// Whether the list has more rows than fit, so the wheel is its own.
    pub(crate) fn scrolls(&self, input: &Input) -> bool {
        self.geometry(input.rect, input.scale, input.metrics)
            .max_scroll()
            > 0.0
    }

    /// The events a change reports.
    pub(crate) fn events(&self, changed: &Changed) -> Events {
        let mut msgs: Vec<Vec<OscType>> = Vec::new();
        if let Some((i, open)) = changed.open {
            msgs.push(vec![
                OscType::String("open".into()),
                OscType::Int(i as i32),
                OscType::Int(i32::from(open)),
            ]);
        }
        if let Some((i, on)) = changed.check {
            msgs.push(vec![
                OscType::String("check".into()),
                OscType::Int(i as i32),
                OscType::Int(i32::from(on)),
            ]);
        }
        if changed.selection {
            let mut args = vec![OscType::String("select".into())];
            args.extend(self.selected.iter().map(|&i| OscType::Int(i as i32)));
            msgs.push(args);
        }
        if let Some(i) = changed.activate {
            msgs.push(vec![
                OscType::String("activate".into()),
                OscType::Int(i as i32),
            ]);
        }
        let mut msgs = msgs.into_iter();
        match msgs.next() {
            None => Events::none(),
            Some(first) => msgs.fold(Events::message(first), Events::and),
        }
    }

    pub(crate) fn draw(
        &self,
        d: &mut Draw,
        ctx: &Ctx,
        empty: Option<&str>,
        under: Option<(usize, usize)>,
        gap: Option<usize>,
    ) {
        let g = self.geometry(ctx.rect, ctx.scale, ctx.metrics);
        let shown = &self.shown;
        let mut scroll = self.scroll.get().clamp(0.0, g.max_scroll());
        if let Some(i) = self.reveal.take()
            && let Some(k) = shown.iter().position(|&s| s == i)
        {
            scroll = g.reveal(k, scroll);
        }
        self.scroll.set(scroll);
        let hover = ctx
            .hovered
            .then_some(ctx.world.cursor)
            .flatten()
            .and_then(|at| self.row_lit(&g, scroll, at));
        table::draw(
            d,
            &g,
            &Look {
                columns: &self.columns,
                rows: &self.rows,
                shown,
                selected: &self.selected,
                hover,
                sort: self.sort,
                scroll,
                size: self.text_size.at(ctx.metrics, ctx.scale),
                empty,
                under,
                gap,
            },
        );
        if let Some(bar) = self.bar(&g, ctx.metrics) {
            let (mesh, m, theme) = d.parts();
            controls::scroll_thumb(mesh, bar.thumb, m, theme);
        }
    }
}

/// **What the rows give when they are dragged**: a carry of `kind`, each
/// row's item from `items` (the row's index where there are none), shown by
/// `icon` and the cell of column `name`. The `carry` prop's object, read
/// whole; anything else is no carry.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
struct Carrying {
    kind: String,
    #[serde(default)]
    items: Vec<Value>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    name: usize,
}

/// The `carry` prop, or no carry.
fn carrying_of(v: &Value) -> Option<Carrying> {
    serde_json::from_value(v.clone()).ok()
}

/// **A row pressed**, until the hand drags it or lets go: where, and whether
/// the click's selection waits for the release (a press on a row of a
/// selection of several, which a drag carries whole).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pressed {
    row: usize,
    from: (f64, f64),
    waits: bool,
}

/// A list, a table or a tree.
#[derive(Debug, Clone)]
pub struct Table {
    rows: Rows,
    label: Option<String>,
    /// **As tall as its rows** (`fit`), rather than as tall as its cell:
    /// a list of a few fields, a property sheet, stands in a column as
    /// long as what it lists.
    fit: bool,
    /// The `lines` prop: how many rows tall it is, or no less than them where
    /// it also fits.
    lines: Option<f64>,
    carry: Option<Carrying>,
    pressed: Option<Pressed>,
    /// **The kind of carry its rows take between them** (`drops`).
    drops: Option<String>,
    /// The gap the carry over it would land in.
    gap: Option<usize>,
    /// **The owner's menu over a row** (the `item_menu` prop): its verbs over
    /// the rows selected. Empty for a table whose rows open none.
    item_menu: Vec<Entry>,
    /// **The owner's menu over the list itself** (the `list_menu` prop): what
    /// is done with no row in particular, over its header and the space no
    /// row takes.
    list_menu: Vec<Entry>,
    /// **Whether Delete is about its rows** (the `deletes` prop) while it holds
    /// the focus.
    deletes: bool,
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    // the markers of a ruler are rows of its own to say
    if let Some(list) = super::marker_list::of_props(props) {
        return Ok(Box::new(list));
    }
    Ok(Box::new(Table::of_props(props)))
}

impl Table {
    /// The table a def's `props` state.
    fn of_props(props: &Map<String, Value>) -> Table {
        Table {
            rows: Rows::from_props(props),
            label: parse::label(props),
            fit: props.get("fit").and_then(parse::truthy).unwrap_or(false),
            lines: props.get("lines").and_then(parse::line_count),
            carry: props.get("carry").and_then(carrying_of),
            pressed: None,
            drops: props
                .get("drops")
                .and_then(Value::as_str)
                .map(str::to_string),
            gap: None,
            item_menu: props.get("item_menu").map(menu::parse).unwrap_or_default(),
            list_menu: props.get("list_menu").map(menu::parse).unwrap_or_default(),
            deletes: (props.get("deletes").and_then(parse::truthy)).unwrap_or(false),
        }
    }

    /// How tall its label, its header and `lines` rows are.
    fn tall(&self, lines: f64, m: &Metrics, scale: f32) -> f32 {
        let size = self.rows.text_size.at(m, scale);
        let row = table::row_h(size, m);
        let header = if self.rows.columns.iter().any(|c| !c.title.is_empty()) {
            row
        } else {
            0.0
        };
        label_strip(self.label.is_some(), size, m) + header + lines as f32 * row
    }

    /// The cell under the label strip, which is what the rows are placed in.
    fn under_label(&self, rect: Rect, scale: f32, m: &Metrics) -> Rect {
        let size = self.rows.text_size.at(m, scale);
        let strip = controls::label_height(rect.h, self.label.is_some(), size, m);
        Rect::new(rect.x, rect.y + strip, rect.w, (rect.h - strip).max(0.0))
    }

    fn placed<'a>(&self, input: &Input<'a>) -> Input<'a> {
        Input {
            rect: self.under_label(input.rect, input.scale, input.metrics),
            ..*input
        }
    }

    /// **The carry of the rows a drag from row `row` takes**: the selected
    /// ones when it is one of them, else that one alone.
    fn carried(&self, carrying: &Carrying, row: usize) -> Carry {
        let rows: Vec<usize> = if self.rows.selected.contains(&row) {
            self.rows.selected.clone()
        } else {
            vec![row]
        };
        let items: Vec<Value> = rows
            .iter()
            .map(|&i| {
                carrying
                    .items
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| Value::from(i))
            })
            .collect();
        let label = self
            .rows
            .row_cells(rows[0])
            .and_then(|cells| cells.get(carrying.name))
            .cloned()
            .unwrap_or_default();
        let proxy = Proxy {
            icon: carrying.icon.clone(),
            label,
            count: rows.len(),
        };
        Carry::new(&carrying.kind, Value::Array(items), proxy)
    }
}

impl Element for Table {
    /// How far the rows are scrolled, which no def states.
    fn carry_view(&mut self, from: &dyn Element) {
        if let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Table>()) {
            self.rows.carry(&was.rows);
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "label" => parse::set_label(&mut self.label, v),
            "carry" => {
                self.carry = carrying_of(v);
                true
            }
            "fit" => parse::truthy(v).map(|b| self.fit = b).is_some(),
            "deletes" => parse::truthy(v).map(|b| self.deletes = b).is_some(),
            "lines" => {
                self.lines = parse::line_count(v);
                self.lines.is_some()
            }
            "drops" => {
                self.drops = v.as_str().map(str::to_string);
                true
            }
            "item_menu" => {
                self.item_menu = menu::parse(v);
                true
            }
            "list_menu" => {
                self.list_menu = menu::parse(v);
                true
            }
            _ => self.rows.set(key, v),
        }
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        let size = self.rows.text_size.at(ctx.metrics, ctx.scale);
        controls::label_strip(d, self.label.as_deref(), ctx.rect, size);
        let rect = self.under_label(ctx.rect, ctx.scale, ctx.metrics);
        let inner = Ctx { rect, ..*ctx };
        self.rows.draw(d, &inner, None, None, self.gap);
    }

    fn tip_at(&self, at: (f64, f64), input: &Input) -> Option<PointTip> {
        self.rows.tip(at, &self.placed(input))
    }

    /// A surface: the rows are data, and data never sizes a widget -- but
    /// one told to `fit` is as tall as its label, its header and its rows,
    /// and one told its `lines` as that many of them, or no less than them
    /// where it also fits.
    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        let shown = self.rows.shown_len() as f64;
        let lines = match (self.fit, self.lines) {
            (false, None) => return (None, None),
            (false, Some(lines)) => lines,
            (true, lines) => shown.max(lines.unwrap_or(0.0)),
        };
        (None, Some(self.tall(lines, m, scale)))
    }

    /// One told its `lines` keeps them where a list with none gives its
    /// whole height up.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        (None, self.lines.map(|lines| self.tall(lines, m, scale)))
    }

    fn info(&self) -> Vec<(String, Value)> {
        self.rows.info()
    }

    fn hit_area(&self, input: &Input) -> HitArea {
        self.rows.hit_area(&self.placed(input))
    }

    fn lit_part(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        self.rows.lit(at, &self.placed(input))
    }

    fn bars(&self, input: &Input) -> Vec<controls::ScrollBar> {
        self.rows.bars(&self.placed(input))
    }

    /// The arrow: a press picks a row, or sorts by a column.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        let placed = self.placed(input);
        if self.rows.press_bar(at, &placed) {
            return Claim::take();
        }
        let changed = match self.rows.hit(at, &placed) {
            // a list its owner puts in no order offers none
            Some(Hit::Header(_)) if !self.rows.orders => return Claim::take(),
            Some(Hit::Header(c)) => {
                // The owner orders the rows; the host moves the mark and asks.
                let up = !matches!(self.rows.sort, Some((sc, true)) if sc == c);
                self.rows.sort = Some((c, up));
                return Claim::events(Events::message(vec![
                    OscType::String("sort".into()),
                    OscType::Int(c as i32),
                    OscType::String(if up { "up" } else { "down" }.into()),
                ]));
            }
            Some(Hit::Disclosure(i)) => self.rows.toggle(i),
            Some(Hit::Check(i)) => self.rows.check(i),
            Some(Hit::Row(i)) => {
                let carries = self.carry.is_some() && input.clicks == 1;
                // a press on a row of a selection of several keeps it until
                // the release, for a drag to carry them all
                let waits = carries && self.rows.press_keeps(i, input.mods, input.clicks);
                if carries {
                    self.pressed = Some(Pressed {
                        row: i,
                        from: at,
                        waits,
                    });
                }
                if waits {
                    return Claim::take();
                }
                self.rows.click(i, input.mods, input.clicks)
            }
            None => return Claim::take(),
        };
        Claim::events(self.rows.events(&changed))
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        // **a row pressed and dragged is carried**, once the hand has left
        // the slop: the machine holds it from there
        if let (Some(pressed), Some(carrying)) = (self.pressed, self.carry.as_ref())
            && Carry::past_slop(pressed.from, at, input.scale)
        {
            self.pressed = None;
            return Events::none().and_carry(self.carried(carrying, pressed.row));
        }
        self.rows.drag_bar(at, &self.placed(input));
        Events::none()
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, input: &Input) -> Events {
        self.rows.release_bar();
        // a press that waited on the release, let go where it was, picks
        // its row as a click does
        match self.pressed.take() {
            Some(Pressed {
                row, waits: true, ..
            }) => {
                let changed = self.rows.click(row, input.mods, 1);
                self.rows.events(&changed)
            }
            _ => Events::none(),
        }
    }

    /// **A carry of the kind its rows take**, over a gap of them.
    fn carry_over(&mut self, carry: &Carry, at: (f64, f64), input: &Input) -> bool {
        let taken = self.drops.as_deref() == Some(carry.kind.as_str());
        self.gap = taken
            .then(|| self.rows.gap(at, &self.placed(input)))
            .flatten();
        self.gap.is_some()
    }

    fn carry_gone(&mut self) {
        self.gap = None;
    }

    fn carry_dropped(&mut self, carry: &Carry, _at: (f64, f64), _input: &Input) -> Events {
        let Some(gap) = self.gap.take() else {
            return Events::none();
        };
        Events::dropped(carry, json!({"row": self.rows.row_after(gap)}))
    }

    /// **Over a row, the owner's menu of the rows selected**, the row under
    /// the pointer selected alone where it is not one of them; anywhere else
    /// of the table, the owner's of the list, and the selection as it was.
    fn context_menu(&mut self, at: (f64, f64), input: &Input) -> Option<(Vec<Entry>, Events)> {
        let row = match self.rows.hit(at, &self.placed(input)) {
            Some(Hit::Row(i) | Hit::Disclosure(i) | Hit::Check(i)) => Some(i),
            Some(Hit::Header(_)) | None => None,
        };
        let Some(row) = row else {
            return (!self.list_menu.is_empty()).then(|| (self.list_menu.clone(), Events::none()));
        };
        if self.item_menu.is_empty() {
            return None;
        }
        let events = if self.rows.selected.contains(&row) {
            Events::none()
        } else {
            let changed = self.rows.click(row, Mods::default(), 1);
            self.rows.events(&changed)
        };
        Some((self.item_menu.clone(), events))
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        let changed = self.rows.key(key, input.mods, input.now_ms)?;
        Some(self.rows.events(&changed))
    }

    fn action_state(
        &self,
        verb: &ActionVerb,
        target: ActionTarget,
        _clipboard: &crate::host::clipboard::Clip,
    ) -> Option<ActionState> {
        if !self.deletes || verb.name != "delete" {
            return None;
        }
        let mut state = ActionState::new(verb, target);
        if self.rows.selected.is_empty() {
            state.refuse_unheld(NONE_SELECTED);
        }
        Some(state)
    }

    fn verb(&mut self, verb: Verb, _input: &mut KeyInput) -> Option<Events> {
        if !self.deletes || verb != Verb::Delete {
            return None;
        }
        if self.rows.selected.is_empty() {
            return Some(Events::refused("delete", NONE_SELECTED));
        }
        let mut args = vec![OscType::String("delete".into())];
        args.extend(self.rows.selected.iter().map(|&i| OscType::Int(i as i32)));
        Some(Events::message(args))
    }

    fn wheel(&mut self, _at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        let placed = self.placed(input);
        if !self.rows.scrolls(&placed) {
            return None;
        }
        // Ctrl and the wheel is the window's text size, never a scroll.
        let Notch::Down(steps) = scroll::notch(delta, input.mods.ctrl, input.mods.shift, false)
        else {
            return None;
        };
        self.rows.wheel(steps, &placed);
        Some(Events::none())
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Rows {
        /// The rows -- what a test reads; everything else draws them. Here
        /// and not beside the field, so the build carries no reader nothing
        /// calls.
        pub(crate) fn rows(&self) -> &[Row] {
            &self.rows
        }

        /// How far the list is scrolled, and its scroll bar's track and
        /// thumb where it has one, laid out in `input`.
        pub(crate) fn scrolled(&self, input: &Input) -> (f32, Option<(Rect, Rect)>) {
            let g = self.geometry(input.rect, input.scale, input.metrics);
            let bar = self.bar(&g, input.metrics).map(|b| (b.track, b.thumb));
            (self.scroll.get(), bar)
        }
    }

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    fn input(m: &Metrics) -> Input<'_> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 300.0, 200.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    /// **A column as wide as what it holds cuts none of it**, and the others
    /// share what it leaves; one by a role is the role's width.
    #[test]
    fn a_fitted_column_is_as_wide_as_its_widest_cell() {
        let m = Metrics::default();
        let width = |w: &str, cell: &str| {
            let t = table(&format!(
                r#"{{"columns":["name",{{"title":"family","w":{w}}}],
                    "rows":[["a","{cell}"],["b","x"]]}}"#
            ));
            t.rows.cell(0, 1, input(&m).rect, 1.0, &m).unwrap().0.w
        };
        let long = "a family with a long name";
        let size = m.text_scale;
        assert!(width(r#""fit""#, long) >= clausters_gui_draw::font::width(long, size));
        assert!(width(r#""fit""#, "x") < width(r#""fit""#, long));
        assert_eq!(width(r#""caption_w""#, "x"), width(r#""caption_w""#, long));
    }

    /// **A list told its lines stands that tall whatever it holds**, and one
    /// that fits its rows too is never shorter.
    #[test]
    fn a_table_of_so_many_lines_keeps_them() {
        let m = Metrics::default();
        let tall = |json: &str| {
            let t = table(json);
            (t.natural(&m, 1.0).1, t.floor(&m, 1.0).1)
        };
        let (want, floor) = tall(r#"{"rows":[],"lines":4}"#);
        assert_eq!(want, floor, "its lines are its floor");
        assert_eq!(tall(r#"{"rows":[["a"],["b"]],"lines":4}"#).0, want);
        assert_eq!(tall(r#"{"rows":[["a"]],"lines":4,"fit":1}"#).0, want);
        let five = r#"{"rows":[["a"],["b"],["c"],["d"],["e"]],"lines":4,"fit":1}"#;
        assert!(tall(five).0 > want);
        assert_eq!(tall(r#"{"rows":[["a"]]}"#), (None, None));
    }

    /// **A cell its column cuts is said whole under the pointer**, and one
    /// that fits says nothing.
    #[test]
    fn a_cell_cut_by_its_column_says_its_text() {
        let m = Metrics::default();
        let long = "The Whole Name Of A Take That No Panel Has Room For, 24 bit.wav";
        let t = table(&format!(r#"{{"rows":[["{long}"],["short"]]}}"#));
        let row = f64::from(table::row_h(t.rows.text_size.declared(), &m));
        let first = f64::from(t.rows.cell(0, 0, input(&m).rect, 1.0, &m).unwrap().0.y);
        let tip = |y: f64| t.tip_at((20.0, y), &input(&m)).map(|tip| tip.text);
        assert_eq!(tip(first + 1.0).as_deref(), Some(long));
        assert_eq!(tip(first + row + 1.0), None);
    }

    fn table(json: &str) -> Table {
        Table::of_props(&props(json))
    }

    /// The point a test presses to land on visible row `k`.
    fn on_row(t: &Table, m: &Metrics, k: usize) -> (f64, f64) {
        let g = t.rows.geometry(input(m).rect, 1.0, m);
        let r = g.row(k, 0.0);
        ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64)
    }

    const TREE: &str = r#"{"columns":["name","size"],"rows":[
        {"cells":["sounds"],"open":true},
        {"cells":["kick.wav","12"],"depth":1},
        {"cells":["loops"],"depth":1,"open":false},
        {"cells":["a.wav","3"],"depth":2},
        ["notes.txt","1"]],"multiple":true}"#;

    #[test]
    fn the_wire_reads_columns_rows_and_a_tree() {
        let t = table(TREE);
        assert_eq!(t.rows.columns.len(), 2);
        assert_eq!(t.rows.rows().len(), 5);
        assert_eq!(t.rows.rows()[2].open, Some(false));
        assert_eq!(table::visible(t.rows.rows()), vec![0, 1, 2, 4]);
        assert_eq!(t.rows.rows()[4].cells, vec!["notes.txt", "1"]);
        // ...and the same list on the scalar wire.
        let mut s = table("{}");
        assert!(s.set("rows", &Value::from(r#"[["a"],["b"]]"#)));
        assert_eq!(s.rows.rows().len(), 2);
    }

    #[test]
    fn a_click_selects_ctrl_adds_shift_ranges_and_a_double_click_activates() {
        let m = Metrics::default();
        let mut t = table(TREE);
        let e = t.press(on_row(&t, &m, 1), &input(&m));
        assert_eq!(
            e,
            Claim::events(Events::message(vec![
                OscType::String("select".into()),
                OscType::Int(1)
            ]))
        );
        let ctrl = Input {
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            ..input(&m)
        };
        t.press(on_row(&t, &m, 3), &ctrl);
        assert_eq!(
            t.rows.selected,
            vec![1, 4],
            "the fourth visible row is row 4"
        );
        let shift = Input {
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
            ..input(&m)
        };
        t.press(on_row(&t, &m, 0), &shift);
        assert_eq!(t.rows.selected, vec![0, 1, 2, 4]);
        let double = Input {
            clicks: 2,
            ..input(&m)
        };
        let Claim::Take(take) = t.press(on_row(&t, &m, 1), &double) else {
            panic!("taken");
        };
        assert!(
            take.events
                .clone()
                .into_messages()
                .contains(&vec![OscType::String("activate".into()), OscType::Int(1)])
        );
    }

    #[test]
    fn a_press_on_a_branchs_mark_folds_it_and_reports_it() {
        let m = Metrics::default();
        let mut t = table(TREE);
        let g = t.rows.geometry(input(&m).rect, 1.0, &m);
        let mark = g.disclosure(g.row(0, 0.0), 0, 2.0, &m);
        let at = (
            (mark.x + mark.w * 0.5) as f64,
            (mark.y + mark.h * 0.5) as f64,
        );
        let Claim::Take(take) = t.press(at, &input(&m)) else {
            panic!("taken");
        };
        assert_eq!(
            take.events.into_messages()[0],
            vec![
                OscType::String("open".into()),
                OscType::Int(0),
                OscType::Int(0)
            ]
        );
        assert_eq!(table::visible(t.rows.rows()), vec![0, 4]);
        assert_eq!(
            t.rows.shown,
            vec![0, 4],
            "and the list kept of them follows"
        );
        let info = t.info();
        assert!(info[1].1.as_str().unwrap().contains(r#""open":false"#));
    }

    /// **A `/gui_set` carries the selection as its JSON text**, as it carries
    /// the rows, and the selection is read from it rather than cleared.
    #[test]
    fn a_selection_set_as_json_text_is_read() {
        let mut t = table(r#"{"rows":[["a"],["b"],["c"]]}"#);
        assert!(t.rows.set("selected", &Value::String("[2]".into())));
        assert_eq!(t.rows.selected, vec![2]);
        assert!(t.rows.set("selected", &serde_json::json!([1])));
        assert_eq!(t.rows.selected, vec![1]);
        assert!(t.rows.set("selected", &serde_json::json!(0)));
        assert_eq!(t.rows.selected, vec![0]);
    }

    /// **A list built with a row selected shows it**, and one made again in its
    /// place stays where it was scrolled unless another row is selected.
    #[test]
    fn a_list_made_again_shows_the_row_selected_since() {
        let list = |at: usize| {
            let rows: Vec<Value> = (0..50)
                .map(|i| serde_json::json!([i.to_string()]))
                .collect();
            table(&serde_json::json!({"rows": rows, "selected": [at]}).to_string()).rows
        };
        let first = list(49);
        assert_eq!(first.reveal.get(), Some(49));
        first.reveal.set(None);
        first.scroll.set(40.0);
        let mut same = list(49);
        same.carry(&first);
        assert_eq!((same.reveal.get(), same.scroll.get()), (None, 40.0));
        let mut other = list(3);
        other.carry(&first);
        assert_eq!(other.reveal.get(), Some(3));
    }

    #[test]
    fn a_header_press_moves_the_mark_and_asks_the_owner_to_order_the_rows() {
        let m = Metrics::default();
        let mut t = table(TREE);
        let g = t.rows.geometry(input(&m).rect, 1.0, &m);
        let (x, w) = g.columns[1];
        let at = ((x + w * 0.5) as f64, (g.header.y + 2.0) as f64);
        // a list nobody orders keeps no mark and asks nothing
        assert_eq!(t.press(at, &input(&m)), Claim::take());
        assert_eq!(t.rows.sort, None);
        assert!(t.rows.set("sort", &serde_json::json!([])));
        let sort = |dir: &str| {
            Claim::events(Events::message(vec![
                OscType::String("sort".into()),
                OscType::Int(1),
                OscType::String(dir.into()),
            ]))
        };
        assert_eq!(t.press(at, &input(&m)), sort("up"));
        assert_eq!(t.press(at, &input(&m)), sort("down"));
        assert_eq!(
            t.rows.rows()[1].cells[0],
            "kick.wav",
            "the rows are the owner's"
        );
    }

    #[test]
    fn the_keys_walk_the_visible_rows_and_fold_and_unfold() {
        let mut t = table(TREE);
        let none = Mods::default();
        t.rows.key(&Key::Down, none, 0.0);
        assert_eq!(t.rows.selected, vec![0]);
        t.rows.key(&Key::Down, none, 0.0);
        t.rows.key(&Key::Down, none, 0.0);
        assert_eq!(t.rows.selected, vec![2], "the folded branch");
        let opened = t.rows.key(&Key::Right, none, 0.0).unwrap();
        assert_eq!(opened.open, Some((2, true)));
        t.rows.key(&Key::Down, none, 0.0);
        assert_eq!(t.rows.selected, vec![3], "into it");
        t.rows.key(&Key::Left, none, 0.0);
        assert_eq!(t.rows.selected, vec![2], "Left goes to the branch");
        assert_eq!(
            t.rows.key(&Key::Enter, none, 0.0).unwrap().activate,
            Some(2)
        );
        t.rows.key(&Key::End, none, 0.0);
        assert_eq!(t.rows.selected, vec![4]);
    }

    /// **A name typed over the rows selects the row it starts**, among the
    /// rows showing: a folded branch's are not found, and a letter that
    /// starts none leaves the selection where it was.
    #[test]
    fn a_name_typed_selects_the_first_visible_row_it_starts() {
        let mut t = table(TREE);
        let none = Mods::default();
        let found = t.rows.key(&Key::Char('n'), none, 0.0).unwrap();
        assert!(found.selection);
        assert_eq!(t.rows.selected, vec![4], "notes.txt");
        t.rows.key(&Key::Char('L'), none, 2000.0);
        assert_eq!(t.rows.selected, vec![2], "loops, in any case");
        t.rows.key(&Key::Char('a'), none, 4000.0);
        assert_eq!(t.rows.selected, vec![2], "a.wav is folded away");
        assert_eq!(
            t.rows
                .key(&Key::Char('k'), none, 6000.0)
                .map(|c| c.selection),
            Some(true)
        );
        assert_eq!(t.rows.selected, vec![1]);
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert_eq!(t.rows.key(&Key::Char('n'), ctrl, 8000.0), None, "a chord");
    }

    /// **A name typed is looked for in the first column with a title**: one
    /// with none holds a mark beside what the row is called.
    #[test]
    fn a_name_typed_is_looked_for_past_a_column_of_marks() {
        let mut t = table(
            r#"{"columns":[{"title":"","w":18},"Effect"],
                "rows":[["","Gain"],["-","Limiter"],["","Reverb"]]}"#,
        );
        for (c, row) in [('l', 1), ('r', 2), ('g', 0)] {
            t.rows.key(&Key::Char(c), Mods::default(), 0.0);
            assert_eq!(t.rows.selected, vec![row], "{c}");
            t.rows.typed = TypeAhead::default();
        }
    }

    /// **A list that takes no typed names leaves a letter unanswered**, for
    /// the window's shortcuts; the arrows go on walking it.
    #[test]
    fn a_list_with_no_type_ahead_leaves_the_letters() {
        let mut t = table(r#"{"rows":[["one"],["two"]],"type_ahead":false}"#);
        let none = Mods::default();
        for key in [Key::Char('t'), Key::Char('z'), Key::Home, Key::End] {
            assert_eq!(t.rows.key(&key, none, 0.0), None, "{key:?}");
        }
        assert!(t.rows.selected.is_empty());
        assert!(t.rows.key(&Key::Down, none, 0.0).is_some());
        assert_eq!(t.rows.selected, vec![0]);
        assert!(t.set("type_ahead", &Value::from(true)));
        t.rows.key(&Key::Char('t'), none, 0.0);
        assert_eq!(t.rows.selected, vec![1]);
    }

    #[test]
    fn the_wheel_is_the_lists_only_when_it_has_more_rows_than_fit() {
        let m = Metrics::default();
        let few = table(r#"{"rows":[["a"],["b"]]}"#);
        assert!(!few.rows.scrolls(&input(&m)));
        let rows: Vec<String> = (0..200).map(|i| format!("[\"{i}\"]")).collect();
        let mut many = table(&format!(r#"{{"rows":[{}]}}"#, rows.join(",")));
        assert!(many.rows.scrolls(&input(&m)));
        assert!(many.rows.wheel(-1.0, &input(&m)));
        assert!(!many.rows.wheel(10_000.0, &input(&m)) || many.rows.scroll.get() == 0.0);
        assert_eq!(many.natural(&m, 1.0), (None, None), "data never sizes it");
    }

    /// **Ctrl and the wheel is never a scroll**: the table declines it, as
    /// every scrolled view does, and the window's text size takes it.
    #[test]
    fn a_table_declines_ctrl_and_the_wheel() {
        let m = Metrics::default();
        let rows: Vec<String> = (0..200).map(|i| format!("[\"{i}\"]")).collect();
        let mut many = table(&format!(r#"{{"rows":[{}]}}"#, rows.join(",")));
        let ctrl = Input {
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            ..input(&m)
        };
        assert!(many.wheel((10.0, 10.0), (0.0, -1.0), &ctrl).is_none());
        assert_eq!(many.rows.scroll.get(), 0.0, "it did not move");
    }

    /// **A row's check is pressed where it is drawn**, before the first cell
    /// and past the row's place in the tree, and picks no row.
    #[test]
    fn a_check_is_turned_where_it_stands_and_picks_nothing() {
        let m = Metrics::default();
        let mut t = table(
            r##"{"rows":[{"cells":["drums"],"open":true,"check":true},
                {"cells":["kick"],"depth":1,"check":false,"color":"#ff0000"}]}"##,
        );
        let g = t.rows.geometry(input(&m).rect, 1.0, &m);
        let check = g.check(
            g.row(1, 0.0),
            &t.rows.rows()[1],
            table::Lead::of(t.rows.rows()),
            t.rows.text_size.declared(),
            &m,
        );
        let at = (f64::from(check.x + 2.0), f64::from(check.y + check.h * 0.5));
        let Claim::Take(take) = t.press(at, &input(&m)) else {
            panic!("the table takes it")
        };
        let said = |word: &str, args: [i32; 2]| {
            let mut out = vec![OscType::String(word.into())];
            out.extend(args.map(OscType::Int));
            out
        };
        assert_eq!(take.events.into_messages(), [said("check", [1, 1])]);
        assert_eq!(t.rows.rows()[1].check, Some(true));
        assert!(t.rows.selected.is_empty());
        // the name past it is the row
        assert_eq!(t.rows.hit(on_row(&t, &m, 1), &input(&m)), Some(Hit::Row(1)));
    }

    /// **A carry of the kind its rows take lands in a gap of them**: before
    /// the row it is nearest the top of, by its place among all the rows, or
    /// after the last; another kind is not taken.
    #[test]
    fn a_row_dropped_between_two_says_which_it_is_before() {
        let m = Metrics::default();
        let mut t = table(
            r#"{"rows":[{"cells":["a"],"open":false},{"cells":["b"],"depth":1},["c"]],
                "drops":"tracks"}"#,
        );
        let g = t.rows.geometry(input(&m).rect, 1.0, &m);
        let carry = |kind: &str| {
            let proxy = Proxy {
                icon: None,
                label: "c".into(),
                count: 1,
            };
            Carry::new(kind, json!([7]), proxy)
        };
        let mut let_go = |y: f32| {
            let at = (20.0, f64::from(g.list.y + y));
            assert!(t.carry_over(&carry("tracks"), at, &input(&m)));
            let mut said = t.carry_dropped(&carry("tracks"), at, &input(&m));
            assert_eq!(t.gap, None, "the mark goes with it");
            let said = said.take_interface();
            match &said[0][3] {
                OscType::String(place) => place.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(let_go(g.row_h * 0.2), r#"{"row":0}"#);
        // the row folded away is passed over
        assert_eq!(let_go(g.row_h * 1.2), r#"{"row":2}"#);
        assert_eq!(let_go(g.row_h * 4.0), r#"{"row":3}"#);
        assert!(!t.carry_over(&carry("files"), (20.0, 20.0), &input(&m)));
    }

    /// **A row's menu is of the rows selected, the list's of none**: over a
    /// row that is not selected it is selected alone and told, over one of
    /// several they all stay, and over the space no row takes the menu is
    /// the list's and the selection stands.
    #[test]
    fn a_menu_is_of_the_rows_selected_or_of_the_list() {
        let m = Metrics::default();
        let mut t = table(
            r#"{"rows":[["a"],["b"],["c"]],"multiple":1,"selected":[0,1],
                "item_menu":[{"verb":"remove","label":"Remove"}],
                "list_menu":[{"verb":"add","label":"Add"}]}"#,
        );
        let over = |t: &mut Table, at: (f64, f64)| {
            let (entries, events) = t.context_menu(at, &input(&m)).expect("a menu");
            (entries[0].verb.clone().unwrap(), events.into_messages())
        };
        let (b, c) = (on_row(&t, &m, 1), on_row(&t, &m, 2));
        assert_eq!(over(&mut t, b), ("remove".into(), vec![]));
        assert_eq!(t.rows.selected, [0, 1], "both stay");
        let said = vec![OscType::String("select".into()), OscType::Int(2)];
        assert_eq!(over(&mut t, c), ("remove".into(), vec![said]));
        assert_eq!(t.rows.selected, [2]);
        assert_eq!(over(&mut t, (20.0, 190.0)), ("add".into(), vec![]));
        assert_eq!(t.rows.selected, [2], "the list's names no row");
        // one its owner gave none opens none
        let mut bare = table(r#"{"rows":[["a"]]}"#);
        let a = on_row(&bare, &m, 0);
        assert!(bare.context_menu(a, &input(&m)).is_none());
    }

    /// **Delete is about the rows selected of a list that lets them go**, and
    /// says so with none; a list that does not leaves it to the window.
    #[test]
    fn delete_names_the_rows_selected_where_the_list_lets_them_go() {
        let delete = |json: &str| {
            let mut clipboard = crate::host::clipboard::Clip::default();
            let mut input = KeyInput {
                mods: Mods::default(),
                clipboard: &mut clipboard,
                cursor: None,
                range: None,
                now_ms: 0.0,
            };
            table(json).verb(Verb::Delete, &mut input)
        };
        let said =
            delete(r#"{"rows":[["a"],["b"],["c"]],"multiple":1,"selected":[0,2],"deletes":1}"#);
        let named = vec![
            OscType::String("delete".into()),
            OscType::Int(0),
            OscType::Int(2),
        ];
        assert_eq!(said.expect("its own").into_messages(), [named]);
        let none = delete(r#"{"rows":[["a"]],"deletes":1}"#).expect("answered");
        let why = crate::host::widget::element::refusal("delete", NONE_SELECTED);
        assert_eq!(none.into_messages(), [why]);
        assert!(delete(r#"{"rows":[["a"]],"selected":[0]}"#).is_none());
    }
}
