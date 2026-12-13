//! **A name typed in place**: a field opened over a label, where the label
//! is, by whatever draws the label -- a track's name on its header, an entry
//! of a file list, a marker on a ruler.
//!
//! It is one thing, written once. The field is the `text` element's line
//! ([`Text`]), with its caret, its selection and its own history; the owner
//! keeps the [`InPlace`] while the name is typed, draws it where the label
//! stands and does not draw the label under it, and is told when the name
//! is given or given up. An owner that draws the name as a line of its own
//! text -- a title of an engraved page, scaled and anchored with the page --
//! draws it itself, from [`InPlace::value`] and [`InPlace::caret`], and says
//! where the line stands ([`InPlace::drawn_as_line`]), so a press is read
//! against what it drew. **Everything else is the host's**, in one place
//! (`gestures::in_place`): every key while it is open is the name's (Enter
//! and Tab give it, Escape gives it up, a chord the field does not take acts
//! on nothing behind it), the window's undo, cut, copy, paste and select all
//! are the field's, a press on it places the caret and a drag selects, a
//! press anywhere else or the focus going gives it, and nothing the field
//! holds is reported until it is given. So an owner cannot forget a part of
//! it: it forwards nothing.
//!
//! An element owns one through [`Element::in_place`] and
//! [`Element::in_place_given`]; a marker's name is the host's own
//! ([`crate::host::widget::Naming`]). Below the elements it is seen through
//! [`InPlaceField`], of which this is the one implementation.
//!
//! [`Element::in_place`]: crate::host::widget::element::Element::in_place
//! [`Element::in_place_given`]: crate::host::widget::element::Element::in_place_given

use std::cell::Cell;

use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Color;

use super::text::Text;
use crate::host::clipboard::Clip;
use crate::host::graphics::textedit::Caret;
use crate::host::widget::element::{Element, Events, Input, Key, KeyInput, Verb};
use crate::host::widget::in_place::{InPlaceField, Typed};

/// **A name being typed in place**: the field, what it held when it opened,
/// and where it was drawn last.
#[derive(Debug, Clone)]
pub struct InPlace {
    field: Text,
    initial: String,
    /// Where it was drawn last: what a press is tested against and placed
    /// in, so what can be pressed is what was drawn.
    drawn: Cell<Option<Drawn>>,
}

/// Where a field typed in place was drawn.
#[derive(Debug, Clone, Copy)]
struct Drawn {
    /// How its text was laid out, which a caret is placed in.
    layout: Layout,
    /// The part of it that was seen, cut to what clips it: what a press
    /// lands on.
    seen: Rect,
    /// The scale it was drawn at.
    scale: f32,
}

/// **How a field typed in place was laid out.**
#[derive(Debug, Clone, Copy)]
enum Layout {
    /// As a field, in this rectangle.
    Field(Rect),
    /// As a line of its owner's text: the string begins at `left`, at the
    /// font's `size`.
    // drawn so only by the score's page text, which is built with notation
    #[cfg_attr(not(feature = "notation"), allow(dead_code))]
    Line { left: f32, size: f32 },
}

impl InPlace {
    /// `value`, its characters `selected` (`[start, end)`) selected, so
    /// what is typed first replaces them, at `size` (the size a field's text
    /// is given in, at scale 1).
    pub fn new(value: &str, selected: (usize, usize), size: f32) -> InPlace {
        InPlace {
            field: Text::line(value, selected, size),
            initial: value.to_string(),
            drawn: Cell::new(None),
        }
    }

    /// `value`, selected whole.
    pub fn whole(value: &str, size: f32) -> InPlace {
        InPlace::new(value, (0, value.chars().count()), size)
    }

    /// Whether it holds what it held when it opened.
    pub fn untouched(&self) -> bool {
        self.field.value == self.initial
    }

    /// What it held when it opened.
    pub fn initial(&self) -> &str {
        &self.initial
    }

    /// The caret and what is selected, for an owner that draws the text.
    // an owner that draws its own text is the score's page, built with
    // notation
    #[cfg_attr(not(feature = "notation"), allow(dead_code))]
    pub fn caret(&self) -> Caret {
        self.field.caret()
    }

    /// **Drawn by its owner as a line of its own text**: the string begins
    /// at `left`, at the font's `size`, and `band` is what a press lands on,
    /// cut to `clip`; `scale` is the window's. The owner draws the text, its
    /// selection and its caret ([`InPlace::value`], [`InPlace::caret`]); a
    /// press, a drag and the middle button are read against this.
    #[cfg_attr(not(feature = "notation"), allow(dead_code))]
    pub fn drawn_as_line(&self, band: Rect, clip: Option<Rect>, left: f32, size: f32, scale: f32) {
        let seen = clip.map_or(band, |c| band.intersect(c));
        self.drawn.set(Some(Drawn {
            layout: Layout::Line { left, size },
            seen,
            scale,
        }));
    }

    /// Marks what it holds as refused, its edge in the destructive role, or
    /// not; answers what it was.
    pub fn set_invalid(&mut self, invalid: bool) -> bool {
        std::mem::replace(&mut self.field.invalid, invalid)
    }

    /// **Drawn in `rect`**, cut to `clip`: on the view's ground, so nothing
    /// under it shows through, or on `on`, a ground its owner drew.
    fn draw_cut(
        &self,
        d: &mut Draw,
        rect: Rect,
        clip: Option<Rect>,
        scale: f32,
        on: Option<Color>,
    ) {
        let outer = d.mesh.clip();
        let cut = match (outer, clip) {
            (Some(o), Some(c)) => Some(o.intersect(c)),
            (o, c) => o.or(c),
        };
        d.mesh.set_clip(cut);
        if on.is_none() {
            let ground = d.theme.background;
            d.mesh.rect(rect, ground);
        }
        self.field.draw_in(d, rect, scale, true, on);
        d.mesh.set_clip(outer);
        let seen = cut.map_or(rect, |c| rect.intersect(c));
        self.drawn.set(Some(Drawn {
            layout: Layout::Field(rect),
            seen,
            scale,
        }));
    }

    /// **Where `at` lands on the field as it was drawn**: the byte of a line
    /// its owner drew, or `input` placed on the field it drew itself.
    fn landing<'a>(&self, at: (f64, f64), input: &Input<'a>) -> Option<Landing<'a>> {
        let drawn = self.drawn.get()?;
        Some(match drawn.layout {
            Layout::Line { left, size } => {
                Landing::Byte(font::byte_at(&self.field.value, at.0 as f32 - left, size))
            }
            Layout::Field(rect) => Landing::On(Input {
                rect,
                scale: drawn.scale,
                indent: 0.0,
                ..*input
            }),
        })
    }
}

/// Where a pointer lands on a field typed in place.
enum Landing<'a> {
    /// At this byte of a line its owner drew.
    Byte(usize),
    /// On the field it drew itself, with the input placed there.
    On(Input<'a>),
}

impl InPlaceField for InPlace {
    fn value(&self) -> &str {
        &self.field.value
    }

    /// On the ground of the view, so nothing under it shows through, with
    /// its caret and its selection.
    fn draw(&self, d: &mut Draw, rect: Rect, clip: Option<Rect>, scale: f32) {
        self.draw_cut(d, rect, clip, scale, None);
    }

    /// With no ground of its own: its owner's shows.
    fn draw_on(&self, d: &mut Draw, rect: Rect, scale: f32, ground: Color) {
        self.draw_cut(d, rect, None, scale, Some(ground));
    }

    fn contains(&self, at: (f64, f64)) -> bool {
        self.drawn
            .get()
            .is_some_and(|d| d.seen.w > 0.0 && d.seen.h > 0.0 && d.seen.contains(at.0, at.1))
    }

    fn drawn_scale(&self) -> Option<f32> {
        self.drawn.get().map(|d| d.scale)
    }

    /// Edited as a single-line field is.
    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Typed {
        match key {
            Key::Enter | Key::Tab => Typed::Given,
            Key::Escape => Typed::Left,
            _ => edited(self.field.key(key, input)),
        }
    }

    /// Cut, copy, paste, select all and delete as the field's chords, and
    /// undo and redo as its history.
    fn verb(&mut self, name: &str, input: &mut KeyInput) -> Option<Typed> {
        let did = Verb::named(name)
            .and_then(|verb| self.field.verb(verb, input))
            .or_else(|| self.field.command(name, input))?;
        Some(edited(Some(did)))
    }

    /// Its own history, its own selection, and what the clipboard holds.
    fn action_state(
        &self,
        verb: &ActionVerb,
        target: ActionTarget,
        clipboard: &Clip,
    ) -> Option<ActionState> {
        self.field.action_state(verb, target, clipboard)
    }

    fn selected_text(&self) -> Option<String> {
        self.field.selected_text()
    }

    /// The caret where it lands, a word for two and the line for three.
    fn press(&mut self, at: (f64, f64), input: &Input) -> bool {
        if !self.contains(at) {
            return false;
        }
        match self.landing(at, input) {
            Some(Landing::Byte(pos)) => self.field.press_at(pos, input),
            Some(Landing::On(on)) => {
                let _ = self.field.press(at, &on);
            }
            None => return false,
        }
        true
    }

    /// Off the field too, as a field's selection follows the pointer.
    fn drag(&mut self, at: (f64, f64), input: &Input) {
        match self.landing(at, input) {
            Some(Landing::Byte(pos)) => self.field.drag_to(pos),
            Some(Landing::On(on)) => {
                self.field.drag(at, &on);
            }
            None => {}
        }
    }

    fn paste_at(&mut self, at: (f64, f64), input: &Input, text: &str) -> Option<Typed> {
        if !self.contains(at) {
            return None;
        }
        Some(edited(Some(match self.landing(at, input)? {
            Landing::Byte(pos) => self.field.paste_into(pos, text),
            Landing::On(on) => self.field.paste_at(at, &on, text)?,
        })))
    }

    fn clone_box(&self) -> Box<dyn InPlaceField> {
        Box::new(self.clone())
    }
}

/// What a field's answer was, as typing: a value reported is a change.
fn edited(did: Option<Events>) -> Typed {
    match did {
        Some(events) if events != Events::none() => Typed::Edited,
        _ => Typed::Taken,
    }
}

/// **What the element's name typed in place did**, as the element answers
/// it: given, given up or edited, each said to it, and anything else nothing
/// to report.
pub(crate) fn answer(el: &mut dyn Element, typed: Typed) -> Events {
    match typed {
        Typed::Given => el.in_place_given(false),
        Typed::Left => el.in_place_left(),
        Typed::Edited => el.in_place_edited(),
        Typed::Taken => Events::none(),
    }
}

/// **A key to element `el`, as the host gives it** (`gestures::in_place`):
/// its name's while one is open, else its own. For the elements' tests,
/// which have no host.
#[cfg(test)]
pub(crate) fn key(el: &mut dyn Element, key: &Key, input: &mut KeyInput) -> Option<Events> {
    match el.in_place_mut() {
        Some(field) => {
            let typed = field.key(key, input);
            Some(answer(el, typed))
        }
        None => el.key(key, input),
    }
}

/// What is selected in element `el`'s name typed in place.
#[cfg(test)]
pub(crate) fn selected(el: &dyn Element) -> Option<String> {
    el.in_place()?.selected_text()
}
