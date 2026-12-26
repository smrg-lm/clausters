//! `table` with `shows` `"markers"` -- **the markers of a ruler as a list**:
//! a row for each, its number in a tag of the marker's colour, its name and
//! its time as the ruler writes one.
//!
//! The markers are the ruler's (`host::markers`) and this holds a copy of
//! them, told before each frame ([`Element::list`]). So a hand's edit here is
//! asked of the ruler ([`OnRuler`]) and reported by it, as the same edit made
//! on its strip is: the owner hears the ruler's `"markers"` and `"locate"`,
//! and nothing from the list. The rows and their gestures are [`Rows`], and a
//! name or a time is typed over its cell ([`InPlace`]).

use clausters_core::timing::counting::{Counting, Place};
use clausters_core::wire::osc::OscType;
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use serde_json::{Map, Value};

use super::in_place::InPlace;
use super::table::{Hit, Rows};
use crate::host::graphics::controls;
use crate::host::graphics::table::{Column, Row};
use crate::host::markers::{self, REMOVE_LISTED};
use crate::host::menu::Entry;
use crate::host::pointer::Pointer;
use crate::host::scroll::{self, Notch};
use crate::host::widget::element::{
    Claim, Ctx, Element, Events, HitArea, Input, Key, KeyInput, OnRuler, PointTip, Shown, Shows,
    Verb, refusal,
};
use crate::host::widget::in_place::InPlaceField;
use crate::host::widget::size::Natural;
use crate::host::widget::{Marker, TimeCount};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// The columns, by their place.
const NUMBER: usize = 0;
const NAME: usize = 1;
const TIME: usize = 2;

/// What the list says with no marker in it.
const EMPTY: &str = "No markers";

/// The word a time refused is said under.
const SET_TIME: &str = "marker_time";

/// **A cell typed in**: the marker it is of, which of its two texts, and the
/// field over it.
#[derive(Debug, Clone)]
struct Typing {
    row: usize,
    column: usize,
    field: InPlace,
}

/// The markers of a ruler, listed.
#[derive(Debug, Clone)]
pub(super) struct MarkerList {
    ruler: i32,
    /// The ruler's markers as it holds them.
    held: Vec<Marker>,
    /// Which marker each row is, in their order on the axis.
    order: Vec<usize>,
    rows: Rows,
    count: TimeCount,
    typing: Option<Typing>,
}

/// The list `props` ask for; `None` for a table of rows of its own.
pub(super) fn of_props(props: &Map<String, Value>) -> Option<MarkerList> {
    let shows = Shows::of_name(props.get("shows")?.as_str()?)?;
    if shows != Shows::Markers {
        return None;
    }
    let mut rows = Rows::from_props(props);
    rows.multiple = true;
    // a letter over the rows is the window's shortcut, as over its views
    rows.set("type_ahead", &Value::from(0));
    rows.sort = None;
    let mut list = MarkerList {
        ruler: super::number::named(props.get("ruler")?)?,
        held: Vec::new(),
        order: Vec::new(),
        rows,
        count: TimeCount::default(),
        typing: None,
    };
    list.refill();
    Some(list)
}

impl MarkerList {
    fn rate(&self) -> f64 {
        self.count.sample_rate.max(1.0)
    }

    fn counting(&self) -> Counting<'_> {
        Counting {
            unit: self.count.unit(),
            sample_rate: self.rate(),
            place: Place::At,
        }
    }

    /// The rows written from the markers held, each column as wide as what
    /// it holds and the name with the rest.
    fn refill(&mut self) {
        self.order = markers::order(&self.held);
        let counting = self.counting();
        let rows: Vec<Row> = self
            .order
            .iter()
            .enumerate()
            .map(|(n, &i)| {
                let marker = &self.held[i];
                Row {
                    cells: vec![
                        (n + 1).to_string(),
                        marker.label.clone(),
                        counting.write(marker.time / self.rate()),
                    ],
                    ..Row::default()
                }
            })
            .collect();
        let (size, pad) = (self.rows.text_size.declared(), Metrics::default().pad);
        let wide = |c: usize, title: &str| {
            let title = font::width(title, size);
            let cells = rows.iter().map(|row| font::width(&row.cells[c], size));
            Some(cells.fold(title, f32::max).ceil() + 4.0 * pad)
        };
        let column = |title: &str, w: Option<f32>| Column {
            title: title.into(),
            w,
        };
        self.rows.columns = vec![
            column("#", wide(NUMBER, "#")),
            column("Name", None),
            column("Time", wide(TIME, "Time")),
        ];
        self.rows.replace_rows(rows);
    }

    /// The marker of row `row`.
    fn marker(&self, row: usize) -> Option<&Marker> {
        self.held.get(*self.order.get(row)?)
    }

    /// **The markers replaced by `now`, the rows chosen and the cell typed in
    /// kept on their markers**: on the one that is the same, or, where as
    /// many stand as before, on the one that is new, which is it edited.
    fn replace(&mut self, now: Vec<Marker>) {
        let before: Vec<Marker> = (0..self.order.len())
            .filter_map(|row| self.marker(row).cloned())
            .collect();
        self.held = now;
        self.refill();
        let after: Vec<&Marker> = (0..self.order.len())
            .filter_map(|row| self.marker(row))
            .collect();
        // where as many stand as before, the ones that are not found again are
        // the ones edited: the first gone is the first new, in their order
        let gone: Vec<usize> = (0..before.len())
            .filter(|&r| !after.contains(&&before[r]))
            .collect();
        let new: Vec<usize> = (0..after.len())
            .filter(|&r| !before.contains(after[r]))
            .collect();
        let same = before.len() == after.len();
        let follow = |row: usize| {
            let was = before.get(row)?;
            let edited = || {
                let nth = gone.iter().position(|&r| r == row)?;
                new.get(nth).copied().filter(|_| same)
            };
            after.iter().position(|m| *m == was).or_else(edited)
        };
        let mut chosen: Vec<usize> = self
            .rows
            .selected
            .iter()
            .filter_map(|&r| follow(r))
            .collect();
        chosen.sort_unstable();
        chosen.dedup();
        let typing = self.typing.as_ref().and_then(|t| follow(t.row));
        self.rows.selected = chosen;
        match (typing, self.typing.as_mut()) {
            (Some(row), Some(typing)) => typing.row = row,
            _ => self.typing = None,
        }
    }

    /// **What is typed in the row, as its marker would be with it**: the row
    /// and the marker, the text where it is no time, or `None` where nothing
    /// was typed.
    fn given(&self) -> Option<Result<(usize, Marker), String>> {
        let typing = self.typing.as_ref().filter(|t| !t.field.untouched())?;
        let mut now = self.marker(typing.row)?.clone();
        let typed = typing.field.value().trim().to_string();
        if typing.column == NAME {
            now.label = typed;
        } else {
            let Some(secs) = self.counting().read(&typed) else {
                return Some(Err(typed));
            };
            now.time = (secs * self.rate()).round();
        }
        Some(Ok((typing.row, now)))
    }

    /// The markers as a hand leaves them, asked of the ruler and shown here
    /// at once.
    fn leave(&mut self, now: Vec<Marker>) -> Events {
        self.replace(now.clone());
        Events::none().and_on_ruler(OnRuler::Markers(now))
    }

    /// The cursor put at the marker of row `row`.
    fn locate(&self, row: usize) -> Events {
        match self.marker(row) {
            Some(marker) => Events::none().and_on_ruler(OnRuler::Locate(marker.time)),
            None => Events::none(),
        }
    }

    /// The name or the time of row `row` open to be typed over.
    fn open(&mut self, row: usize, column: usize) {
        let text = self
            .rows
            .row_cells(row)
            .and_then(|cells| cells.get(column))
            .cloned();
        if let Some(text) = text {
            self.rows.reveal(row);
            self.typing = Some(Typing {
                row,
                column,
                field: InPlace::whole(&text, self.rows.text_size),
            });
        }
    }

    /// The card of the marker of row `row`, where its colour is chosen.
    fn card(&self, row: usize) -> Events {
        match self.order.get(row) {
            Some(i) => {
                Events::none().and_on_ruler(OnRuler::Verb(format!("{}:{i}", markers::MARKER_EDIT)))
            }
            None => Events::none(),
        }
    }

    /// **The markers chosen removed, all at once**: one edit.
    fn remove_chosen(&mut self) -> Events {
        let gone: Vec<usize> = self
            .rows
            .selected
            .iter()
            .filter_map(|&row| self.order.get(row).copied())
            .collect();
        if gone.is_empty() {
            return Events::refused("delete", "no marker is chosen in the list");
        }
        self.rows.selected.clear();
        let kept = self
            .held
            .iter()
            .enumerate()
            .filter(|(i, _)| !gone.contains(i))
            .map(|(_, marker)| marker.clone())
            .collect();
        self.leave(kept)
    }

    /// **The tag of row `row`, in cell `cell`**: its number on the marker's
    /// colour, as on the ruler.
    fn draw_tag(&self, d: &mut Draw, row: usize, cell: Rect, size: f32) {
        let Some(&i) = self.order.get(row) else {
            return;
        };
        let fill = markers::hue(&self.held, i).on(d.theme);
        let number = (row + 1).to_string();
        let (w, h) = (font::width(&number, size), font::height(size));
        let pad = d.m.pad;
        let inset = (pad * 0.25).round().max(1.0);
        let body = Rect::new(
            cell.x + inset,
            cell.y + inset,
            (w + 2.0 * pad).min(cell.w - 2.0 * inset).max(0.0),
            (cell.h - 2.0 * inset).max(0.0),
        );
        d.mesh.rect(body, fill);
        let x = body.x + ((body.w - w) * 0.5).max(0.0);
        let y = body.y + ((body.h - h) * 0.5).max(0.0);
        font::text(d.mesh, &number, x, y, size, d.theme.text_on(fill));
    }

    /// A refusal of the time typed taken back.
    fn unrefused(&mut self) -> Events {
        let refused = self.typing.as_mut().map(|t| t.field.set_invalid(false));
        if refused != Some(true) {
            return Events::none();
        }
        Events::none().and_interface(vec![
            OscType::String("unrefused".into()),
            OscType::String(SET_TIME.into()),
        ])
    }
}

impl Element for MarkerList {
    /// The markers are the ruler's and its owner's document's.
    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "ruler" => super::number::named(v).map(|id| self.ruler = id).is_some(),
            "text_size" => {
                let took = self.rows.set(key, v);
                self.refill();
                took
            }
            "selected" => self.rows.set(key, v),
            _ => false,
        }
    }

    /// The rows chosen, the scroll and a cell being typed in stay on the
    /// markers they were on, which the ruler states again after this.
    fn carry_view(&mut self, from: &dyn Element) {
        let was = from.as_any().and_then(|a| a.downcast_ref::<MarkerList>());
        if let Some(was) = was.filter(|was| was.ruler == self.ruler) {
            self.held.clone_from(&was.held);
            self.count = was.count.clone();
            self.refill();
            self.rows.selected.clone_from(&was.rows.selected);
            self.rows.carry(&was.rows);
            self.typing.clone_from(&was.typing);
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn counts_by(&self) -> Option<i32> {
        Some(self.ruler)
    }

    fn count_in(&mut self, count: &TimeCount) -> bool {
        if self.count == *count {
            return false;
        }
        self.count = count.clone();
        self.refill();
        true
    }

    fn shows(&self) -> Option<Shown> {
        Some(Shown {
            what: Shows::Markers,
            held: false,
        })
    }

    fn lists(&self) -> Option<&[Marker]> {
        Some(&self.held)
    }

    fn list(&mut self, markers: &[Marker]) {
        self.replace(markers.to_vec());
    }

    fn tip_at(&self, at: (f64, f64), input: &Input) -> Option<PointTip> {
        self.rows.tip(at, input)
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        // the cell typed in is its field's to draw, over one with nothing
        let under = self.typing.as_ref().map(|t| (t.row, t.column));
        self.rows.draw(d, ctx, Some(EMPTY), under, None);
        let size = self.rows.text_size.at(ctx.metrics, ctx.scale);
        let outer = d.mesh.clip();
        for row in self.rows.on_screen(ctx.rect, ctx.scale, ctx.metrics) {
            if let Some((cell, list)) =
                self.rows
                    .cell(row, NUMBER, ctx.rect, ctx.scale, ctx.metrics)
            {
                d.mesh
                    .set_clip(Some(outer.map_or(list, |c| c.intersect(list))));
                self.draw_tag(d, row, cell, size);
            }
        }
        d.mesh.set_clip(outer);
        if let Some(typing) = &self.typing
            && let Some((cell, list)) =
                self.rows
                    .cell(typing.row, typing.column, ctx.rect, ctx.scale, ctx.metrics)
        {
            typing.field.draw(d, cell, Some(list), ctx.scale);
        }
    }

    /// A surface, as every list is: its rows never size it.
    fn natural(&self, _m: &Metrics, _scale: f32) -> Natural {
        (None, None)
    }

    fn info(&self) -> Vec<(String, Value)> {
        self.rows.info()
    }

    fn hit_area(&self, input: &Input) -> HitArea {
        self.rows.hit_area(input)
    }

    fn lit_part(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        self.rows.lit(at, input)
    }

    fn bars(&self, input: &Input) -> Vec<controls::ScrollBar> {
        self.rows.bars(input)
    }

    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    /// **A click puts the cursor at the marker**, and with Ctrl or Shift
    /// only chooses it with others; a double click types over its name or its
    /// time, and opens its card from its tag.
    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        if self.rows.press_bar(at, input) {
            return Claim::take();
        }
        let Some(Hit::Row(row)) = self.rows.hit(at, input) else {
            return Claim::take();
        };
        let changed = self.rows.click(row, input.mods, input.clicks);
        if input.mods.ctrl || input.mods.shift {
            return Claim::take();
        }
        if changed.activate.is_none() {
            return Claim::events(self.locate(row));
        }
        let over = |c: usize| {
            self.rows
                .cell(row, c, input.rect, input.scale, input.metrics)
                .is_some_and(|(cell, _)| cell.contains(at.0, at.1))
        };
        if over(NUMBER) {
            return Claim::events(self.card(row));
        }
        let column = if over(TIME) { TIME } else { NAME };
        self.open(row, column);
        Claim::take()
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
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

    /// The arrows walk the markers, the cursor with them; Enter or F2 types
    /// over the name.
    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        if matches!(key, Key::F(2) | Key::Enter) {
            let row = self.rows.selected.last().copied()?;
            self.open(row, NAME);
            return Some(Events::none());
        }
        let changed = self.rows.key(key, input.mods, input.now_ms)?;
        Some(match self.rows.selected[..] {
            [row] if changed.selection => self.locate(row),
            _ => Events::none(),
        })
    }

    fn wheel(&mut self, _at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        if !self.rows.scrolls(input) {
            return None;
        }
        let Notch::Down(steps) = scroll::notch(delta, input.mods.ctrl, input.mods.shift, false)
        else {
            return None;
        };
        self.rows.wheel(steps, input);
        Some(Events::none())
    }

    fn action_state(
        &self,
        verb: &ActionVerb,
        target: ActionTarget,
        _clipboard: &crate::host::clipboard::Clip,
    ) -> Option<ActionState> {
        match verb.name {
            "select_all" => Some(ActionState::new(verb, target)),
            "delete" => {
                let mut state = ActionState::new(verb, target);
                if self.rows.selected.is_empty() {
                    state.refuse_unheld("no marker is chosen in the list");
                }
                Some(state)
            }
            _ => None,
        }
    }

    fn verb(&mut self, verb: Verb, _input: &mut KeyInput) -> Option<Events> {
        match verb {
            Verb::SelectAll => {
                self.rows.selected = (0..self.rows.len()).collect();
                Some(Events::none())
            }
            Verb::Delete => Some(self.remove_chosen()),
            _ => None,
        }
    }

    /// Over a marker, what the ruler's strip offers over its tag; over one of
    /// several chosen, their removal.
    fn context_menu(&mut self, at: (f64, f64), input: &Input) -> Option<(Vec<Entry>, Events)> {
        let Some(Hit::Row(row)) = self.rows.hit(at, input) else {
            return None;
        };
        if !self.rows.selected.contains(&row) {
            self.rows.selected = vec![row];
        }
        let entries = if self.rows.selected.len() > 1 {
            vec![markers::entry(REMOVE_LISTED, "")]
        } else {
            markers::menu(*self.order.get(row)?, self.marker(row)?.time)
        };
        Some((entries, Events::none()))
    }

    /// A pick of its menu.
    fn command(&mut self, name: &str, _input: &mut KeyInput) -> Option<Events> {
        if name == REMOVE_LISTED {
            return Some(self.remove_chosen());
        }
        markers::is_menu_verb(name)
            .then(|| Events::none().and_on_ruler(OnRuler::Verb(name.to_string())))
    }

    fn in_place(&self) -> Option<&dyn InPlaceField> {
        self.typing.as_ref().map(|t| &t.field as &dyn InPlaceField)
    }

    fn in_place_mut(&mut self) -> Option<&mut dyn InPlaceField> {
        self.typing
            .as_mut()
            .map(|t| &mut t.field as &mut dyn InPlaceField)
    }

    /// **The name or the time given to the marker**; what is not a time is
    /// refused where it is typed, or given up when the hand leaves it.
    fn in_place_given(&mut self, leaving: bool) -> Events {
        let Some(given) = self.given() else {
            return self.in_place_left();
        };
        let (row, now) = match given {
            Ok(given) => given,
            Err(_) if leaving => return self.in_place_left(),
            Err(typed) => {
                if let Some(typing) = self.typing.as_mut() {
                    typing.field.set_invalid(true);
                }
                let why = format!("{typed} is not a time of this ruler");
                return Events::none().and_interface(refusal(SET_TIME, &why));
            }
        };
        let events = self.in_place_left();
        if self.marker(row) == Some(&now) {
            return events;
        }
        let mut all = self.held.clone();
        all[self.order[row]] = now;
        all.sort_by(|a, b| a.time.total_cmp(&b.time));
        // the marker edited stays the one chosen, wherever it went
        self.rows.selected = vec![row];
        let events = events.chain(self.leave(all));
        if let Some(&row) = self.rows.selected.first() {
            self.rows.reveal(row);
        }
        events
    }

    /// A time typed puts its marker in its new place, and the rows after it
    /// in others.
    fn in_place_moves(&self) -> bool {
        let Some(Ok((row, now))) = self.given() else {
            return false;
        };
        let mut all = self.held.clone();
        let index = self.order[row];
        all[index] = now;
        markers::order(&all) != self.order
    }

    fn in_place_left(&mut self) -> Events {
        let events = self.unrefused();
        self.typing = None;
        events
    }

    fn in_place_edited(&mut self) -> Events {
        self.unrefused()
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}
