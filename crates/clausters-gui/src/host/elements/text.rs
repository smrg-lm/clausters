//! `text` -- an editable field: the leaf whose state is a **caret**.
//!
//! The one leaf that reads the keyboard, and the reason the focus seam exists.
//! What it holds between keystrokes is not a value the script sent: it is where
//! the insertion point is and what is selected, which no `/gui_set` writes and
//! no `/gui_query` reports. That lived on the widget's enum arm, and the editing
//! itself lived in the gesture machine -- a whole parallel path through the
//! host's *one* focused field, because a `WidgetKind` arm cannot own a caret and
//! the machine had nowhere else to put the arms.
//!
//! Here the field owns both. [`Element::key`] is the editing that used to be
//! `gestures::keys::text_key`, moved verbatim onto the type that holds the
//! string; [`Element::press`] drops the caret where the click landed and
//! [`Element::drag`] extends the selection from it, so the drag's anchor is a
//! field of this struct rather than a variant of the machine's `Drag`. The
//! *model* stays [`crate::host::graphics::textedit`] -- pure caret arithmetic
//! over a `String`, unit-tested without a window -- and the drawing stays
//! [`controls::field`], which is the same rule every ported leaf follows: the
//! element owns its state, not its geometry.
//!
//! **What is selected can be given** (its `select` prop, `[start, end]` in
//! characters, or one offset for the caret alone): a field that opens
//! holding a name selects the part that is typed over -- a save's stem --
//! as a platform's dialog does. It is carried out once, like a key, and
//! kept nowhere.
//!
//! **Every content change delivers**, exactly as a numeric control delivers on
//! every drag step -- never gated on Enter. A single-line field ignores Enter
//! altogether, because there is nothing for it to mean when the value has
//! already been sent.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;
use clausters_editing::verbs::{self, ActionState, ActionTarget, Verb as ActionVerb};

use crate::host::graphics::controls;
use crate::host::graphics::textedit::{self, Caret, Steps, Unit};
use crate::host::pointer::Pointer;
use crate::host::widget::element::{
    Claim, Control, Ctx, Element, Events, HitArea, Input, Key, KeyInput, Mods, Verb,
};
use crate::host::widget::size::{Natural, control_box, label_strip, text_box};
use crate::host::widget::{TextSize, parse};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// **The room a single-line field keeps at least**: four figures, enough to
/// see what is typed around the caret while the rest scrolls.
const FLOOR_TEXT: &str = "0000";

/// An editable text-entry field: the string, how it is presented, and -- while
/// it is being edited -- the caret and the selection anchor.
#[derive(Debug, Clone)]
pub struct Text {
    pub value: String,
    pub label: Option<String>,
    caption: controls::CaptionPlace,
    pub text_size: TextSize,
    /// Whether Enter inserts a newline and the field draws a block of rows
    /// (a text *surface*) instead of one scrolling line.
    pub multiline: bool,
    /// The `lines` prop: how many a multiline field is tall, where nothing
    /// else says its height.
    lines: Option<f64>,
    /// The `invalid` prop: what it holds is refused, and its edge says so in
    /// the destructive role.
    pub invalid: bool,
    /// The `placeholder` prop: the words it shows, quieter, while it holds
    /// none.
    pub placeholder: Option<String>,
    /// **View state**, never parsed from or sent over the wire: the insertion
    /// point and the selection, meaningful only while the field is focused.
    caret: Caret,
    /// What the press selected and the unit it selected by, while a drag is
    /// extending it: a caret's point for one click, a word for two, a line
    /// for three -- and the drag grows the selection by the same unit.
    held: Option<((usize, usize), Unit)>,
    /// **The field's own history**: what it held before each change, and
    /// what an undo took back, for a redo. View state like the caret: a
    /// `/gui_set` of the value starts it over.
    history: Steps<Held>,
    /// **The texts it has held since the focus came**, each reported as it was
    /// typed: an owner that composes the window again states the one it had
    /// heard by then, which is no text of its own ([`Element::carry_view`]).
    heard: Vec<String>,
    /// **The width its text was last drawn in, and its size**, which is where
    /// a line of several rows breaks: what the arrows walk by.
    drawn: std::cell::Cell<(f32, f32)>,
}

/// A step of a text field's history: a field's text is short, so a step is
/// the whole value it held, with the caret where it stood.
type Held = (String, Caret);

/// What a field's history records of a change: the value before it, which a
/// run of typing keeps from its first character.
fn change(history: &mut Steps<Held>, before: Held, typed: bool) {
    history.record(before, typed, |_, _| {});
}

/// What an editable text holds that its editing verbs ask for.
pub(super) struct Has {
    pub undo: bool,
    pub redo: bool,
    pub selection: bool,
}

/// **What an editable text answers of the editing verbs**, the field's and
/// the code element's alike: undo and redo walk its own history, a cut, a
/// copy and a delete need selected text, a paste something on the
/// clipboard; any other verb is not the text's. A refusal to walk names
/// `holder` (`"the field"`), or says only that there is nothing.
pub(super) fn text_state(
    verb: &ActionVerb,
    target: ActionTarget,
    clipboard: &crate::host::clipboard::Clip,
    has: Has,
    holder: Option<&str>,
) -> Option<ActionState> {
    if !verbs::text_action(verb.name) {
        return None;
    }
    let nothing = |what: &str| match holder {
        Some(holder) => format!("{holder} has nothing to {what}"),
        None => format!("there is nothing to {what}"),
    };
    let mut state = ActionState::new(verb, target);
    match verb.name {
        "undo" if !has.undo => state.refuse(&nothing("undo")),
        "redo" if !has.redo => state.refuse(&nothing("redo")),
        "cut" | "copy" | "delete" if !has.selection => state.refuse("no text is selected"),
        "paste" if clipboard.is_empty() => state.refuse("the clipboard is empty"),
        _ => {}
    }
    Some(state)
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

fn from_props(props: &Map<String, Value>) -> Text {
    let mut text = Text {
        value: props
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        label: parse::label(props),
        caption: controls::CaptionPlace::of(props),
        text_size: parse::text_size(props),
        lines: props.get("lines").and_then(parse::line_count),
        multiline: props
            .get("multiline")
            .and_then(parse::truthy)
            .unwrap_or(false),
        invalid: props
            .get("invalid")
            .and_then(parse::truthy)
            .unwrap_or(false),
        placeholder: props
            .get("placeholder")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        caret: Caret::default(),
        held: None,
        history: Steps::default(),
        heard: Vec::new(),
        drawn: std::cell::Cell::default(),
    };
    if let Some(v) = props.get("select") {
        text.select(v);
    }
    text
}

/// The byte offset of character `n` in `s`, or its end.
fn byte_at(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

impl Text {
    /// **A line typed in place** ([`super::in_place::InPlace`]): it holds
    /// `value`, the characters `selected` (`[start, end)`) selected.
    pub(super) fn line(value: &str, selected: (usize, usize), text_size: TextSize) -> Text {
        let mut props = Map::new();
        props.insert("value".into(), Value::from(value));
        let mut text = from_props(&props);
        text.text_size = text_size;
        text.select(&Value::from(vec![selected.0, selected.1]));
        text
    }

    /// **What is selected, given**: `[start, end]` in characters, the caret
    /// at the end, or one offset for the caret alone. `false` for a value
    /// that is neither.
    fn select(&mut self, v: &Value) -> bool {
        let n = |v: &Value| v.as_f64().map(|x| x.max(0.0) as usize);
        let (from, to) = match v {
            Value::Array(ends) => match (ends.first().and_then(n), ends.get(1).and_then(n)) {
                (Some(a), Some(b)) => (a, b),
                _ => return false,
            },
            Value::String(text) => match serde_json::from_str::<Value>(text) {
                Ok(list @ Value::Array(_)) => return self.select(&list),
                _ => return false,
            },
            other => match n(other) {
                Some(at) => (at, at),
                None => return false,
            },
        };
        self.caret = Caret {
            pos: byte_at(&self.value, to),
            anchor: Some(byte_at(&self.value, from)),
        };
        textedit::clamp(&self.value, &mut self.caret);
        true
    }

    /// The caret offset a point lands on, reconstructing the layout the
    /// renderer drew through -- so a click lands on the glyph it points at.
    fn caret_at(&self, at: (f64, f64), input: &Input) -> usize {
        controls::caret_at(
            self.cell(input.rect, input.scale, input.metrics),
            &self.value,
            self.caption.over(self.label.is_some()),
            self.text_size.at(input.metrics, input.scale),
            self.multiline,
            self.caret,
            at.0,
            at.1,
            input.metrics,
        )
    }

    /// The field's value as the one thing it reports.
    /// One step of the field's history, delivered as any change of its value
    /// is; nothing when there is nothing to step over.
    fn step(&mut self, redo: bool) -> Events {
        let Some((value, caret)) = self.history.take(redo) else {
            return Events::none();
        };
        let now = (std::mem::replace(&mut self.value, value), self.caret);
        self.history.put(now, redo);
        self.caret = caret;
        self.events()
    }

    fn events(&self) -> Events {
        Events::value(OscType::String(self.value.clone()))
    }

    /// **Draws the field in `rect`** at `scale`, in its own box: the caret
    /// and the selection only while it is `focused`, since unfocused the
    /// value is text like any other.
    pub(super) fn draw_in(&self, d: &mut Draw, rect: Rect, scale: f32, focused: bool) {
        let size = self.text_size.at(d.m, scale);
        let label = self.label.as_deref();
        let (over, rect) = self.caption.draw(d, label, rect, size, scale);
        let width = controls::field_text_w(rect, over.is_some(), size, d.m);
        self.drawn.set((width, size));
        controls::field_with(
            d,
            &self.value,
            over,
            rect,
            self.text_size.at(d.m, scale),
            self.multiline,
            focused.then_some(self.caret),
            controls::FieldLook {
                invalid: self.invalid,
                placeholder: self.placeholder.as_deref(),
                ..controls::FieldLook::default()
            },
        );
    }
}

impl Text {
    /// The field's own cell of `rect`, a caption beside it taken off.
    fn cell(&self, rect: Rect, scale: f32, m: &Metrics) -> Rect {
        let size = self.text_size.at(m, scale);
        self.caption
            .cell(rect, self.label.as_deref(), size, m, scale)
    }

    /// The caret and what is selected, for an owner that draws the text
    /// itself ([`super::in_place::InPlace`]).
    // read only through `InPlace::caret`, whose one owner is built with
    // notation
    #[cfg_attr(not(feature = "notation"), allow(dead_code))]
    pub(super) fn caret(&self) -> Caret {
        self.caret
    }

    /// **A press that landed at byte `pos`**: one click places the caret,
    /// two select a word, three a line, and Shift+click extends what is
    /// selected to it, from the end the selection was made from. The press
    /// is held, so a drag ([`Text::drag_to`]) extends by the same unit.
    pub(super) fn press_at(&mut self, pos: usize, input: &Input) {
        textedit::clamp(&self.value, &mut self.caret);
        let pos = pos.min(self.value.len());
        if input.mods.shift && input.clicks == 1 {
            let from = self.caret.anchor.unwrap_or(self.caret.pos);
            self.caret = textedit::extend_by(&self.value, (from, from), pos, Unit::Char);
            self.held = Some(((from, from), Unit::Char));
            return;
        }
        let unit = Unit::of_clicks(input.clicks);
        let span = textedit::unit_at(&self.value, pos, unit);
        self.caret = textedit::extend_by(&self.value, span, pos, Unit::Char);
        self.held = Some((span, unit));
    }

    /// **A drag from a held press, to byte `pos`**: the selection extended
    /// by the unit the press selected by.
    pub(super) fn drag_to(&mut self, pos: usize) {
        let Some((span, unit)) = self.held else {
            return;
        };
        // An empty selection keeps no anchor, so a click-and-return draws no
        // highlight.
        self.caret = textedit::extend_by(&self.value, span, pos.min(self.value.len()), unit);
    }

    /// **The middle button at byte `pos`**: the caret goes there and `text`
    /// is put there -- one line of it in a single-line field, as a paste is.
    pub(super) fn paste_into(&mut self, pos: usize, text: &str) -> Events {
        textedit::clamp(&self.value, &mut self.caret);
        self.caret = Caret {
            pos: pos.min(self.value.len()),
            anchor: None,
        };
        textedit::clamp(&self.value, &mut self.caret);
        let text = if self.multiline {
            text.to_string()
        } else {
            text.replace('\n', " ")
        };
        let before = (self.value.clone(), self.caret);
        if textedit::insert(&mut self.value, &mut self.caret, &text) {
            change(&mut self.history, before, false);
            self.events()
        } else {
            Events::none()
        }
    }
}

/// **The keys that edit a line of text**, over a string and its caret: what a
/// field does with a key, as a function of the two, so that anything typed
/// into -- a field, a text of an engraved page edited where it is drawn -- is
/// typed into the same way. `Some(changed)` is consumed, `changed` saying
/// whether the string moved; `None` is a key that edits nothing and goes on
/// (Tab, Escape, a function key, a chord that is the window's).
///
/// Enter is the caller's to mean something by: here it breaks the line of a
/// `multiline` text and is otherwise consumed and inert.
pub(crate) fn edit_key(
    value: &mut String,
    caret: &mut Caret,
    multiline: bool,
    key: &Key,
    input: &mut KeyInput,
) -> Option<bool> {
    let mods = input.mods;
    let mut changed = false;
    match key {
        Key::Char(c) if mods.ctrl => match c.to_ascii_lowercase() {
            'c' => {
                if let Some(s) = textedit::selected(value, caret) {
                    input.clipboard.set_text(s);
                }
            }
            'x' => {
                if let Some(s) = textedit::selected(value, caret) {
                    input.clipboard.set_text(s);
                    changed = textedit::delete_selection(value, caret);
                }
            }
            'v' => {
                // What another program copied since is what is pasted.
                input.clipboard.refresh();
                if !input.clipboard.is_empty() {
                    // A single-line field takes a pasted block as one line.
                    let pasted = input.clipboard.text();
                    let text = if multiline {
                        pasted
                    } else {
                        pasted.replace('\n', " ")
                    };
                    changed = textedit::insert(value, caret, &text);
                }
            }
            'a' => textedit::select_all(value, caret),
            // **Undo and redo are the field's while it is typed in**, as
            // in every text field -- this one keeps no history, so they
            // are consumed and inert rather than undoing the document
            // behind it in the middle of a word.
            'z' | 'y' => {}
            // Any other chord is not editing, so it is the window's: a
            // field holding the focus does not take Ctrl+S or Ctrl+O away
            // from the program, as no platform's field does.
            _ => return None,
        },
        // A plain printable char inserts; an Alt chord is a command, the
        // key table's.
        Key::Char(c) if !mods.alt => {
            changed = textedit::insert(value, caret, c.encode_utf8(&mut [0; 4]));
        }
        Key::Char(_) => return None,
        Key::Backspace if mods.ctrl => changed = textedit::backspace_word(value, caret),
        Key::Backspace => changed = textedit::backspace(value, caret),
        Key::Delete if mods.ctrl => changed = textedit::delete_word(value, caret),
        Key::Delete => changed = textedit::delete(value, caret),
        Key::Left if mods.ctrl => textedit::move_word_left(value, caret, mods.shift),
        Key::Left => textedit::move_left(value, caret, mods.shift),
        Key::Right if mods.ctrl => textedit::move_word_right(value, caret, mods.shift),
        Key::Right => textedit::move_right(value, caret, mods.shift),
        Key::Up => textedit::move_up(value, caret, mods.shift),
        Key::Down => textedit::move_down(value, caret, mods.shift),
        Key::Home => textedit::move_home(value, caret, mods.shift),
        Key::End => textedit::move_end(value, caret, mods.shift),
        Key::Enter if multiline => {
            changed = textedit::insert(value, caret, "\n");
        }
        // A single-line field ignores Enter: the value has already been
        // delivered, so there is no send for it to trigger.
        Key::Enter => {}
        // The ring's, never the field's -- and a function key edits
        // nothing, so it goes on to the key table.
        Key::Tab | Key::Escape | Key::F(_) | Key::PageUp | Key::PageDown => return None,
    }
    Some(changed)
}

impl Element for Text {
    fn kept(&self) -> &'static [&'static str] {
        &["value"]
    }

    fn value_prop(&self) -> Option<&'static str> {
        Some("value")
    }

    fn control(&self) -> Option<Control> {
        Some(Control {
            value: Value::from(self.value.clone()),
            continuous: false,
        })
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "value" => v
                .as_str()
                .map(|s| {
                    // told what it holds, it is as it was: its caret, and
                    // what it can undo
                    if s == self.value {
                        return;
                    }
                    self.value = s.to_string();
                    self.history.clear();
                    // The caret/selection may now point past the new string or
                    // off a char boundary -- re-land it.
                    textedit::clamp(&self.value, &mut self.caret);
                })
                .is_some(),
            "label" => parse::set_label(&mut self.label, v),
            "label_w" => self.caption.set(v),
            "text_size" => parse::set_size(&mut self.text_size, v),
            "lines" => {
                self.lines = parse::line_count(v);
                self.lines.is_some()
            }
            "multiline" => parse::truthy(v).map(|b| self.multiline = b).is_some(),
            "invalid" => parse::truthy(v).map(|b| self.invalid = b).is_some(),
            "placeholder" => {
                self.placeholder = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
                true
            }
            "select" => self.select(v),
            _ => false,
        }
    }

    /// **A field defined again is the one being typed in**: its caret, what it
    /// can undo, and its text, where what the def states is one it held while
    /// this focus lasted. Any other text is its owner's, and starts it over.
    fn carry_view(&mut self, from: &dyn Element) {
        let Some(was) = from.as_any().and_then(|a| a.downcast_ref::<Text>()) else {
            return;
        };
        self.caret = was.caret;
        if self.value == was.value || was.heard.contains(&self.value) {
            self.value.clone_from(&was.value);
            self.held = was.held;
            self.history = was.history.clone();
            self.heard.clone_from(&was.heard);
        }
        textedit::clamp(&self.value, &mut self.caret);
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn blur(&mut self) -> Events {
        self.heard.clear();
        Events::none()
    }

    /// A selection given is the hand's from then on, never a prop a
    /// redefinition gives again.
    fn writes(&self, key: &str) -> bool {
        key == "select"
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        self.draw_in(d, ctx.rect, ctx.scale, ctx.focused);
    }

    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.text_size.at(m, scale);
        // A multiline field is a text *surface*: its height is the caller's,
        // in `lines` or as any other widget's, and it scrolls its rows
        // inside it.
        let body = if self.multiline {
            self.lines.map(|lines| controls::area_h(lines, size, m))
        } else {
            Some(m.field_h.max(control_box(size, m)))
        };
        let strip = label_strip(self.caption.over(self.label.is_some()), size, m);
        (None, body.map(|body| strip + body))
    }

    fn one_line(&self) -> bool {
        !self.multiline
    }

    /// Squeezed, a single-line field gives up its **label strip** and keeps
    /// its box: a field shorter than the row it is typed into cannot show the
    /// caret it is being typed with. A multiline field is elastic and floors
    /// at nothing, the same answer its natural size gives.
    ///
    /// Across, a field may be narrow: what it holds scrolls in it, so a few
    /// characters' room is enough to type into. A multiline one keeps a line.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.text_size.at(m, scale);
        (
            Some(
                text_box(FLOOR_TEXT, size, m)
                    + self.caption.column(self.label.as_deref(), size, m, scale),
            ),
            Some(if self.multiline {
                m.text_area_h
            } else {
                m.field_h.max(control_box(size, m))
            }),
        )
    }

    fn value(&self) -> Option<OscType> {
        Some(OscType::String(self.value.clone()))
    }

    fn info(&self) -> Vec<(String, Value)> {
        vec![("value".into(), Value::from(self.value.clone()))]
    }

    /// A single-line field selects what it holds; a text area keeps its
    /// caret, as a platform's does.
    fn focused_by_keys(&mut self) {
        if !self.multiline {
            textedit::select_all(&self.value, &mut self.caret);
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    /// Every key it answers is a character it stores, which is the whole of
    /// what this asks -- so the browser shell hands it a composed one.
    fn takes_text(&self) -> bool {
        true
    }

    fn submits(&self) -> bool {
        !self.multiline
    }

    /// **The field, not the cell.** A field is the body drawn under its label,
    /// single-line or multiline alike, and a press on the label strip or on the
    /// air a row stretched around it used to focus the field and land a caret
    /// in text nobody pointed at.
    fn hit_area(&self, input: &Input) -> HitArea {
        HitArea::Rect(controls::field_box(
            self.cell(input.rect, input.scale, input.metrics),
            self.caption.over(self.label.is_some()),
            self.text_size.at(input.metrics, input.scale),
            input.metrics,
        ))
    }

    /// **One click places the caret, two select a word, three a line** --
    /// the convention of every text field, counted by the machine
    /// ([`Input::clicks`]). The press is held: a drag from here extends the
    /// selection by the same unit.
    /// The I-beam: a press anywhere on the field puts a caret in it.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Text)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        // A stale caret is re-landed first.
        textedit::clamp(&self.value, &mut self.caret);
        let pos = self.caret_at(at, input);
        self.press_at(pos, input);
        Claim::take()
    }

    fn selected_text(&self) -> Option<String> {
        textedit::selected(&self.value, &self.caret).map(str::to_string)
    }

    /// The middle button: the caret goes where the pointer is and the text is
    /// put there -- one line of it in a single-line field, as a paste is.
    fn paste_at(&mut self, at: (f64, f64), input: &Input, text: &str) -> Option<Events> {
        textedit::clamp(&self.value, &mut self.caret);
        let pos = self.caret_at(at, input);
        Some(self.paste_into(pos, text))
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        if self.held.is_some() {
            let pos = self.caret_at(at, input);
            self.drag_to(pos);
        }
        // Selecting changes nothing about the value, so there is nothing to
        // report -- the redraw a claim already asks for is the whole effect.
        Events::none()
    }
    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Option<Events> {
        // **Undo and redo are the field's own** while it is typed in: Ctrl+Z,
        // and Ctrl+Shift+Z or Ctrl+Y.
        if input.mods.ctrl
            && let Key::Char(c) = key
            && matches!(c.to_ascii_lowercase(), 'z' | 'y')
        {
            let redo = input.mods.shift || c.eq_ignore_ascii_case(&'y');
            return Some(self.step(redo));
        }
        // the arrows walk the rows a field of several lines is drawn in
        let (width, size) = self.drawn.get();
        if self.multiline && width > 0.0 && matches!(key, Key::Up | Key::Down) {
            let rows = controls::field_rows(&self.value, width, size);
            let (down, select) = (*key == Key::Down, input.mods.shift);
            textedit::move_row(&self.value, &mut self.caret, &rows, down, select);
            self.history.end_run();
            return Some(Events::none());
        }
        let before = (self.value.clone(), self.caret);
        let changed = edit_key(&mut self.value, &mut self.caret, self.multiline, key, input)?;
        let typed = matches!(key, Key::Char(_)) && !input.mods.ctrl;
        if changed {
            if self.heard.is_empty() {
                self.heard.push(before.0.clone());
            }
            self.heard.push(self.value.clone());
            change(&mut self.history, before, typed);
        } else if !typed {
            // a caret moved: the next character starts a step of its own
            self.history.end_run();
        }
        // Consumed either way -- the caret moved, which is a repaint -- and a
        // content change also delivers the new value, ungated.
        Some(if changed {
            self.events()
        } else {
            Events::none()
        })
    }

    /// **A focused field answers its own editing**: its undo and redo walk
    /// its own history (the document behind it is not what Ctrl+Z means while
    /// typing), a cut, a copy and a delete need selected text, a paste needs
    /// something on the clipboard.
    fn action_state(
        &self,
        verb: &ActionVerb,
        target: ActionTarget,
        clipboard: &crate::host::clipboard::Clip,
    ) -> Option<ActionState> {
        let has = Has {
            undo: self.history.can_undo(),
            redo: self.history.can_redo(),
            selection: self.selected_text().is_some(),
        };
        text_state(verb, target, clipboard, has, Some("the field"))
    }

    /// The window's clipboard verbs, performed as the chords that mean them
    /// in a field -- one editing path, whichever way they were asked for.
    fn verb(&mut self, verb: Verb, input: &mut KeyInput) -> Option<Events> {
        let key = match verb {
            Verb::Copy => Key::Char('c'),
            Verb::Cut => Key::Char('x'),
            Verb::Paste => Key::Char('v'),
            Verb::SelectAll => Key::Char('a'),
            Verb::Delete => Key::Delete,
            _ => return None,
        };
        input.mods = Mods {
            ctrl: key != Key::Delete,
            ..Mods::default()
        };
        self.key(&key, input)
    }

    /// `undo` and `redo` from a menu or a script, as the chords do.
    fn command(&mut self, name: &str, _input: &mut KeyInput) -> Option<Events> {
        match name {
            "undo" => Some(self.step(false)),
            "redo" => Some(self.step(true)),
            _ => None,
        }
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

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    fn input<'a>(m: &'a Metrics) -> Input<'a> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 200.0, 24.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    /// Types `keys` into `field` with `mods` held, returning what the last one
    /// reported -- the whole of what a front does per keystroke.
    fn type_keys(field: &mut Text, mods: Mods, keys: &[Key]) -> Option<Events> {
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
            last = field.key(key, &mut input);
        }
        last
    }

    #[test]
    fn props_parse_and_a_set_relands_the_caret() {
        let mut field = from_props(&props(r#"{"value":"hola","label":"name"}"#));
        assert_eq!(field.value, "hola");
        assert!(!field.multiline);
        field.caret.pos = 4;
        assert!(field.set("value", &Value::from("hi")));
        assert_eq!(field.caret.pos, 2, "the caret cannot sit past the string");
    }

    /// Every keystroke that changes the content delivers the new value -- the
    /// rule a numeric control follows on every drag step, never gated on Enter.
    /// Told the value it holds, a field is as it was: a correction that only
    /// says so takes nothing from what it can undo.
    #[test]
    fn a_field_told_its_own_value_keeps_what_it_can_undo() {
        let mut field = from_props(&props("{}"));
        type_keys(&mut field, Mods::default(), &[Key::Char('a')]);
        assert!(field.set("value", &Value::from("a")));
        assert!(field.history.can_undo());
        assert!(field.set("value", &Value::from("b")));
        assert!(!field.history.can_undo());
    }

    /// **A field defined again under the hand goes on where it was**: the
    /// caret, and the text typed since the one the def had heard; a text it
    /// never held is its owner's, and so is any once the focus has gone.
    #[test]
    fn a_field_defined_again_keeps_what_is_being_typed() {
        let mut field = from_props(&props("{}"));
        let again = |field: &mut Text, value: &str| {
            let def = serde_json::json!({ "value": value });
            let mut now = from_props(def.as_object().unwrap());
            now.carry_view(field);
            *field = now;
        };
        for (c, heard) in [('p', "p"), ('u', "p"), ('m', "pu"), ('p', "pump")] {
            type_keys(&mut field, Mods::default(), &[Key::Char(c)]);
            again(&mut field, heard);
        }
        assert_eq!((field.value.as_str(), field.caret.pos), ("pump", 4));
        assert!(field.history.can_undo());
        again(&mut field, "hall");
        assert_eq!(field.value, "hall", "another text is its owner's");
        assert!(!field.history.can_undo());
        type_keys(&mut field, Mods::default(), &[Key::Char('s')]);
        field.blur();
        again(&mut field, "hall");
        assert_eq!(field.value, "hall");
    }

    #[test]
    fn typing_delivers_the_value_on_every_change() {
        let mut field = from_props(&props("{}"));
        let events = type_keys(&mut field, Mods::default(), &[Key::Char('a')]);
        assert_eq!(
            events,
            Some(Events::value(OscType::String("a".into()))),
            "a typed char reports the whole value"
        );
        assert_eq!(field.value, "a");

        // A motion is consumed (the caret moved, so the field repaints) and
        // reports nothing.
        let events = type_keys(&mut field, Mods::default(), &[Key::Left]);
        assert_eq!(events, Some(Events::none()));
    }

    /// **What is selected can be given**: a range in characters, after the
    /// value it selects in, or the caret alone; carried out once.
    #[test]
    fn a_selection_can_be_given() {
        let mut field = from_props(&props(r#"{"value":"t\u00e9ma.wav","select":[0,4]}"#));
        assert_eq!(field.selected_text().as_deref(), Some("t\u{e9}ma"));
        assert!(field.set("select", &serde_json::json!("[2, 8]")));
        assert_eq!(field.selected_text().as_deref(), Some("ma.wav"));
        assert!(field.set("select", &serde_json::json!(1)));
        assert_eq!(field.selected_text(), None);
        assert_eq!(field.caret.pos, 1);
        assert!(!field.set("select", &serde_json::json!("all")));
        assert!(field.writes("select"));
    }

    /// **A long line of a field of several goes on in the next row**, none of
    /// it out of sight: broken at a space, a click past a row's end stays on
    /// it, and the arrows walk the rows.
    #[test]
    fn a_long_line_goes_on_in_the_next_row() {
        let words = "the quick brown fox jumps over the lazy dog and goes on running";
        let mut field = from_props(&props(r#"{"value":"","multiline":true}"#));
        field.value = format!("{words}\nend");
        let rows = controls::field_rows(&field.value, 100.0, 1.0);
        assert!(rows.len() > 3, "{rows:?}");
        let shown: Vec<&str> = rows.iter().map(|r| &field.value[r.clone()]).collect();
        assert_eq!(
            shown[..shown.len() - 1].concat(),
            words,
            "all of it is shown"
        );
        assert_eq!(*shown.last().unwrap(), "end");
        for row in &rows {
            let text = field.value[row.clone()].trim_end();
            assert!(clausters_gui_draw::font::width(text, 1.0) <= 100.0);
        }
        field.drawn.set((100.0, 1.0));
        let row_after = |field: &mut Text, key: Key| {
            type_keys(field, Mods::default(), &[key]);
            controls::row_of(&rows, field.caret.pos)
        };
        assert_eq!(row_after(&mut field, Key::Down), 1);
        assert_eq!(row_after(&mut field, Key::Down), 2);
        assert_eq!(row_after(&mut field, Key::Up), 1);
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 200.0);
        let size = 1.0;
        let caret = Caret::default();
        let past = controls::caret_at(rect, &field.value, false, size, true, caret, 119.0, 6.0, &m);
        let wide = controls::field_text_w(rect, false, size, &m);
        let first = controls::field_rows(&field.value, wide, size)[0].clone();
        assert_eq!(past, first.end - 1, "the end of the first row");
    }

    /// Enter is a newline in a multiline field and nothing at all in a
    /// single-line one -- which is still *consumed*, so it cannot reach a view's
    /// shortcut behind the field.
    #[test]
    fn enter_is_a_newline_only_where_there_are_lines() {
        let mut single = from_props(&props(r#"{"value":"a"}"#));
        single.caret.pos = 1;
        assert_eq!(
            type_keys(&mut single, Mods::default(), &[Key::Enter]),
            Some(Events::none())
        );
        assert_eq!(single.value, "a");

        let mut multi = from_props(&props(r#"{"value":"a","multiline":true}"#));
        multi.caret.pos = 1;
        type_keys(&mut multi, Mods::default(), &[Key::Enter]);
        assert_eq!(multi.value, "a\n");
    }

    /// Cut, copy and paste travel through the host-wide clipboard the front
    /// owns, so a selection cut in one field pastes into another.
    #[test]
    fn cut_and_paste_go_through_the_shared_clipboard() {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let mut field = from_props(&props(r#"{"value":"hola"}"#));
        let mut clipboard = crate::host::clipboard::Clip::default();

        // Select all, then cut.
        for key in [Key::Char('a'), Key::Char('x')] {
            let mut input = KeyInput {
                mods: ctrl,
                clipboard: &mut clipboard,
                cursor: None,
                range: None,
                now_ms: 0.0,
            };
            field.key(&key, &mut input);
        }
        assert_eq!(field.value, "");
        assert_eq!(clipboard.text(), "hola");

        // ...and it pastes back, into this field or any other.
        let mut other = from_props(&props("{}"));
        let mut input = KeyInput {
            mods: ctrl,
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        let events = other.key(&Key::Char('v'), &mut input);
        assert_eq!(other.value, "hola");
        assert_eq!(events, Some(Events::value(OscType::String("hola".into()))));
    }

    /// Ctrl+Backspace deletes a whole word, and delivers the new value the way
    /// every other edit does.
    #[test]
    fn ctrl_backspace_deletes_a_word() {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let mut field = from_props(&props(r#"{"value":"hola mundo"}"#));
        field.caret.pos = field.value.len();
        let events = type_keys(&mut field, ctrl, &[Key::Backspace]);
        assert_eq!(field.value, "hola ");
        assert_eq!(
            events,
            Some(Events::value(OscType::String("hola ".into()))),
            "a word delete is an edit like any other"
        );
        // Without the modifier it is still one character.
        type_keys(&mut field, Mods::default(), &[Key::Backspace]);
        assert_eq!(field.value, "hola");
    }

    /// Tab is the ring's: the field declines it, whatever it is in the middle
    /// of, so the focus can leave a field being typed into.
    #[test]
    fn tab_is_declined_so_the_focus_can_leave() {
        let mut field = from_props(&props(r#"{"value":"a"}"#));
        assert_eq!(type_keys(&mut field, Mods::default(), &[Key::Tab]), None);
        assert_eq!(field.value, "a");
    }

    /// A press drops the caret and a drag extends the selection from it -- the
    /// drag's anchor being the field's own state, which is what let the
    /// machine's `TextSelect` variant go.
    #[test]
    fn a_press_anchors_the_selection_a_drag_extends() {
        let metrics = Metrics::default();
        let mut field = from_props(&props(r#"{"value":"hello world"}"#));
        assert_eq!(field.press((0.0, 12.0), &input(&metrics)), Claim::take());
        assert_eq!(field.caret.pos, 0);
        assert_eq!(field.caret.selection(), None, "a press selects nothing");

        field.drag((200.0, 12.0), &input(&metrics));
        assert_eq!(
            field.caret.selection(),
            Some((0, "hello world".len())),
            "the drag ran past the end of the string"
        );

        // Back to where it started: an empty selection is no selection.
        field.drag((0.0, 12.0), &input(&metrics));
        assert_eq!(field.caret.selection(), None);
    }

    /// **A double click selects the word under it, a triple the line**, and
    /// the field's own selection is what Ctrl+C then copies.
    #[test]
    fn a_double_click_selects_a_word_and_a_triple_the_line() {
        let metrics = Metrics::default();
        let mut field = from_props(&props(r#"{"value":"hello world"}"#));
        let mut twice = input(&metrics);
        twice.clicks = 2;
        // Somewhere over the second word.
        field.press((150.0, 12.0), &twice);
        assert_eq!(field.caret.selection(), Some((6, 11)), "world");
        let mut thrice = input(&metrics);
        thrice.clicks = 3;
        field.press((150.0, 12.0), &thrice);
        assert_eq!(field.caret.selection(), Some((0, 11)), "the whole line");
    }

    /// **Shift+click extends** the selection from where it was made.
    #[test]
    fn a_shift_click_extends_from_the_caret() {
        let metrics = Metrics::default();
        let mut field = from_props(&props(r#"{"value":"hello world"}"#));
        field.press((0.0, 12.0), &input(&metrics));
        let mut shift = input(&metrics);
        shift.mods.shift = true;
        field.press((200.0, 12.0), &shift);
        assert_eq!(field.caret.selection(), Some((0, 11)));
        assert_eq!(field.caret.pos, 11, "the caret is where the click landed");
    }
}
