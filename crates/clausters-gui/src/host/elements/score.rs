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

use crate::host::graphics::score::{Entry, ScoreColors, ScoreData, ScoreDrag, TextEditing};
use crate::host::graphics::textedit;
use crate::host::pointer::Pointer;
use crate::host::widget::element::{Claim, Ctx, Element, Events, Input, Key, KeyInput, Needs};
use crate::host::widget::parse;
use clausters_gui_draw::draw::Draw;

/// An engraved page, plus the one thing a page does not carry: where the pitch
/// drag in flight was pressed.
#[derive(Debug, Clone)]
pub struct Score {
    pub data: ScoreData,
    /// The press this drag started from, in window pixels -- the origin the
    /// step count is measured from, so it is absolute from the snapshot rather
    /// than accumulated. `None` when no drag is in flight.
    origin_y: Option<f64>,
    /// **What a press inside the text being typed over selected**, and by
    /// what unit, while it is held: a drag from there extends the selection
    /// as a field's does.
    held: Option<((usize, usize), textedit::Unit)>,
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
}

/// **What a part of the page's ink is drawn from**: where the page is and in
/// what, and -- for a part a drag or a text being typed over reaches
/// (`ScoreData::moved_parts`) -- that state.
#[derive(PartialEq)]
struct PageKey {
    rect: clausters_gui_draw::rect::Rect,
    clip: Option<clausters_gui_draw::rect::Rect>,
    colors: ScoreColors,
    ink: clausters_gui_draw::paint::Ink,
    text: u64,
    state: Option<(
        Option<crate::host::graphics::score::ScoreDrag>,
        Option<crate::host::graphics::score::TextEditing>,
    )>,
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(Score {
        data: ScoreData::parse(props),
        origin_y: None,
        held: None,
        kept: Default::default(),
    }))
}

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
        let Some(edit) = self.data.editing.take() else {
            return Events::none();
        };
        if self.data.text_of(&edit.id) == Some(edit.value.as_str()) {
            return Events::none();
        }
        Events::message(vec![
            OscType::String("text".into()),
            OscType::String(edit.id),
            OscType::String(edit.value),
        ])
    }
}

impl Element for Score {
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
                    data.editing = keep.editing.filter(|edit| data.text_of(&edit.id).is_some());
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
        mesh.rect(ctx.rect, theme.panel);
        let colors = ScoreColors {
            ink: theme.text,
            playhead: theme.playhead,
            selection: theme.selection,
        };
        // what the hand marks, under the ink and drawn fresh: a press that
        // selects changes these and nothing kept
        self.data.render_marks(mesh, ctx.rect, ctx.clip, colors);
        // the ink in parts, a staff each: a drag or a text typed over draws
        // the parts it reaches again, and every other part is copied
        let moved = self.data.moved_parts();
        let parts = self.data.ink_parts();
        self.kept.keep(parts);
        for part in 0..parts {
            let key = PageKey {
                rect: ctx.rect,
                clip: ctx.clip,
                colors,
                ink: mesh.ink(),
                text: clausters_gui_draw::font::generation(),
                state: moved.contains(&part).then(|| self.data.ink_state()),
            };
            self.kept.draw(mesh, part, key, |page| {
                self.data
                    .render_ink_part(page, ctx.rect, ctx.clip, colors, part);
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

    /// Only while a text is being typed over: every other key of a page is a
    /// command.
    fn takes_text(&self) -> bool {
        self.data.editing.is_some()
    }

    /// **The keys of a text being typed over.** Enter writes it, Escape
    /// leaves it as it was, and the rest edit the line as a field's do. With
    /// no text in hand a page has no key of its own.
    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        let edit = self.data.editing.as_mut()?;
        match key {
            Key::Enter => Some(self.finish()),
            Key::Escape => {
                self.data.editing = None;
                Some(Events::none())
            }
            // Tab is the ring's, and moving the focus writes the text
            Key::Tab => None,
            // a key that edits nothing -- a chord that is the window's -- goes on
            _ => super::text::edit_key(&mut edit.value, &mut edit.caret, false, key, input)
                .map(|_| Events::none()),
        }
    }

    fn blur(&mut self) -> Events {
        self.finish()
    }

    /// **What a press would do, by what it lands on**, in the press's order:
    /// note entry writes on a staff, what has a pitch is carried up and down
    /// it, anything else is a click, and a press that says nothing is the
    /// container's, which pans the page.
    fn pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        // the I-beam over the text being typed over, a field's; the arrow off
        // it, where a press writes the text and ends it
        if self.data.editing.is_some() {
            return Some(match self.data.typed_at(input.rect, at) {
                Some(_) => Pointer::Text,
                None => Pointer::Default,
            });
        }
        if self.entry_at(at, input).is_some() {
            return Some(Pointer::Draw);
        }
        let picked = self.element_at(at, input);
        let mode = Mode::of(input);
        if self.carries(picked, mode) {
            return Some(Pointer::Grab);
        }
        self.reselects(picked, mode).then_some(Pointer::Default)
    }

    fn held_pointer(&self, _input: &Input) -> Option<Pointer> {
        if self.held.is_some() {
            return Some(Pointer::Text);
        }
        self.origin_y.map(|_| Pointer::Grabbing)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        // A press names the engraved element under it by its MEI id -- the same
        // id the client engraved from, so a driver resolves it in its own
        // score. Pressing blank paper clears the selection.
        let picked = self.element_at(at, input).map(str::to_string);
        // **A press on the text being typed over is a field's**: one places
        // the caret, two select a word, three the line, Shift extends what
        // is selected, and holding it selects by the same unit
        // (`textedit`'s one selection model), where the text is drawn.
        if let Some(pos) = self.data.typed_at(input.rect, at)
            && let Some(edit) = self.data.editing.as_mut()
        {
            textedit::clamp(&edit.value, &mut edit.caret);
            let (span, unit) = if input.mods.shift && input.clicks == 1 {
                let from = edit.caret.anchor.unwrap_or(edit.caret.pos);
                ((from, from), textedit::Unit::Char)
            } else {
                let unit = textedit::Unit::of_clicks(input.clicks);
                (textedit::unit_at(&edit.value, pos, unit), unit)
            };
            edit.caret = textedit::extend_by(&edit.value, span, pos, textedit::Unit::Char);
            self.held = Some((span, unit));
            return Claim::take();
        }
        // **A press elsewhere while a text is being typed over ends it**,
        // written: the hand went elsewhere on the page, and that is all this
        // press says -- it selects nothing and writes no note, unless it is
        // the double click that takes up another text.
        let typing = self.data.editing.is_some();
        let written = self.finish();
        // **A double click on a text of the page types over it, where it is
        // drawn**: the whole of it selected, as a field's is when it is
        // entered. Only on a page that edits, and only a text -- a title, a
        // name, a footnote -- which is what the page draws as a string.
        if self.data.editable
            && input.clicks >= 2
            && let Some(id) = picked.as_deref()
            && let Some(text) = self.data.text_of(id)
        {
            let value = text.to_string();
            let mut caret = textedit::Caret::default();
            textedit::select_all(&value, &mut caret);
            self.data.editing = Some(TextEditing {
                id: id.to_string(),
                value,
                caret,
            });
            return Claim::events(written);
        }
        if typing {
            return Claim::events(written);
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
                let mut report = vec![
                    OscType::String("element".into()),
                    OscType::String(picked.unwrap_or_default()),
                ];
                // a plain press says only what it picked, as it always has
                if let Some(word) = mode.word() {
                    report.push(OscType::String(word.into()));
                }
                Claim::events(Events::message(report))
            }
            (false, true) => Claim::take(),
        }
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        // Absolute from the press, quantized to whole steps: the page is
        // redrawn only when the drag crosses one, so the pixels between two
        // pitches cost nothing. Nothing is reported until the release -- what
        // travels is the finished intent.
        if let Some((span, unit)) = self.held {
            // off the text too, as a field's selection follows the pointer
            let pos = self.data.typed_toward(input.rect, at.0);
            if let (Some(pos), Some(edit)) = (pos, self.data.editing.as_mut()) {
                edit.caret = textedit::extend_by(&edit.value, span, pos, unit);
            }
            return Events::none();
        }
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
        self.held = None;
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
    use crate::host::widget::element::Mods;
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
            mesh.rect(Rect::new(0.0, 0.0, 400.0, 400.0), theme.panel);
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
            held: None,
            kept: Default::default(),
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
            single.rect(Rect::new(0.0, 0.0, 400.0, 400.0), theme.panel);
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
            );
            assert!(frame.near(&single, 0.0), "the single pass, {steps} steps");
        }
    }

    fn page(editable: bool) -> Score {
        Score {
            data: ScoreData::parse(&page_props(editable)),
            origin_y: None,
            held: None,
            kept: Default::default(),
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
            held: None,
            kept: Default::default(),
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
            held: None,
            kept: Default::default(),
        }
    }

    /// The keys `keys`, typed at `score` one after another: what the last
    /// answered.
    fn typed(score: &mut Score, keys: &[Key]) -> Option<Events> {
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut last = None;
        for key in keys {
            let mut input = KeyInput {
                mods: Mods::default(),
                clipboard: &mut clipboard,
                cursor: None,
                now_ms: 0.0,
            };
            last = score.key(key, &mut input);
        }
        last
    }

    /// **A double click on a text of the page types over it, where it is
    /// drawn.** The whole of it is selected, so the first key replaces it;
    /// Enter reports what it now says under the element's id, which is the
    /// intent whoever owns the score writes; and the page goes back to
    /// drawing what it engraved until that owner answers.
    #[test]
    fn a_double_click_on_a_text_types_over_it_and_enter_writes_it() {
        let metrics = Metrics::default();
        let mut once = input(&metrics);
        let mut score = titled();
        assert!(score.accepts_focus() && !score.takes_text());
        let on_title = at(&score, once.rect, 500.0, 270.0);
        // one press selects it, as it selects any element
        assert!(matches!(score.press(on_title, &once), Claim::Take(_)));
        assert!(score.data.editing.is_none());
        // the second of a double click takes it up, all of it selected
        once.clicks = 2;
        score.press(on_title, &once);
        let edit = score
            .data
            .editing
            .clone()
            .expect("the title is being typed over");
        assert_eq!(
            (edit.id.as_str(), edit.value.as_str()),
            ("t-title", "A title")
        );
        assert_eq!(edit.caret.selection(), Some((0, 7)));
        assert!(score.takes_text(), "its keys are characters now");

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
        assert_eq!(score.data.editing.as_ref().unwrap().value, "N");
        assert_eq!(
            typed(&mut score, &[Key::Char('e'), Key::Char('w'), Key::Enter]),
            Some(Events::message(vec![
                OscType::String("text".into()),
                OscType::String("t-title".into()),
                OscType::String("New".into()),
            ]))
        );
        assert!(score.data.editing.is_none() && !score.takes_text());
        // with no text in hand a page has no key of its own
        assert_eq!(typed(&mut score, &[Key::Char('x')]), None);
    }

    /// **Escape leaves the text as it was, and going elsewhere writes it**:
    /// the focus leaving the page, or a press somewhere else on it -- which is
    /// spent on ending the edit and selects nothing. A text left as it was is
    /// not reported at all.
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
        assert!(score.data.editing.is_none(), "Escape leaves it");
        assert_eq!(score.blur(), Events::none(), "and nothing was written");

        // the focus goes: what was typed is written
        score.press(on_title, &twice);
        typed(&mut score, &[Key::Char('B')]);
        assert_eq!(score.blur(), written("B"));

        // a press elsewhere on the page: written, and that is all it says
        score.press(on_title, &twice);
        typed(&mut score, &[Key::Char('C')]);
        let once = input(&metrics);
        let elsewhere = at(&score, once.rect, 100.0, 900.0);
        assert_eq!(score.press(elsewhere, &once), Claim::events(written("C")));

        // taken up and left untouched, it says nothing
        score.press(on_title, &twice);
        assert_eq!(typed(&mut score, &[Key::Enter]), Some(Events::none()));

        // and a page that does not edit takes up no text
        let mut reading = titled();
        reading.data.editable = false;
        reading.press(on_title, &twice);
        assert!(reading.data.editing.is_none() && !reading.accepts_focus());
    }

    /// **A press on the text being typed over is a field's**, where it is
    /// drawn: one places the caret there, two select the word, Shift
    /// extends from where the caret was, and a drag selects to the pointer,
    /// off the text too. None of it ends the typing or says anything; the
    /// pointer over the text is the I-beam, and off it the arrow, where a
    /// press writes the text.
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
        assert!(score.data.editing.is_some());
        // the pixel of the title's row where a caret at `byte` stands
        let y = on_title.1;
        let x_of = |score: &Score, byte: usize| {
            (0..rect.w as i32)
                .map(f64::from)
                .find(|x| score.data.typed_at(rect, (*x, y)) == Some(byte))
                .unwrap_or_else(|| panic!("no pixel places the caret at {byte}"))
        };
        let caret = |score: &Score| score.data.editing.as_ref().unwrap().caret;
        let (x2, x4) = (x_of(&score, 2), x_of(&score, 4));
        assert_eq!(score.pointer((x4, y), &once), Some(Pointer::Text));
        assert_eq!(score.pointer((x4, 0.0), &once), Some(Pointer::Default));

        // one press places the caret, and the typing goes on there
        assert_eq!(score.press((x4, y), &once), Claim::take());
        score.release((x4, y), true, &once);
        assert_eq!(
            caret(&score),
            textedit::Caret {
                pos: 4,
                anchor: None
            }
        );
        typed(&mut score, &[Key::Char('X')]);
        assert_eq!(score.data.editing.as_ref().unwrap().value, "A tiXtle");

        // two select the word under it
        score.press((x2, y), &twice);
        score.release((x2, y), true, &twice);
        assert_eq!(caret(&score).selection(), Some((2, 8)));

        // Shift extends from where the caret was
        score.press((x4, y), &once);
        score.release((x4, y), true, &once);
        let x1 = x_of(&score, 1);
        assert_eq!(score.press((x1, y), &shift), Claim::take());
        score.release((x1, y), true, &shift);
        assert_eq!(caret(&score).selection(), Some((1, 4)));

        // a drag selects to the pointer, past the text's end too
        score.press((x2, y), &once);
        assert_eq!(score.held_pointer(&once), Some(Pointer::Text));
        assert_eq!(score.drag((rect.w as f64, y), &once), Events::none());
        score.release((rect.w as f64, y), true, &once);
        assert_eq!(caret(&score).selection(), Some((2, 8)));
        assert_eq!(score.held_pointer(&once), None);
        assert!(score.data.editing.is_some(), "still typed over");
    }

    /// A text being typed over is drawn as it stands, with its caret -- and a
    /// re-engraved page keeps it in hand only while it still draws that text.
    #[test]
    fn the_text_in_hand_is_drawn_and_survives_a_page_that_still_has_it() {
        use crate::host::graphics::score::ScoreColors;
        use clausters_gui_draw::paint::Mesh;

        let metrics = Metrics::default();
        let mut twice = input(&metrics);
        twice.clicks = 2;
        let mut score = titled();
        let rect = twice.rect;
        let colors = ScoreColors {
            ink: [1.0; 4],
            playhead: [1.0; 4],
            selection: [1.0; 4],
        };
        let drawn = |score: &Score| {
            let mut mesh = Mesh::new();
            score.data.render(&mut mesh, rect, None, -1.0, colors);
            mesh.vertex_count()
        };
        let plain = drawn(&score);
        score.press(at(&score, rect, 500.0, 270.0), &twice);
        assert!(drawn(&score) > plain, "the selection band and the caret");

        // the owner's answer to another edit: the same page again
        let again = serde_json::json!({"vb": [1000, 1000], "step": 90, "glyphs": {},
            "prims": [{"k": "text", "s": "A title", "x": 500, "y": 300, "size": 100,
                       "anchor": "middle", "id": "t-title"}]});
        assert!(score.set("display_list", &again));
        assert!(score.data.editing.is_some());
        // a page without that text lets go of it
        let gone = serde_json::json!({"vb": [1000, 1000], "step": 90, "glyphs": {}, "prims": []});
        assert!(score.set("display_list", &gone));
        assert!(score.data.editing.is_none());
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

        // Blank paper clears it, and says so.
        let claim = score.press(at(&score, input.rect, 900.0, 380.0), &input);
        assert_eq!(
            claim,
            Claim::events(Events::message(vec![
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
            held: None,
            kept: Default::default(),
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
            held: None,
            kept: Default::default(),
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
            Claim::events(Events::message(vec![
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
