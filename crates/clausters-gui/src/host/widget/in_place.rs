//! **A name typed in place, as the tree knows it**: the seam between the
//! owners of a name typed over a label -- an element, or the ruler for a
//! marker -- and the one field that is typed into.
//!
//! The field is written once, in `host::elements::in_place` (`InPlace`), and
//! is driven once, by the host (`host::gestures::in_place`). What the layers
//! under the elements hold of it -- an element's answer
//! ([`Element::in_place`](super::element::Element::in_place)), a marker's
//! name on its view ([`Naming`](super::Naming)), the tree's question of which
//! one is open -- is this trait, as an element is the [`Element`] trait.
//!
//! [`Element`]: super::element::Element

use std::fmt;

use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Color;

use super::element::{Input, Key, KeyInput};
use crate::host::clipboard::Clip;

/// **What a key did to a name typed in place.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// Enter or Tab: the name is given.
    Given,
    /// Escape: the name is given up.
    Left,
    /// The text changed.
    Edited,
    /// Taken and nothing changed: a caret moved, or a chord the field does
    /// not take, swallowed.
    Taken,
}

/// **A name typed in place**, as its owner and the host drive it. One
/// implementation (`host::elements::in_place::InPlace`).
pub trait InPlaceField: fmt::Debug {
    /// What is typed so far.
    fn value(&self) -> &str;

    /// What is typed, without the spaces around it.
    fn typed(&self) -> &str {
        self.value().trim()
    }

    /// **Draws it in `rect`**, cut to `clip`, at `scale`, on the ground of
    /// the view; where it is drawn is where a press finds it.
    fn draw(&self, d: &mut Draw, rect: Rect, clip: Option<Rect>, scale: f32);

    /// **Draws it in `rect` on `ground`**, a ground its owner drew (a
    /// marker's tab), in the ink that reads on it and with no box of its
    /// own; where it is drawn is where a press finds it.
    fn draw_on(&self, d: &mut Draw, rect: Rect, scale: f32, ground: Color);

    /// Whether `at` is on it, as it was drawn last.
    fn contains(&self, at: (f64, f64)) -> bool;

    /// The scale it was drawn at last; `None` before it is drawn.
    fn drawn_scale(&self) -> Option<f32>;

    /// **A key, the name's whatever it is**: Enter and Tab give it, Escape
    /// gives it up, anything else edits it, a chord it does not take
    /// swallowed.
    fn key(&mut self, key: &Key, input: &mut KeyInput) -> Typed;

    /// **The window's verb `name`, as text**: `None` for one that is not
    /// the text's.
    fn verb(&mut self, name: &str, input: &mut KeyInput) -> Option<Typed>;

    /// What the window's action `verb` reads of it.
    fn action_state(
        &self,
        verb: &ActionVerb,
        target: ActionTarget,
        clipboard: &Clip,
    ) -> Option<ActionState>;

    /// What is selected in it, as text.
    fn selected_text(&self) -> Option<String>;

    /// A press at `at`: the caret placed; `false` where it is not on it.
    fn press(&mut self, at: (f64, f64), input: &Input) -> bool;

    /// A drag from a press on it: the selection extended.
    fn drag(&mut self, at: (f64, f64), input: &Input);

    /// The middle button at `at`: `text` put there; `None` off it.
    fn paste_at(&mut self, at: (f64, f64), input: &Input, text: &str) -> Option<Typed>;

    /// A copy of it, for a view that is cloned.
    fn clone_box(&self) -> Box<dyn InPlaceField>;
}

impl Clone for Box<dyn InPlaceField> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}
