//! `score` -- an engraved notation page: the leaf whose state is a **document
//! it does not own**.
//!
//! The host holds geometry, never the score: a client engraves and sends a
//! semantic display list, and everything here is a *reading* of that drawing --
//! which element is under the cursor, how far up the staff a drag has moved it,
//! where the playback cursor sits at a given millisecond. The page itself and
//! all of that reading stay in [`crate::host::graphics::score`], which is the model; this
//! file is only how the passes reach it.
//!
//! What the port collapses is the routing that model needed while the leaf was
//! an enum arm: four `interact` doors (`score_select`, `score_drag`,
//! `score_drag_end`, plus the payload readers), a `nav::score_steps` lookup and
//! a `Drag::ScoreStep` variant carrying the press-time origin the machine could
//! not put anywhere else. The press-time origin is a field here, and the drag's
//! displacement was always the page's own (`ScoreData::drag`), drawn as
//! notation while it happens.
//!
//! **An edit is an intent, and the preview outlives the gesture.** The release
//! reports `"transpose" <xml:id> <position>` -- the diatonic staff position the
//! note reaches, in the owner's units rather than pixels, and **absolute** so
//! that a resend cannot move the note twice and a page re-engraved under the
//! gesture needs no rebasing -- and
//! the displacement **stays drawn** until the client answers with a re-engraved
//! page, because dropping it first would show the old pitch for a frame. That
//! is why `display_list` replaces the drawing and keeps the chrome.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use super::in_place::InPlace;
use crate::host::actions;
use crate::host::graphics::score::{Entry, ScoreColors, ScoreData, ScoreDrag, TextEditing};
use crate::host::keymap::Verb;
use crate::host::pointer::Pointer;
use crate::host::widget::element::{Claim, Ctx, Element, Events, Input, KeyInput, Needs};
use crate::host::widget::in_place::InPlaceField;
use crate::host::widget::parse;
use clausters_editing::verbs::PasteTarget;
use clausters_gui_draw::draw::Draw;
use clausters_notation::Part;

/// An engraved page, plus what a page does not carry: where the pitch drag in
/// flight was pressed, and a text of it being typed over.
#[derive(Debug, Clone)]
pub struct Score {
    pub data: ScoreData,
    /// The press this drag started from, in window pixels -- the origin the
    /// step count is measured from, so it is absolute from the snapshot rather
    /// than accumulated. `None` when no drag is in flight.
    origin_y: Option<f64>,
    /// **A text of the page being typed over, where it is drawn**: the
    /// element's id and the name typed in place ([`InPlace`]), which the
    /// page draws as its own text -- anchored and scaled with the page --
    /// while the host drives it as every name typed in place.
    typing: Option<Typing>,
    /// **The page's ink as it was last drawn, a staff to a part.** A whole
    /// frame tessellated the page again though nothing on it had moved: a
    /// set elsewhere in the window, a gesture on the toolbar, a resize of
    /// something beside it. What the ink is drawn from is the display list,
    /// where it is drawn and in what, and what a drag or a text being typed
    /// over changes of it, so each staff's triangles are kept while none of
    /// that changes for it, and drawing the page again is copying them; a
    /// drag draws its own staff again and no other. A new display list lets
    /// them all go. What the hand marks -- the selection, the edit cursor --
    /// is drawn fresh under them every frame, so a press that selects keeps
    /// the page.
    kept: clausters_gui_draw::paint::KeptParts<PageKey>,
    /// **The owner's menu over an element of the page** (the `item_menu`
    /// prop): its verbs over what is selected, which the secondary button
    /// opens with the element under it selected.
    item_menu: Vec<crate::host::menu::Entry>,
    /// **The owner's menus over what is not a note**, by the prop that gives
    /// each: a mark's, a measure's and the page's own. A kind with none has
    /// the item's.
    part_menus: std::collections::HashMap<&'static str, Vec<crate::host::menu::Entry>>,
}

/// **What a part of the page's ink is drawn from**: where the page is and in
/// what, and -- for a part a drag or a text being typed over reaches
/// (`ScoreData::moved_parts`) -- that state.
#[derive(PartialEq)]
struct PageKey {
    rect: clausters_gui_draw::rect::Rect,
    colors: ScoreColors,
    ink: clausters_gui_draw::paint::Ink,
    text: u64,
    state: Option<(
        Option<crate::host::graphics::score::ScoreDrag>,
        Option<crate::host::graphics::score::TextEditing>,
    )>,
}

/// **A text of the page being typed over**: the element it is, and the
/// field.
#[derive(Debug, Clone)]
struct Typing {
    id: String,
    field: InPlace,
}

impl Typing {
    /// What the page draws of it.
    fn drawn(&self) -> TextEditing {
        TextEditing {
            id: self.id.clone(),
            value: self.field.value().to_string(),
            caret: self.field.caret(),
        }
    }
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(Score {
        data: ScoreData::parse(props),
        origin_y: None,
        typing: None,
        kept: Default::default(),
        item_menu: props
            .get("item_menu")
            .map(crate::host::menu::parse)
            .unwrap_or_default(),
        part_menus: PART_MENUS
            .into_iter()
            .filter_map(|key| Some((key, crate::host::menu::parse(props.get(key)?))))
            .collect(),
    }))
}

/// The props of the menus over what is not a note: a slur's, a dynamic's or
/// any other mark's; a measure's; and the page's, over its text and its paper.
const PART_MENUS: [&str; 3] = ["mark_menu", "measure_menu", "page_menu"];

/// **What a press does with the selection**, by the modifier held: the
/// field's two conventions, and the plain press that replaces it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Replace,
    Toggle,
    Extend,
}

impl Mode {
    fn of(input: &Input) -> Mode {
        if input.mods.ctrl {
            Mode::Toggle
        } else if input.mods.shift {
            Mode::Extend
        } else {
            Mode::Replace
        }
    }

    /// The word a report says it with; a plain press says none.
    fn word(self) -> Option<&'static str> {
        match self {
            Mode::Replace => None,
            Mode::Toggle => Some("toggle"),
            Mode::Extend => Some("extend"),
        }
    }
}

impl Score {
    /// The engraved element under `at`.
    fn element_at(&self, at: (f64, f64), input: &Input) -> Option<&str> {
        self.data
            .hit(input.rect, at.0 as f32, at.1 as f32, input.metrics.hit_slop)
    }

    /// Where a press at `at` writes: in note entry, unmodified, on a staff.
    fn entry_at(&self, at: (f64, f64), input: &Input) -> Option<Entry> {
        (self.data.entry && Mode::of(input) == Mode::Replace)
            .then(|| self.data.entry_at(input.rect, at.0 as f32, at.1 as f32))
            .flatten()
    }

    /// Whether a press on `picked` holds its pitch, for a drag to move.
    fn carries(&self, picked: Option<&str>, mode: Mode) -> bool {
        self.data.editable
            && mode == Mode::Replace
            && picked.is_some_and(|id| self.data.admits(id).pitch)
    }

    /// Whether a press on `picked` changes what is selected. A modified press
    /// on paper keeps the selection it would have added to.
    fn reselects(&self, picked: Option<&str>, mode: Mode) -> bool {
        let selected = &self.data.selected;
        match (picked, mode) {
            (Some(_), Mode::Toggle) => true,
            (Some(id), Mode::Extend) => !selected.iter().any(|s| s == id),
            (Some(id), Mode::Replace) => !matches!(selected.as_slice(), [only] if only == id),
            (None, Mode::Replace) => !selected.is_empty(),
            (None, _) => false,
        }
    }

    /// **The text being typed over is done**: what was written is reported
    /// as `"text" <id> <string>` -- the page's element and what it now says,
    /// for whoever owns the score to write -- unless nothing changed, and the
    /// page goes back to drawing what it engraved either way. The owner
    /// answers with a page that says it.
    fn finish(&mut self) -> Events {
        let Some(typing) = self.typing.take() else {
            return Events::none();
        };
        let value = typing.field.value();
        if self.data.text_of(&typing.id) == Some(value) {
            return Events::none();
        }
        Events::message(vec![
            OscType::String("text".into()),
            OscType::String(typing.id),
            OscType::String(value.to_string()),
        ])
    }
}

impl Element for Score {
    /// Whether any of its elements is selected, which a menu opened by the
    /// press that selected one reads before the owner hears of it.
    fn holds_selection(&self) -> Option<crate::host::widget::element::Holding> {
        Some(crate::host::widget::element::Holding::things(
            !self.data.selected.is_empty(),
        ))
    }

    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    /// A page that says what its elements are reads the one under the
    /// pointer, so a mouse move is a frame.
    fn hover_readout(&self) -> bool {
        !self.data.said.is_empty()
    }

    /// **The element under the pointer, said**: what the model that wrote
    /// the page said of it ([`ScoreData::said`]), found by the hit test a
    /// press uses.
    fn reading(&self, ctx: &Ctx) -> Option<String> {
        let (x, y) = ctx.world.cursor?;
        let id = self
            .data
            .hit(ctx.rect, x as f32, y as f32, ctx.metrics.hit_slop)?;
        self.data.said.get(id).cloned()
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        if key == "item_menu" {
            self.item_menu = crate::host::menu::parse(v);
            return true;
        }
        if let Some(name) = PART_MENUS.into_iter().find(|name| *name == key) {
            self.part_menus.insert(name, crate::host::menu::parse(v));
            return true;
        }
        let data = &mut self.data;
        match key {
            // Replace the engraved page in place -- the answer to an edit, and
            // the reason a score does not have to be redefined to change. Only
            // the drawing travels: the chrome (playhead, selection) is the
            // host's own state and survives, so the note the user is editing
            // stays selected across the round trip. The drag preview is what
            // this page *is* now, so it retires here.
            "display_list" => match parse::as_props(v) {
                Some(props) => {
                    self.kept.forget();
                    let page = ScoreData::parse(&props);
                    let keep = std::mem::replace(data, page);
                    data.playhead = keep.playhead;
                    data.playhead_at = keep.playhead_at;
                    data.playhead_loop_start = keep.playhead_loop_start;
                    data.playhead_loop_len = keep.playhead_loop_len;
                    data.sample_rate = keep.sample_rate;
                    data.selected = keep.selected;
                    // A re-engraved page carries only the drawing; whether the
                    // widget edits is the host's own state, like the chrome, so
                    // an editor stays an editor across the round trip. Note
                    // entry is the same kind of state and was being dropped
                    // here: the page took one insertion and then silently
                    // stopped taking any, because answering the first one
                    // replaced the display list.
                    data.editable = keep.editable;
                    data.entry = keep.entry;
                    data.edit_cursor = keep.edit_cursor;
                    // a text being typed over stays so while the page that
                    // came still draws it
                    if let Some(typing) = &self.typing
                        && data.text_of(&typing.id).is_none()
                    {
                        self.typing = None;
                    }
                    true
                }
                None => false,
            },
            // Locate the static playback cursor; a negative time hides it.
            "playhead" => v.as_f64().map(|t| data.playhead = t).is_some(),
            // Anchor score time 0 to a sample-clock value: the cursor then
            // sweeps on its own, one message per pass instead of per frame.
            "playhead_at" => v.as_f64().map(|t| data.playhead_at = t).is_some(),
            // Wrap the sweep inside a repeated passage (ms; <= 0 length = the
            // straight pass).
            "playhead_loop_start" => v.as_f64().map(|t| data.playhead_loop_start = t).is_some(),
            "playhead_loop_len" => v.as_f64().map(|t| data.playhead_loop_len = t).is_some(),
            "sample_rate" => v.as_f64().map(|r| data.sample_rate = r).is_some(),
            // Select an element by its MEI id; the empty string clears it.
            "selected" => {
                data.selected = crate::host::graphics::score::selection(v);
                true
            }
            // Turn editing on or off live (a view that becomes an editor, or
            // the reverse). A drag only transposes while this is true.
            "editable" => v.as_bool().map(|b| data.editable = b).is_some(),
            "entry" => v.as_bool().map(|b| data.entry = b).is_some(),
            // Where note entry writes next, as the owner names it; anything
            // that names no element takes the cursor away.
            "edit_cursor" => {
                data.edit_cursor = crate::host::graphics::score::edit_cursor(v);
                true
            }
            _ => false,
        }
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        // Notation tessellates straight into the shared triangle mesh: a paper
        // panel under the engraving, glyphs and fills in ink. The playback
        // cursor goes over it on the live layer, since a clock moves it.
        let (mesh, _, theme) = d.parts();
        mesh.rect(ctx.rect, theme.view_field);
        let colors = ScoreColors {
            ink: theme.text,
            playhead: theme.playhead,
            selection: theme.selection,
        };
        // the text typed over, as it stands, and where it stands: what a
        // press on it is read against
        let typed = self.typing.as_ref().map(Typing::drawn);
        let typed = typed.as_ref();
        if let (Some(typing), Some(edit)) = (&self.typing, typed)
            && let Some(line) = self.data.typed_place(ctx.rect, edit)
        {
            let clip = ctx.clip.map_or(ctx.rect, |c| ctx.rect.intersect(c));
            typing
                .field
                .drawn_as_line(line.band, Some(clip), line.left, line.size, ctx.scale);
        }
        // what the hand marks, under the ink and drawn fresh: a press that
        // selects changes these and nothing kept
        self.data
            .render_marks(mesh, ctx.rect, ctx.clip, colors, typed);
        // the ink in parts, a staff each: a drag or a text typed over draws
        // the parts it reaches again, and every other part is copied
        let moved = self.data.moved_parts(typed);
        let parts = self.data.ink_parts();
        self.kept.keep(parts);
        for part in 0..parts {
            let key = PageKey {
                rect: ctx.rect,
                colors,
                ink: mesh.ink(),
                text: clausters_gui_draw::font::generation(),
                state: moved.contains(&part).then(|| self.data.ink_state(typed)),
            };
            self.kept.draw(mesh, part, key, |page| {
                self.data
                    .render_ink_part(page, ctx.rect, ctx.clip, colors, part, typed);
            });
        }
    }

    /// **The playback cursor**, over the page: it sweeps off the engine clock
    /// while a pass plays (`playhead_at`), so playback costs no message per
    /// frame -- and, drawn here, no page per frame either.
    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        let (mesh, _, theme) = d.parts();
        let head = self.data.head_ms(ctx.clock, ctx.world.sample_rate);
        self.data
            .render_playhead(mesh, ctx.rect, ctx.clip, head, theme.playhead);
    }

    fn time_place(
        &self,
        rect: clausters_gui_draw::rect::Rect,
        secs: f64,
    ) -> Option<clausters_gui_draw::rect::Rect> {
        self.data.cursor_place(rect, secs * 1000.0)
    }

    fn needs(&self) -> Needs {
        Needs {
            // A score carries its **own** playhead anchor rather than a
            // navigation group's, so it is the widget itself that says its
            // cursor is sweeping -- without this the window stops following the
            // clock and the cursor freezes where it was anchored.
            clock: self.data.playhead_at >= 0.0,
            // The cursor is the whole of what a clock moves on a page.
            live: true,
            ..Needs::default()
        }
    }

    /// **The column a note dragged up or down the page draws in**
    /// (`ScoreData::drag_column`), cut to where the page is seen.
    fn in_hand(&self, ctx: &Ctx) -> Vec<clausters_gui_draw::rect::Rect> {
        let clip = ctx.clip.map_or(ctx.rect, |c| ctx.rect.intersect(c));
        self.data
            .drag_column(ctx.rect)
            .map(|r| r.intersect(clip))
            .filter(|r| r.w > 0.0 && r.h > 0.0)
            .into_iter()
            .collect()
    }

    fn info(&self) -> Vec<(String, Value)> {
        // The one prop a gesture changes: a click selects, and `/gui_set
        // selected` is how a script would reproduce it.
        // One element reads as its id, as it always has; several as the list.
        let selected = match self.data.selected.as_slice() {
            [] => Value::from(""),
            [one] => Value::from(one.clone()),
            many => Value::from(many.to_vec()),
        };
        vec![("selected".into(), selected)]
    }

    /// An editor's page is where its keys point: it takes the focus so that a
    /// text typed over on it has a keyboard, and says nothing about it.
    fn accepts_focus(&self) -> bool {
        self.data.editable
    }

    fn reports_focus(&self) -> bool {
        false
    }

    /// **A text of the page typed over where it is drawn**: a name typed in
    /// place, which the page draws as its own text.
    fn in_place(&self) -> Option<&dyn InPlaceField> {
        self.typing.as_ref().map(|t| &t.field as &dyn InPlaceField)
    }

    fn in_place_mut(&mut self) -> Option<&mut dyn InPlaceField> {
        self.typing
            .as_mut()
            .map(|t| &mut t.field as &mut dyn InPlaceField)
    }

    /// Enter, Tab, a press elsewhere or the focus going: written.
    fn in_place_given(&mut self, _leaving: bool) -> Events {
        self.finish()
    }

    /// Escape: the text as it was.
    fn in_place_left(&mut self) -> Events {
        self.typing = None;
        Events::none()
    }

    /// **What a press would do, by what it lands on**, in the press's order:
    /// note entry writes on a staff, what has a pitch is carried up and down
    /// it, anything else is a click, and a press that says nothing is the
    /// container's, which pans the page.
    fn pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        if self.entry_at(at, input).is_some() {
            return Some(Pointer::Draw);
        }
        let picked = self.element_at(at, input);
        let mode = Mode::of(input);
        if self.carries(picked, mode) {
            return Some(Pointer::Grab);
        }
        (picked.is_some() && self.reselects(picked, mode)).then_some(Pointer::Default)
    }

    fn held_pointer(&self, _input: &Input) -> Option<Pointer> {
        self.origin_y.map(|_| Pointer::Grabbing)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        // A press names the engraved element under it by its MEI id -- the same
        // id the client engraved from, so a driver resolves it in its own
        // score. Pressing blank paper clears the selection.
        let picked = self.element_at(at, input).map(str::to_string);
        // **A double click on a text of the page types over it, where it is
        // drawn**: a name typed in place, the whole of it selected, as a
        // field's is when it is entered. Only on a page that edits, and only
        // a text its owner writes that way (the core's `admits`) -- a title, a
        // footnote, a syllable, a direction. While it is open the host drives it: a press on
        // it is the field's, a press elsewhere on the page writes it and is
        // all that press does, so the second press of a double click on
        // another text takes that one up.
        if self.data.editable
            && input.clicks >= 2
            && let Some(id) = picked.as_deref()
            && self.data.admits(id).text
            && let Some(text) = self.data.text_of(id)
        {
            self.typing = Some(Typing {
                id: id.to_string(),
                field: InPlace::whole(text, crate::host::widget::TextSize::default()),
            });
            return Claim::take();
        }
        // **In note entry a press on a staff is an entry**, wherever on the
        // staff it lands -- on a line, a space, a note or a rest: the place it
        // names is the time of the column it fell in and the line or space
        // under it, and the owner writes there. It selects nothing and never
        // drags. A modified press is still a selection, and a press away from
        // every staff is still what it is on any page.
        if let Some(entry) = self.entry_at(at, input) {
            return Claim::events(Events::message(vec![
                OscType::String("enter".into()),
                OscType::String(entry.at.unwrap_or_default()),
                OscType::Int(entry.position),
                OscType::Int(entry.staff as i32),
            ]));
        }
        // **A modified press adds to the selection rather than replacing it**:
        // Ctrl toggles the element in it, Shift extends it to the element --
        // the field's two conventions. What a range *is* (the notes in time
        // between the two, across the staves between them) is the owner's to
        // say, since only the model knows time; the host keeps the two ends
        // until the owner answers with the whole range.
        let mode = Mode::of(input);
        let changed = self.reselects(picked.as_deref(), mode);
        if changed {
            let selected = &mut self.data.selected;
            match (&picked, mode) {
                (Some(id), Mode::Toggle) => match selected.iter().position(|s| s == id) {
                    Some(at) => {
                        selected.remove(at);
                    }
                    None => selected.push(id.clone()),
                },
                (Some(id), Mode::Extend) => selected.push(id.clone()),
                (picked, _) => *selected = picked.iter().cloned().collect(),
            }
        }
        // ...and, on an editable score, holding it drags the element's pitch. A
        // press that does not move stays a plain selection: the release emits
        // nothing more. A read-only page (the default) still selects and
        // reports the element above, but a drag does nothing -- the host holds
        // no score, so an edit the client will not apply is a gesture it cannot
        // fulfil. **Only what has a pitch drags** (the core's `admits`): a
        // slur, a time signature, a rest or a staff dragged like a notehead
        // and grew ledger lines, and where those sit is the engraver's.
        let dragging = self.carries(picked.as_deref(), mode);
        if dragging {
            self.data.drag = Some(ScoreDrag {
                id: picked.clone().unwrap_or_default(),
                steps: 0,
            });
            self.origin_y = Some(at.1);
        }
        match (changed, dragging) {
            // Nothing selected, nothing to drag: the press was never this
            // page's, so it goes back to the chain.
            (false, false) => Claim::Decline,
            (true, _) => {
                let blank = picked.is_none();
                let mut report = vec![
                    OscType::String("element".into()),
                    OscType::String(picked.unwrap_or_default()),
                ];
                // a plain press says only what it picked, as it always has
                if let Some(word) = mode.word() {
                    report.push(OscType::String(word.into()));
                }
                let report = Events::message(report);
                // letting the selection go leaves the drag to whoever holds
                // the page: the first one over blank paper pans it as the
                // next do
                if blank {
                    Claim::Pass(report)
                } else {
                    Claim::events(report)
                }
            }
            (false, true) => Claim::take(),
        }
    }

    /// **A copy and a cut are asked of the owner**, which holds the score: what
    /// an item is drawn with is not all it is. **A paste hands it the passage
    /// the clipboard holds**, and the owner says where it goes.
    fn verb(&mut self, verb: Verb, input: &mut KeyInput) -> Option<Events> {
        let word = |word: &str| OscType::String(word.into());
        match verb {
            Verb::Copy => Some(Events::message(vec![word("copy")])),
            Verb::Cut => Some(Events::message(vec![word("cut")])),
            Verb::Paste => {
                if let Some(why) = actions::unfit(PasteTarget::Score, false, input.clipboard) {
                    return Some(Events::refused("paste", &why));
                }
                let doc = input.clipboard.doc()?.to_json();
                Some(Events::message(vec![word("paste"), OscType::String(doc)]))
            }
            _ => None,
        }
    }

    /// **The owner's menu over what of the page is under the pointer**: an
    /// item's, a mark's, a measure's or the page's ([`Part`]), with the
    /// element selected as a click selects it -- alone, unless it is selected
    /// already -- and reported as a click's selection is, before a pick
    /// reaches the owner. A sign of a measure (a clef, a meter, a barline)
    /// is that measure; over paper, what is selected stays.
    fn context_menu(
        &mut self,
        at: (f64, f64),
        input: &Input,
    ) -> Option<(Vec<crate::host::menu::Entry>, Events)> {
        let hit = self.element_at(at, input);
        let part = hit.map_or(Part::Page, |id| self.data.admits(id).part);
        let menu = match part {
            Part::Item => None,
            Part::Mark => self.part_menus.get("mark_menu"),
            Part::Measure => self.part_menus.get("measure_menu"),
            Part::Page => self.part_menus.get("page_menu"),
        }
        .unwrap_or(&self.item_menu)
        .clone();
        if menu.is_empty() {
            return None;
        }
        let picked = match part {
            Part::Measure => self
                .data
                .measure_at(input.rect, at.0 as f32, at.1 as f32)
                .or(hit),
            _ => hit,
        }
        .map(str::to_string);
        let mut events = Events::none();
        if let Some(id) = picked
            && !self.data.selected.contains(&id)
        {
            self.data.selected = vec![id.clone()];
            events = Events::message(vec![OscType::String("element".into()), OscType::String(id)]);
        }
        Some((menu, events))
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        // Absolute from the press, quantized to whole steps: the page is
        // redrawn only when the drag crosses one, so the pixels between two
        // pitches cost nothing. Nothing is reported until the release -- what
        // travels is the finished intent.
        let Some(origin_y) = self.origin_y else {
            return Events::none();
        };
        let steps = self.data.steps_for(input.rect, (at.1 - origin_y) as f32);
        if let Some(drag) = self.data.drag.as_mut() {
            drag.steps = steps;
        }
        Events::none()
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, _input: &Input) -> Events {
        self.origin_y = None;
        let Some(drag) = self.data.drag.as_ref() else {
            return Events::none();
        };
        // A drag that ended where it started retires here -- there is nothing to
        // ask the client for. One that moved **keeps its displacement drawn**:
        // the host owns no notation, so it cannot re-engrave the page itself,
        // and dropping the preview now would show the old pitch until the
        // client's answer arrives. The page it sends back retires the preview
        // (see the `display_list` prop).
        if drag.steps == 0 {
            self.data.drag = None;
            return Events::none();
        }
        // Absolute, not the displacement: the position the note *reaches*, so
        // the edit is idempotent and needs no rebasing against a page that
        // moved under it. A page with no measurable staff for this element has
        // no position to name, and a displacement would be worse than silence.
        let Some(from) = self.data.staff_position(&drag.id) else {
            self.data.drag = None;
            return Events::none();
        };
        Events::message(vec![
            OscType::String("transpose".into()),
            OscType::String(drag.id.clone()),
            OscType::Int(from + drag.steps),
        ])
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::{Key, KeyInput, Mods};
    use clausters_gui_draw::metrics::Metrics;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::rect::Rect;

    /// A one-staff page with two identified noteheads, engraved the way the
    /// client sends one: a viewBox, one glyph outline, and placed primitives.
    /// The triangles `score` draws in a rect of 400 x 400, inked `ink`.
    fn drawn(
        score: &Score,
        ink: clausters_gui_draw::paint::Ink,
    ) -> clausters_gui_draw::paint::Mesh {
        use crate::host::world::World;
        use clausters_gui_draw::metrics::Metrics;
        use clausters_gui_draw::rect::Rect;
        use clausters_gui_draw::theme::Theme;

        let (m, theme, world) = (Metrics::default(), Theme::default(), World::default());
        let mut mesh = clausters_gui_draw::paint::Mesh::new();
        mesh.set_ink(ink);
        let ctx = Ctx {
            world: &world,
            metrics: &m,
            rect: Rect::new(0.0, 0.0, 400.0, 400.0),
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
        score.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
        mesh
    }

    /// **A page is drawn once and copied while nothing it shows changes.**
    /// Drawn twice it is the same triangles; selected, the ink is still the
    /// kept one and the selection is drawn under it; a drag draws the ink
    /// again, and so does a new display list or another ink. And whatever is
    /// kept, the frame is the single pass's.
    #[test]
    fn a_kept_page_is_the_page_until_what_it_shows_changes() {
        let ink = clausters_gui_draw::paint::Ink::default();
        let single = |score: &Score| {
            let mut mesh = Mesh::new();
            let theme = clausters_gui_draw::theme::Theme::default();
            mesh.rect(Rect::new(0.0, 0.0, 400.0, 400.0), theme.view_field);
            let colors = ScoreColors {
                ink: theme.text,
                playhead: theme.playhead,
                selection: theme.selection,
            };
            score.data.render(
                &mut mesh,
                Rect::new(0.0, 0.0, 400.0, 400.0),
                None,
                -1.0,
                colors,
                None,
            );
            mesh
        };
        let kept_page = |score: &Score| (score.kept.built() > 0).then(|| score.kept.joined());
        let mut score = page(true);
        // the process's text generation, which another test may move
        let generation = clausters_gui_draw::font::generation();
        let first = drawn(&score, ink);
        let ink_mesh = kept_page(&score).expect("kept");
        assert!(first.near(&drawn(&score, ink), 0.0));
        assert!(first.near(&single(&score), 0.0), "the single pass");
        assert!(score.set("selected", &Value::from("n1")));
        let selected = drawn(&score, ink);
        assert!(!selected.near(&first, 0.0), "the selection is on it");
        assert!(selected.near(&single(&score), 0.0), "the single pass");
        let generation_stood = clausters_gui_draw::font::generation() == generation;
        assert!(
            !generation_stood || kept_page(&score).is_some_and(|page| page.near(&ink_mesh, 0.0)),
            "a selection keeps the ink"
        );
        score.data.drag = Some(crate::host::graphics::score::ScoreDrag {
            id: "n1".into(),
            steps: 2,
        });
        let dragged = drawn(&score, ink);
        assert!(dragged.near(&single(&score), 0.0), "the single pass");
        assert!(
            kept_page(&score).is_some_and(|page| !page.near(&ink_mesh, 0.0)),
            "a drag draws the ink again"
        );
        score.data.drag = None;
        let faded = clausters_gui_draw::paint::Ink { alpha: 0.5, ..ink };
        assert!(!drawn(&score, faded).near(&selected, 0.0), "and the ink");
        assert!(score.set("display_list", &Value::Object(page_props(true))));
        assert_eq!(score.kept.built(), 0, "a new page lets it go");
    }

    /// **A drag draws its own staff again, and only it**: a page of three
    /// systems of two staves, a note of the first staff dragged, is one part
    /// drawn again per move, and the frame is still the single pass's.
    #[test]
    fn a_drag_draws_only_its_own_staff_again() {
        let ink = clausters_gui_draw::paint::Ink::default();
        let (data, _) = crate::host::graphics::score::dense_page_for_tests(3, 8);
        let score = Score {
            data,
            origin_y: None,
            typing: None,
            kept: Default::default(),
            item_menu: Vec::new(),
            part_menus: Default::default(),
        };
        let parts = score.data.ink_parts();
        assert_eq!(parts, 6, "a part to each staff");
        // The text's generation is the process's: another test that sends
        // outlines moves it, and every kept part is rightly drawn again. The
        // counts are read only while it stood.
        let generation = clausters_gui_draw::font::generation();
        let stood = || clausters_gui_draw::font::generation() == generation;
        drawn(&score, ink);
        assert!(!stood() || score.kept.drawn() == parts);
        drawn(&score, ink);
        assert!(
            !stood() || score.kept.drawn() == parts,
            "copied, drawn again never"
        );
        let mut score = score;
        let id = score
            .data
            .prims
            .iter()
            .find_map(|prim| prim.id().filter(|id| score.data.elements.contains(*id)))
            .expect("a note")
            .to_string();
        for steps in 1..=3 {
            score.data.drag = Some(crate::host::graphics::score::ScoreDrag {
                id: id.clone(),
                steps,
            });
            let frame = drawn(&score, ink);
            assert!(
                !stood() || score.kept.drawn() == parts + steps as usize,
                "one part a move"
            );
            let mut single = Mesh::new();
            let theme = clausters_gui_draw::theme::Theme::default();
            single.rect(Rect::new(0.0, 0.0, 400.0, 400.0), theme.view_field);
            score.data.render(
                &mut single,
                Rect::new(0.0, 0.0, 400.0, 400.0),
                None,
                -1.0,
                ScoreColors {
                    ink: theme.text,
                    playhead: theme.playhead,
                    selection: theme.selection,
                },
                None,
            );
            assert!(frame.near(&single, 0.0), "the single pass, {steps} steps");
        }
    }

    fn page(editable: bool) -> Score {
        Score {
            data: ScoreData::parse(&page_props(editable)),
            origin_y: None,
            typing: None,
            kept: Default::default(),
            item_menu: Vec::new(),
            part_menus: Default::default(),
        }
    }

    /// The display list [`page`] parses.
    fn page_props(editable: bool) -> Map<String, Value> {
        // Five staff lines one space (two diatonic steps) apart, because a
        // pitch edit is reported as a position *on a staff* and a page without
        // one has no position to name. The noteheads are placed two steps below
        // the top line, so the position they report cannot be confused with the
        // displacement of the drag that reaches it.
        let props: Map<String, Value> = serde_json::from_str(&format!(
            r#"{{"vb":[1000,1000],"step":90,"editable":{editable},
                "glyphs":{{"E0A4":"M0 0 L100 0 L100 -100 L0 -100 Z"}},
                "prims":[
                  {{"k":"line","pts":[[0,20],[1000,20]],"w":4}},
                  {{"k":"line","pts":[[0,200],[1000,200]],"w":4}},
                  {{"k":"line","pts":[[0,380],[1000,380]],"w":4}},
                  {{"k":"line","pts":[[0,560],[1000,560]],"w":4}},
                  {{"k":"line","pts":[[0,740],[1000,740]],"w":4}},
                  {{"k":"glyph","cp":"E0A4","xf":[100,200,1,-1],"id":"n1"}},
                  {{"k":"glyph","cp":"E0A4","xf":[400,200,1,-1],"id":"n2"}}],
                "kinds":{{"n1":"note","n2":"note"}}}}"#
        ))
        .unwrap();
        props
    }

    /// The same page **as the engraver actually draws it**: the staff lines
    /// carry the staff's own id, which the fixture above leaves off and which
    /// is the whole of why a press on a line had somewhere else to go.
    fn engraved_staff() -> Score {
        let props: Map<String, Value> = serde_json::from_str(
            r#"{"vb":[1000,1000],"step":90,"editable":true,
                "glyphs":{"E0A4":"M0 0 L100 0 L100 -100 L0 -100 Z"},
                "prims":[
                  {"k":"line","pts":[[0,20],[1000,20]],"w":4,"id":"staff1"},
                  {"k":"line","pts":[[0,200],[1000,200]],"w":4,"id":"staff1"},
                  {"k":"line","pts":[[0,380],[1000,380]],"w":4,"id":"staff1"},
                  {"k":"line","pts":[[0,560],[1000,560]],"w":4,"id":"staff1"},
                  {"k":"line","pts":[[0,740],[1000,740]],"w":4,"id":"staff1"},
                  {"k":"glyph","cp":"E0A4","xf":[100,200,1,-1],"id":"n1"},
                  {"k":"glyph","cp":"E0A4","xf":[400,200,1,-1],"id":"n2"}],
                "kinds":{"n1":"note","n2":"note","staff1":"staff"}}"#,
        )
        .unwrap();
        Score {
            data: ScoreData::parse(&props),
            origin_y: None,
            typing: None,
            kept: Default::default(),
            item_menu: Vec::new(),
            part_menus: Default::default(),
        }
    }

    /// The same page, taking note entry, with the client's element list on it.
    fn entry_page() -> Score {
        let mut score = page(true);
        score.data.entry = true;
        score.data.elements = ["n1", "n2"].iter().map(|s| s.to_string()).collect();
        score
    }

    /// A page that edits, with a title drawn as a text under its id.
    fn titled() -> Score {
        let props: Map<String, Value> = serde_json::from_str(
            r#"{"vb":[1000,1000],"step":90,"editable":true,"glyphs":{},
                "prims":[{"k":"text","s":"A title","x":500,"y":300,"size":100,
                          "anchor":"middle","id":"t-title"}],
                "kinds":{"t-title":"rend"}}"#,
        )
        .unwrap();
        Score {
            data: ScoreData::parse(&props),
            origin_y: None,
            typing: None,
            kept: Default::default(),
            item_menu: Vec::new(),
            part_menus: Default::default(),
        }
    }

    /// The keys `keys`, typed at `score` with `mods` held, as the host
    /// gives them -- to its text typed in place while one is open: what the
    /// last answered.
    fn typed_with(score: &mut Score, mods: Mods, keys: &[Key]) -> Option<Events> {
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut last = None;
        for key in keys {
            let mut input = KeyInput {
                mods,
                clipboard: &mut clipboard,
                cursor: None,
                range: None,
                now_ms: 0.0,
            };
            last = super::super::in_place::key(score, key, &mut input);
        }
        last
    }

    fn typed(score: &mut Score, keys: &[Key]) -> Option<Events> {
        typed_with(score, Mods::default(), keys)
    }

    /// What the text typed over holds, and its caret.
    fn in_hand(score: &Score) -> Option<TextEditing> {
        score.typing.as_ref().map(Typing::drawn)
    }

    /// `score` drawn in `rect`, as a frame draws it.
    fn drawn_in(score: &Score, rect: Rect) -> Mesh {
        use crate::host::world::World;
        use clausters_gui_draw::theme::Theme;
        let (m, theme, world) = (Metrics::default(), Theme::default(), World::default());
        let mut mesh = Mesh::new();
        let ctx = Ctx {
            world: &world,
            metrics: &m,
            rect,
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
        score.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx);
        mesh
    }

    /// **A double click on a text of the page types over it, where it is
    /// drawn**, as a name typed in place. The whole of it is selected, so
    /// the first key replaces it; every key is its own, a chord it does not
    /// take swallowed and Ctrl+Z its own history; Enter reports what it now
    /// says under the element's id, which is the intent whoever owns the
    /// score writes; and the page goes back to drawing what it engraved
    /// until that owner answers.
    #[test]
    fn a_double_click_on_a_text_types_over_it_and_enter_writes_it() {
        let metrics = Metrics::default();
        let mut once = input(&metrics);
        let mut score = titled();
        assert!(score.accepts_focus() && score.in_place().is_none());
        let on_title = at(&score, once.rect, 500.0, 270.0);
        // one press selects it, as it selects any element
        assert!(matches!(score.press(on_title, &once), Claim::Take(_)));
        assert!(score.typing.is_none());
        // the second of a double click takes it up, all of it selected
        once.clicks = 2;
        score.press(on_title, &once);
        let edit = in_hand(&score).expect("the title is being typed over");
        assert_eq!(
            (edit.id.as_str(), edit.value.as_str()),
            ("t-title", "A title")
        );
        assert_eq!(edit.caret.selection(), Some((0, 7)));
        assert!(score.in_place().is_some(), "its keys are the text's now");

        // typing replaces what was selected; the keys are a field's
        let answered = typed(
            &mut score,
            &[Key::Char('N'), Key::Char('o'), Key::Backspace],
        );
        assert_eq!(
            answered,
            Some(Events::none()),
            "nothing is said until it is done"
        );
        assert_eq!(in_hand(&score).unwrap().value, "N");
        // a chord the text does not take acts on nothing behind it
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert_eq!(
            typed_with(&mut score, ctrl, &[Key::Char('k')]),
            Some(Events::none())
        );
        // Ctrl+Z is the text's own history, and Ctrl+Y walks it back
        typed(&mut score, &[Key::Char('X')]);
        typed_with(&mut score, ctrl, &[Key::Char('z')]);
        assert_eq!(in_hand(&score).unwrap().value, "N");
        typed_with(&mut score, ctrl, &[Key::Char('y')]);
        assert_eq!(in_hand(&score).unwrap().value, "NX");
        typed_with(&mut score, ctrl, &[Key::Char('z')]);
        assert_eq!(
            typed(&mut score, &[Key::Char('e'), Key::Char('w'), Key::Enter]),
            Some(Events::message(vec![
                OscType::String("text".into()),
                OscType::String("t-title".into()),
                OscType::String("New".into()),
            ]))
        );
        assert!(score.typing.is_none() && score.in_place().is_none());
        // with no text in hand a page has no key of its own
        assert_eq!(typed(&mut score, &[Key::Char('x')]), None);
    }

    /// **Escape leaves the text as it was, and going elsewhere writes it**:
    /// the focus leaving the page or a press somewhere else, either of which
    /// the host gives the text by. A text left as it was is not reported at
    /// all.
    #[test]
    fn a_text_typed_over_is_written_when_the_hand_goes_elsewhere() {
        let metrics = Metrics::default();
        let mut twice = input(&metrics);
        twice.clicks = 2;
        let mut score = titled();
        let on_title = at(&score, twice.rect, 500.0, 270.0);
        let written = |text: &str| {
            Events::message(vec![
                OscType::String("text".into()),
                OscType::String("t-title".into()),
                OscType::String(text.into()),
            ])
        };

        score.press(on_title, &twice);
        typed(&mut score, &[Key::Char('X'), Key::Escape]);
        assert!(score.typing.is_none(), "Escape leaves it");
        assert_eq!(
            score.in_place_given(true),
            Events::none(),
            "nothing written"
        );

        // the hand goes elsewhere: what was typed is written
        score.press(on_title, &twice);
        typed(&mut score, &[Key::Char('B')]);
        assert_eq!(score.in_place_given(true), written("B"));
        assert!(score.typing.is_none());

        // Tab gives it as Enter does
        score.press(on_title, &twice);
        assert_eq!(
            typed(&mut score, &[Key::Char('C'), Key::Tab]),
            Some(written("C"))
        );

        // taken up and left untouched, it says nothing
        score.press(on_title, &twice);
        assert_eq!(typed(&mut score, &[Key::Enter]), Some(Events::none()));

        // and a page that does not edit takes up no text
        let mut reading = titled();
        reading.data.editable = false;
        reading.press(on_title, &twice);
        assert!(reading.typing.is_none() && !reading.accepts_focus());
    }

    /// **A press on the text being typed over is a field's**, where the page
    /// drew it: one places the caret there, two select the word, Shift
    /// extends from where the caret was, and a drag selects to the pointer,
    /// off the text too. A press off it is not on the field, which is where
    /// the host gives the text.
    #[test]
    fn a_press_on_the_text_in_hand_places_the_caret_as_a_field_does() {
        let metrics = Metrics::default();
        let once = input(&metrics);
        let mut twice = input(&metrics);
        twice.clicks = 2;
        let mut shift = input(&metrics);
        shift.mods.shift = true;
        let rect = once.rect;
        let mut score = titled();
        let on_title = at(&score, rect, 500.0, 270.0);
        score.press(on_title, &twice);
        // nothing is pressed on before it is drawn
        assert!(!score.in_place().unwrap().contains(on_title));
        drawn_in(&score, rect);
        // the pixel of the title's row where a caret at `byte` stands
        let y = on_title.1;
        let x_of = |score: &Score, byte: usize| {
            let edit = in_hand(score).unwrap();
            let line = score.data.typed_place(rect, &edit).unwrap();
            f64::from(line.left + clausters_gui_draw::font::caret_x(&edit.value, byte, line.size))
        };
        let caret = |score: &Score| in_hand(score).unwrap().caret;
        let x4 = x_of(&score, 4);
        assert!(score.in_place().unwrap().contains((x4, y)), "the I-beam");
        assert!(!score.in_place().unwrap().contains((x4, 0.0)));
        assert!(
            !score.in_place_mut().unwrap().press((x4, 0.0), &once),
            "off it"
        );

        // one press places the caret, and the typing goes on there
        assert!(score.in_place_mut().unwrap().press((x4, y), &once));
        assert_eq!(
            caret(&score),
            crate::host::graphics::textedit::Caret {
                pos: 4,
                anchor: None
            }
        );
        typed(&mut score, &[Key::Char('X')]);
        assert_eq!(in_hand(&score).unwrap().value, "A tiXtle");
        drawn_in(&score, rect);

        // two select the word under it, where the grown text stands now
        let x2 = x_of(&score, 2);
        assert!(score.in_place_mut().unwrap().press((x2, y), &twice));
        assert_eq!(caret(&score).selection(), Some((2, 8)));

        // Shift extends from where the caret was
        let x4 = x_of(&score, 4);
        score.in_place_mut().unwrap().press((x4, y), &once);
        let x1 = x_of(&score, 1);
        assert!(score.in_place_mut().unwrap().press((x1, y), &shift));
        assert_eq!(caret(&score).selection(), Some((1, 4)));

        // a drag selects to the pointer, past the text's end too
        let x2 = x_of(&score, 2);
        score.in_place_mut().unwrap().press((x2, y), &once);
        score
            .in_place_mut()
            .unwrap()
            .drag((rect.w as f64, y), &once);
        assert_eq!(caret(&score).selection(), Some((2, 8)));
        assert!(score.typing.is_some(), "still typed over");
    }

    /// A text being typed over is drawn as it stands, with its caret -- and a
    /// re-engraved page keeps it in hand only while it still draws that text.
    #[test]
    fn the_text_in_hand_is_drawn_and_survives_a_page_that_still_has_it() {
        let metrics = Metrics::default();
        let mut twice = input(&metrics);
        twice.clicks = 2;
        let mut score = titled();
        let rect = twice.rect;
        let plain = drawn_in(&score, rect).vertex_count();
        score.press(at(&score, rect, 500.0, 270.0), &twice);
        assert!(
            drawn_in(&score, rect).vertex_count() > plain,
            "the selection band and the caret"
        );

        // the owner's answer to another edit: the same page again
        let again = serde_json::json!({"vb": [1000, 1000], "step": 90, "glyphs": {},
            "prims": [{"k": "text", "s": "A title", "x": 500, "y": 300, "size": 100,
                       "anchor": "middle", "id": "t-title"}]});
        assert!(score.set("display_list", &again));
        assert!(score.typing.is_some());
        // a page without that text lets go of it
        let gone = serde_json::json!({"vb": [1000, 1000], "step": 90, "glyphs": {}, "prims": []});
        assert!(score.set("display_list", &gone));
        assert!(score.typing.is_none());
    }

    fn input<'a>(m: &'a Metrics) -> Input<'a> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 500.0, 200.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (600.0, 400.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    /// The window pixel a page point lands on, through the same fit the
    /// renderer draws with -- so a test presses where the ink is.
    fn at(score: &Score, rect: Rect, px: f32, py: f32) -> (f64, f64) {
        let fit = score.data.fit(rect);
        let [x, y] = fit.apply(px, py);
        (x as f64, y as f64)
    }

    /// **The element under the pointer is said** as the model that wrote the
    /// page said it, and blank paper says nothing; a page that says nothing
    /// of its elements asks no frame of a mouse move.
    #[test]
    fn the_element_under_the_pointer_is_said() {
        use crate::host::world::World;
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 500.0, 200.0);
        let mut score = page(false);
        assert!(!score.hover_readout(), "nothing to say, no frame");
        score.data.said = [("n1".to_string(), "C4 quarter, measure 1".to_string())]
            .into_iter()
            .collect();
        assert!(score.hover_readout());
        let read = |cursor: (f64, f64)| {
            let world = World {
                cursor: Some(cursor),
                ..World::default()
            };
            let ctx = Ctx {
                world: &world,
                metrics: &m,
                rect,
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
            score.reading(&ctx)
        };
        assert_eq!(
            read(at(&score, rect, 150.0, 250.0)).as_deref(),
            Some("C4 quarter, measure 1")
        );
        assert_eq!(
            read(at(&score, rect, 450.0, 250.0)),
            None,
            "n2 says nothing"
        );
        assert_eq!(read(at(&score, rect, 900.0, 900.0)), None, "blank paper");
    }

    /// **The menu over an element is its owner's, with it selected**: the
    /// element under the secondary button selected alone and said as a
    /// click says it, one of several selected left as it is, and paper
    /// leaving the selection alone; no menu where the owner gave none.
    #[test]
    fn a_context_menu_selects_its_element_and_offers_the_owner_s() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = page(false);
        assert!(score.context_menu((0.0, 0.0), &input).is_none());
        score.set(
            "item_menu",
            &serde_json::json!([{"label": "Tie", "verb": "tie"}]),
        );
        let on_n1 = at(&score, input.rect, 150.0, 250.0);
        let (menu, told) = score.context_menu(on_n1, &input).expect("a menu");
        assert_eq!(menu[0].verb.as_deref(), Some("tie"));
        assert_eq!(
            told,
            Events::message(vec![
                OscType::String("element".into()),
                OscType::String("n1".into()),
            ])
        );
        assert_eq!(score.data.selected, ["n1"]);
        score.data.selected = vec!["n1".into(), "n2".into()];
        let (_, told) = score.context_menu(on_n1, &input).expect("a menu");
        assert_eq!(told, Events::none(), "one of several selected stays");
        let paper = at(&score, input.rect, 900.0, 380.0);
        score.context_menu(paper, &input).expect("a menu");
        assert_eq!(score.data.selected.len(), 2, "paper keeps the selection");
    }

    /// **The menu is of what is under the pointer**: a mark's over a mark, a
    /// measure's over its staff and over a sign written in it, which selects
    /// the measure, and the page's over the paper; a part the owner gave no
    /// menu for has the item's.
    #[test]
    fn a_context_menu_is_its_part_s() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = engraved_staff();
        let menu = |name: &str| serde_json::json!([{"label": name, "verb": name}]);
        for prop in ["item_menu", "mark_menu", "measure_menu"] {
            assert!(score.set(prop, &menu(prop)));
        }
        let first = |score: &mut Score, x: f32, y: f32| {
            let (menu, _) = score.context_menu(at(score, input.rect, x, y), &input)?;
            menu[0].verb.clone()
        };
        let on_note = (150.0, 250.0);
        assert_eq!(
            first(&mut score, on_note.0, on_note.1).as_deref(),
            Some("item_menu")
        );
        assert!(score.holds_selection().is_some_and(|held| held.things));
        // the note's place taken by a sign of the measure, then by a mark
        score.data.kinds.insert("n1".into(), "meterSig".into());
        assert_eq!(
            first(&mut score, on_note.0, on_note.1).as_deref(),
            Some("measure_menu")
        );
        assert_eq!(score.data.selected, ["staff1"], "the measure it is of");
        score.data.kinds.insert("n1".into(), "dynam".into());
        assert_eq!(
            first(&mut score, on_note.0, on_note.1).as_deref(),
            Some("mark_menu")
        );
        assert_eq!(score.data.selected, ["n1"]);
        assert_eq!(
            first(&mut score, 800.0, 290.0).as_deref(),
            Some("measure_menu"),
            "between the lines"
        );
        assert_eq!(
            first(&mut score, 800.0, 990.0).as_deref(),
            Some("item_menu"),
            "the paper, with no menu of its own"
        );
        score.set("page_menu", &menu("page_menu"));
        assert_eq!(
            first(&mut score, 800.0, 990.0).as_deref(),
            Some("page_menu")
        );
    }

    /// **A copy and a cut are the owner's, and a paste hands it the passage**
    /// the clipboard holds; what is no passage of a score is refused with what
    /// it is.
    #[test]
    fn the_clipboard_s_verbs_go_to_the_owner() {
        use clausters_document::clipboard::{Clipboard, Content};
        let mut score = page(true);
        let mut clipboard = crate::host::clipboard::Clip::default();
        let asked = |score: &mut Score, verb, clipboard: &mut _| {
            let mut keys = KeyInput {
                mods: Default::default(),
                clipboard,
                cursor: None,
                range: None,
                now_ms: 0.0,
            };
            score
                .verb(verb, &mut keys)
                .expect("the page answers")
                .into_messages()
                .remove(0)
        };
        let word = |w: &str| OscType::String(w.into());
        assert_eq!(
            asked(&mut score, Verb::Copy, &mut clipboard),
            [word("copy")]
        );
        assert_eq!(asked(&mut score, Verb::Cut, &mut clipboard), [word("cut")]);
        assert_eq!(
            asked(&mut score, Verb::Paste, &mut clipboard)[0],
            word("refused")
        );
        let doc = Clipboard {
            content: Content::Score {
                sheet: serde_json::json!({"staves": []}),
            },
            origin: None,
        };
        clipboard.put(doc.clone(), Vec::new());
        assert_eq!(
            asked(&mut score, Verb::Paste, &mut clipboard),
            [word("paste"), OscType::String(doc.to_json())]
        );
    }

    /// A click names the element under it and clears on blank paper -- the
    /// inspection half, which is **not** gated by `editable`.
    #[test]
    fn a_press_selects_the_element_under_it() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = page(false);

        let claim = score.press(at(&score, input.rect, 150.0, 250.0), &input);
        assert_eq!(
            claim,
            Claim::events(Events::message(vec![
                OscType::String("element".into()),
                OscType::String("n1".into()),
            ]))
        );
        assert_eq!(score.data.selected.first().map(String::as_str), Some("n1"));
        assert_eq!(
            score.info(),
            vec![("selected".into(), Value::from("n1"))],
            "a query answers what is selected now"
        );

        // Blank paper clears it, and says so; the drag that follows is the
        // container's, which pans the page.
        let paper = at(&score, input.rect, 900.0, 380.0);
        assert_eq!(score.pointer(paper, &input), None);
        let claim = score.press(paper, &input);
        assert_eq!(
            claim,
            Claim::Pass(Events::message(vec![
                OscType::String("element".into()),
                OscType::String(String::new()),
            ]))
        );
        assert!(score.data.selected.is_empty());
        // ...and pressing blank paper *again* changes nothing, so the press
        // goes back to the chain instead of being swallowed.
        assert_eq!(
            score.press(at(&score, input.rect, 900.0, 380.0), &input),
            Claim::Decline
        );
    }

    /// A read-only page selects and reports, and drags nothing: the host holds
    /// no score, so an edit the client will not apply is a gesture it cannot
    /// fulfil.
    #[test]
    fn a_read_only_page_does_not_drag() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = page(false);
        score.press(at(&score, input.rect, 150.0, 250.0), &input);
        assert!(score.data.drag.is_none());
        let (x, y) = at(&score, input.rect, 150.0, 250.0);
        score.drag((x, y - 100.0), &input);
        assert!(score.data.drag.is_none());
        assert_eq!(score.release((x, y - 100.0), true, &input), Events::none());
    }

    /// **Ctrl adds or removes, Shift extends, and neither drags.** A plain
    /// press replaces the selection and says only what it picked; a modified
    /// one keeps the others and says how it changed them, so the owner can
    /// answer a Shift with the whole range between the two.
    #[test]
    fn a_modified_press_adds_to_the_selection_and_says_how() {
        let metrics = Metrics::default();
        let mut score = page(true);
        let plain = input(&metrics);
        score.press(at(&score, plain.rect, 150.0, 250.0), &plain);
        assert_eq!(score.data.selected, vec!["n1".to_string()]);
        score.release((0.0, 0.0), true, &plain);

        let mut ctrl = input(&metrics);
        ctrl.mods.ctrl = true;
        let claim = score.press(at(&score, ctrl.rect, 450.0, 250.0), &ctrl);
        assert_eq!(
            score.data.selected,
            vec!["n1".to_string(), "n2".to_string()]
        );
        assert!(score.data.drag.is_none(), "a modified press does not drag");
        let Claim::Take(take) = claim else {
            panic!("the press is the page's")
        };
        assert_eq!(
            take.events,
            Events::message(vec![
                OscType::String("element".into()),
                OscType::String("n2".into()),
                OscType::String("toggle".into()),
            ])
        );
        // the same again takes it out
        score.press(at(&score, ctrl.rect, 450.0, 250.0), &ctrl);
        assert_eq!(score.data.selected, vec!["n1".to_string()]);

        let mut shift = input(&metrics);
        shift.mods.shift = true;
        score.press(at(&score, shift.rect, 450.0, 250.0), &shift);
        assert_eq!(
            score.data.selected,
            vec!["n1".to_string(), "n2".to_string()]
        );
        // a list set from the owner is drawn whole, and read back as the list
        assert!(score.set("selected", &serde_json::json!(["n1", "n2"])));
        assert_eq!(
            score.info(),
            vec![("selected".into(), serde_json::json!(["n1", "n2"]))]
        );
        assert!(score.set("selected", &Value::from(r#"["n2"]"#)));
        assert_eq!(score.data.selected, vec!["n2".to_string()]);
    }

    /// **Only what has a pitch drags.** A slur on an editable page is selected
    /// like any element and a drag on it moves nothing: no displacement, no
    /// ledger lines, and nothing reported -- where a slur sits is the
    /// engraver's, and its ends are notes.
    #[test]
    fn a_drag_on_what_has_no_pitch_does_nothing() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = page(true);
        let props: Map<String, Value> = serde_json::from_str(
            r#"{"vb":[1000,1000],"step":90,"editable":true,
                "prims":[{"k":"fill","d":"M0 0 L400 0 L400 40 L0 40 Z","xf":[300,850,1,1],"id":"s1"}],
                "kinds":{"s1":"slur"}}"#,
        )
        .unwrap();
        score.data = ScoreData::parse(&props);
        let (x, y) = at(&score, input.rect, 500.0, 870.0);
        let pressed = score.press((x, y), &input);
        assert_eq!(
            score.data.selected.first().map(String::as_str),
            Some("s1"),
            "it is selected"
        );
        assert!(!matches!(pressed, Claim::Decline), "and says so");
        assert!(score.data.drag.is_none(), "but nothing is held");
        score.drag((x, y - 100.0), &input);
        assert!(score.data.drag.is_none());
        assert_eq!(score.release((x, y - 100.0), true, &input), Events::none());
    }

    /// A page that names no kinds -- a client from before them -- offers no
    /// drag at all, rather than guessing which ids have a pitch.
    #[test]
    fn a_page_naming_no_kinds_does_not_drag() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = page(true);
        score.data.kinds.clear();
        score.press(at(&score, input.rect, 150.0, 250.0), &input);
        assert_eq!(score.data.selected.first().map(String::as_str), Some("n1"));
        assert!(score.data.drag.is_none());
    }

    /// An editable page displaces the element as the drag crosses whole
    /// diatonic steps, and the release reports the intent in the owner's units
    /// -- the staff position it lands on, never pixels and never a displacement.
    #[test]
    fn an_editable_page_transposes_in_whole_steps() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = page(true);
        let press = at(&score, input.rect, 150.0, 250.0);
        score.press(press, &input);
        assert_eq!(score.data.drag.as_ref().map(|d| d.steps), Some(0));

        // Two steps up, in page units through the fit: dragging up is positive.
        let step_px = (score.data.step * score.data.fit(input.rect).sy) as f64;
        score.drag((press.0, press.1 - 2.0 * step_px), &input);
        assert_eq!(score.data.drag.as_ref().map(|d| d.steps), Some(2));

        // The note is engraved two steps below the staff's top line, so a drag
        // of two steps up lands it *on* that line: the payload is the position
        // reached (0), not the displacement (2). The two differ here on
        // purpose -- with the note engraved on the line they would coincide and
        // a relative payload would pass this test.
        assert_eq!(score.data.staff_position("n1"), Some(-2));
        let events = score.release((press.0, press.1 - 2.0 * step_px), true, &input);
        assert_eq!(
            events,
            Events::message(vec![
                OscType::String("transpose".into()),
                OscType::String("n1".into()),
                OscType::Int(0),
            ])
        );
        assert!(
            score.data.drag.is_some(),
            "the displacement stays drawn until the client's re-engraved page arrives"
        );
    }

    /// A drag that ends where it started asks for nothing and drops its
    /// preview -- the press was a selection after all.
    #[test]
    fn a_drag_that_moved_nothing_retires_on_release() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = page(true);
        let press = at(&score, input.rect, 150.0, 250.0);
        score.press(press, &input);
        assert_eq!(score.release(press, true, &input), Events::none());
        assert!(score.data.drag.is_none());
    }

    /// A swept page declares that it reads the clock and a still one does not
    /// -- the declaration that used to be a `live.rs` arm asking what kind of
    /// widget this was.
    #[test]
    fn a_swept_page_declares_that_it_reads_the_clock() {
        let mut score = page(false);
        assert!(!score.needs().clock);
        assert!(score.set("playhead_at", &Value::from(48_000.0)));
        assert!(score.needs().clock);
    }

    /// A re-engraved page keeps the host's own chrome -- the selection the user
    /// is editing, the playhead -- and retires the drag preview it answers.
    #[test]
    fn a_new_display_list_keeps_the_chrome_and_retires_the_preview() {
        let mut score = page(true);
        score.data.selected = vec!["n2".into()];
        score.data.playhead = 500.0;
        score.data.drag = Some(ScoreDrag {
            id: "n2".into(),
            steps: 3,
        });
        assert!(score.set(
            "display_list",
            &Value::from(r#"{"vb":[1000,400],"prims":[]}"#)
        ));
        assert_eq!(score.data.selected.first().map(String::as_str), Some("n2"));
        assert_eq!(score.data.playhead, 500.0);
        assert!(score.data.editable, "an editor stays an editor");
        assert!(score.data.drag.is_none());
        assert!(score.data.prims.is_empty(), "and the drawing was replaced");
    }
    /// **A press in note entry reports a place.** It names the staff, how far
    /// up it, and the element whose column it fell in -- and nothing else. A
    /// staff position is not a pitch until something knows the clef and the
    /// key, and the host knows neither.
    #[test]
    fn a_page_taking_note_entry_reports_where_a_press_landed() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = entry_page();

        // Right of both notes, on the staff: the second is the nearer column.
        // The top line is y=20 and a step is 90, so the middle line at y=380
        // is four steps below it.
        let claim = score.press(at(&score, input.rect, 700.0, 380.0), &input);
        assert_eq!(
            claim,
            Claim::events(Events::message(vec![
                OscType::String("enter".into()),
                OscType::String("n2".into()),
                OscType::Int(-4),
                OscType::Int(0),
            ]))
        );
    }

    /// **A press on a staff line, on a page that takes entry, writes.**
    ///
    /// The defect (found 2026-09-07 by the user, by eye, `notation/
    /// score_editor`): the engraver gives its staff lines the staff's own id,
    /// and a staff line is a hairline the width of the system -- the tightest
    /// box on the page, thinner than any notehead. With nothing sounding under
    /// the pointer the tightest box decides alone, so a press aimed at a line
    /// rather than at a space came back as `"element"` naming the staff, and a
    /// press meant to write was spent on a selection. It looked random from the
    /// window; it is exactly the presses that land on a line. Measured over one
    /// sitting: 64 wrote a quarter, 10 answered with the drawing.
    #[test]
    fn a_press_on_a_staff_line_writes_rather_than_selecting_the_staff() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = engraved_staff();
        score.data.entry = true;
        score.data.elements = ["n1", "n2"].iter().map(|s| s.to_string()).collect();

        // y = 380 is the middle line, and 700 is clear of both noteheads: dead
        // on the furniture, and the one press that used to answer with it.
        let claim = score.press(at(&score, input.rect, 700.0, 380.0), &input);
        assert_eq!(
            claim,
            Claim::events(Events::message(vec![
                OscType::String("enter".into()),
                OscType::String("n2".into()),
                OscType::Int(-4),
                OscType::Int(0),
            ])),
            "the line is a place to write, not a thing to select"
        );
        assert!(score.data.selected.is_empty(), "and it selected nothing");
    }

    /// **A modified press still selects in note entry**: a plain press on a
    /// staff writes, so what does not sound -- a slur, a dynamic -- is reached
    /// with Ctrl, or outside the mode, where a press selects.
    #[test]
    fn a_modified_press_still_selects_in_note_entry() {
        let metrics = Metrics::default();
        let mut input = input(&metrics);
        let props: Map<String, Value> = serde_json::from_str(
            r#"{"vb":[1000,1000],"step":90,"editable":true,"entry":true,
                "glyphs":{"E0A4":"M0 0 L100 0 L100 -100 L0 -100 Z"},
                "prims":[
                  {"k":"line","pts":[[0,20],[1000,20]],"w":4,"id":"staff1"},
                  {"k":"line","pts":[[0,200],[1000,200]],"w":4,"id":"staff1"},
                  {"k":"line","pts":[[0,380],[1000,380]],"w":4,"id":"staff1"},
                  {"k":"line","pts":[[0,560],[1000,560]],"w":4,"id":"staff1"},
                  {"k":"line","pts":[[0,740],[1000,740]],"w":4,"id":"staff1"},
                  {"k":"glyph","cp":"E0A4","xf":[100,200,1,-1],"id":"n1"},
                  {"k":"glyph","cp":"E0A4","xf":[700,900,1,-1],"id":"dyn1"}]}"#,
        )
        .unwrap();
        let mut score = Score {
            data: ScoreData::parse(&props),
            origin_y: None,
            typing: None,
            kept: Default::default(),
            item_menu: Vec::new(),
            part_menus: Default::default(),
        };
        // Only the notehead sounds; the dynamic is drawn and named like any
        // other element of the score.
        score.data.elements = ["n1"].iter().map(|s| s.to_string()).collect();
        assert!(
            score.data.staff_ids.contains("staff1"),
            "the staff's own lines were recognized"
        );
        assert!(
            !score.data.staff_ids.contains("dyn1"),
            "and a glyph is not one of them"
        );

        // plain, the press under the staff is an entry
        let plain = score.press(at(&score, input.rect, 750.0, 950.0), &input);
        assert!(format!("{plain:?}").contains("\"enter\""), "{plain:?}");
        // with Ctrl, it selects the dynamic
        input.mods.ctrl = true;
        score.press(at(&score, input.rect, 750.0, 950.0), &input);
        assert_eq!(
            score.data.selected.first().map(String::as_str),
            Some("dyn1"),
            "a modified press on the dynamic selects it"
        );
    }

    /// ...and a page that is **not** taking entry still selects the staff,
    /// because selecting one is a legitimate thing a score editor does. What
    /// the fix refuses is a *write* being spent on it.
    #[test]
    fn a_read_only_page_still_selects_the_staff_under_the_pointer() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = engraved_staff();
        score.data.elements = ["n1", "n2"].iter().map(|s| s.to_string()).collect();
        score.press(at(&score, input.rect, 700.0, 380.0), &input);
        assert_eq!(
            score.data.selected.first().map(String::as_str),
            Some("staff1"),
            "no entry on this page: the press has nothing else to be"
        );
    }

    /// **A staff is named by its place in its system, not down the page.** The
    /// two differ the moment a score wraps, and a two-staff score whose third
    /// system reported staff 4 was naming a staff no model has.
    #[test]
    fn a_wrapped_score_names_the_staff_of_its_system() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        // Two systems of two staves each, and the client's own reading of which
        // staves belong to which system.
        let props: Map<String, Value> = serde_json::from_str(
            r#"{"vb":[1000,5000],"step":90,"entry":true,"elements":["n1"],
                "systems":[[20,1740],[2500,4520]],
                "glyphs":{"E0A4":"M0 0 L100 0 L100 -100 L0 -100 Z"},
                "prims":[
                  {"k":"line","pts":[[0,20],[1000,20]],"w":4},
                  {"k":"line","pts":[[0,200],[1000,200]],"w":4},
                  {"k":"line","pts":[[0,380],[1000,380]],"w":4},
                  {"k":"line","pts":[[0,560],[1000,560]],"w":4},
                  {"k":"line","pts":[[0,740],[1000,740]],"w":4},
                  {"k":"line","pts":[[0,1020],[1000,1020]],"w":4},
                  {"k":"line","pts":[[0,1200],[1000,1200]],"w":4},
                  {"k":"line","pts":[[0,1380],[1000,1380]],"w":4},
                  {"k":"line","pts":[[0,1560],[1000,1560]],"w":4},
                  {"k":"line","pts":[[0,1740],[1000,1740]],"w":4},
                  {"k":"line","pts":[[0,2500],[1000,2500]],"w":4},
                  {"k":"line","pts":[[0,2680],[1000,2680]],"w":4},
                  {"k":"line","pts":[[0,2860],[1000,2860]],"w":4},
                  {"k":"line","pts":[[0,3040],[1000,3040]],"w":4},
                  {"k":"line","pts":[[0,3220],[1000,3220]],"w":4},
                  {"k":"line","pts":[[0,3800],[1000,3800]],"w":4},
                  {"k":"line","pts":[[0,3980],[1000,3980]],"w":4},
                  {"k":"line","pts":[[0,4160],[1000,4160]],"w":4},
                  {"k":"line","pts":[[0,4340],[1000,4340]],"w":4},
                  {"k":"line","pts":[[0,4520],[1000,4520]],"w":4},
                  {"k":"glyph","cp":"E0A4","xf":[100,200,1,-1],"id":"n1"}]}"#,
        )
        .unwrap();
        let mut score = Score {
            data: ScoreData::parse(&props),
            origin_y: None,
            typing: None,
            kept: Default::default(),
            item_menu: Vec::new(),
            part_menus: Default::default(),
        };
        assert_eq!(score.data.staves.len(), 4, "four staves drawn");
        // A press on the *second* system's lower staff is staff 1 of the score
        // -- it is the fourth staff down the page, and that is not its name.
        let claim = score.press(at(&score, input.rect, 700.0, 4340.0), &input);
        assert_eq!(
            claim,
            Claim::events(Events::message(vec![
                OscType::String("enter".into()),
                OscType::String(String::new()),
                OscType::Int(-6),
                OscType::Int(1),
            ]))
        );
    }

    /// **Note entry survives a re-engrave**, which is not a detail: answering
    /// an insertion *is* a new display list, so a page that lost the flag there
    /// took one note and then silently stopped taking any.
    #[test]
    fn a_re_engraved_page_still_takes_note_entry() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = entry_page();
        let page: Map<String, Value> = serde_json::from_str(
            r#"{"vb":[1000,1000],"step":90,
                "glyphs":{"E0A4":"M0 0 L100 0 L100 -100 L0 -100 Z"},
                "elements":["n1"],
                "prims":[
                  {"k":"line","pts":[[0,20],[1000,20]],"w":4},
                  {"k":"line","pts":[[0,200],[1000,200]],"w":4},
                  {"k":"line","pts":[[0,380],[1000,380]],"w":4},
                  {"k":"line","pts":[[0,560],[1000,560]],"w":4},
                  {"k":"line","pts":[[0,740],[1000,740]],"w":4},
                  {"k":"glyph","cp":"E0A4","xf":[100,200,1,-1],"id":"n1"}]}"#,
        )
        .unwrap();
        assert!(Element::set(
            &mut score,
            "display_list",
            &Value::Object(page)
        ));
        let claim = score.press(at(&score, input.rect, 700.0, 380.0), &input);
        assert_eq!(
            claim,
            Claim::events(Events::message(vec![
                OscType::String("enter".into()),
                OscType::String("n1".into()),
                OscType::Int(-4),
                OscType::Int(0),
            ]))
        );
    }

    /// **The gesture is opt-in, and not a second meaning for `editable`.** On
    /// every other page a press on blank paper clears the selection, so a page
    /// that never asked for note entry must keep doing exactly that.
    #[test]
    fn a_page_that_did_not_ask_for_note_entry_only_clears_the_selection() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = page(true);
        score.data.elements = ["n1", "n2"].iter().map(|s| s.to_string()).collect();
        score.press(at(&score, input.rect, 150.0, 200.0), &input);
        assert_eq!(score.data.selected.first().map(String::as_str), Some("n1"));

        let claim = score.press(at(&score, input.rect, 700.0, 380.0), &input);
        assert_eq!(
            claim,
            Claim::Pass(Events::message(vec![
                OscType::String("element".into()),
                OscType::String(String::new()),
            ])),
            "the selection is cleared, as it always was"
        );
    }

    /// **In note entry a press on a note is an entry too**: it names the
    /// note's column, which is how a chord is built by pressing another line
    /// or space where the note is -- and it never drags.
    #[test]
    fn in_note_entry_a_press_on_a_note_names_its_column() {
        let metrics = Metrics::default();
        let input = input(&metrics);
        let mut score = entry_page();
        let claim = score.press(at(&score, input.rect, 150.0, 200.0), &input);
        assert_eq!(
            claim,
            Claim::events(Events::message(vec![
                OscType::String("enter".into()),
                OscType::String("n1".into()),
                OscType::Int(-2),
                OscType::Int(0),
            ]))
        );
        assert!(score.data.drag.is_none(), "and nothing is dragged");
    }
}
