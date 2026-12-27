//! **What changed in a window since its picture was drawn**, said where it
//! changed: the host's doors mark it (`Host::damage_widget`,
//! `Host::damage_whole`), and a frame that draws only the parts of a window
//! that changed reads it (`frame::parts`).
//!
//! A door that reaches one widget mutably marks that widget
//! (`Host::widget_kind_mut`, a set of a
//! widget's props); a door that reaches a window's whole tree marks the
//! window whole (`Host::window_def_mut`, a
//! def, a free, a theme), so a door nobody narrowed draws more and never
//! less. A frame that draws the window whole, or the parts the marks name,
//! clears them (`Host::damage_drawn`).
//!
//! A hand's step on what an element holds (a box carried, an edge trimmed)
//! marks it **held** (`Host::widget_held_mut`): the frame asks the element
//! where what it holds was drawn and is now (`Element::in_hand`) and draws
//! those rects, where a widget marked otherwise is drawn again whole.
//!
//! What is written while it is drawn (a take, a curve) marks its widget
//! **grown** (`Element::grows`): the frame asks the element where what was
//! added since the last picture is drawn (`Element::grown`) and draws those
//! rects. The mark stands beside the others, since what is told the element
//! once drawn (`Element::grown_drawn`) is owed however the frame drew it.
//!
//! The marks are what a frame of parts may draw; whether a frame is one is
//! the front's to ask, and it asks only where everything the change touched
//! is marked: every other redraw is a whole frame, whatever the marks say.

/// **The marks of one window**: the whole of it, or the widgets that changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Damage {
    whole: bool,
    widgets: Vec<i32>,
    held: Vec<i32>,
    grown: Vec<i32>,
}

impl Damage {
    /// Whether all of the window is marked.
    pub(crate) fn is_whole(&self) -> bool {
        self.whole
    }

    /// The widgets marked, by id, when the window is not marked whole.
    pub(crate) fn widgets(&self) -> &[i32] {
        &self.widgets
    }

    /// The widgets marked by a hand's step on what they hold alone, by id:
    /// none of them is among [`widgets`](Self::widgets).
    pub(crate) fn held(&self) -> &[i32] {
        &self.held
    }

    /// Marks widget `id`, unless all of the window is marked.
    pub(crate) fn widget(&mut self, id: i32) {
        self.held.retain(|h| *h != id);
        if !self.whole && !self.widgets.contains(&id) {
            self.widgets.push(id);
        }
    }

    /// Marks widget `id` as changed by a hand's step on what it holds,
    /// unless it or all of the window is marked otherwise.
    pub(crate) fn held_step(&mut self, id: i32) {
        if !self.whole && !self.widgets.contains(&id) && !self.held.contains(&id) {
            self.held.push(id);
        }
    }

    /// The widgets something was added to, by id, whatever else is marked.
    pub(crate) fn grown(&self) -> &[i32] {
        &self.grown
    }

    /// Marks widget `id` as added to ([`grown`](Self::grown)).
    pub(crate) fn grew(&mut self, id: i32) {
        if !self.grown.contains(&id) {
            self.grown.push(id);
        }
    }

    /// Marks all of the window.
    pub(crate) fn all(&mut self) {
        self.whole = true;
        self.widgets.clear();
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A widget marked in a window marked whole adds nothing**, and a
    /// widget is marked once however many times it changes.
    #[test]
    fn the_marks_of_a_window_are_its_widgets_or_all_of_it() {
        let mut d = Damage::default();
        d.widget(3);
        d.widget(3);
        d.widget(5);
        assert_eq!((d.is_whole(), d.widgets()), (false, &[3, 5][..]));
        d.all();
        d.widget(7);
        assert_eq!((d.is_whole(), d.widgets()), (true, &[][..]));
    }

    /// **What was added to a widget is marked beside whatever else is**: it
    /// is told once drawn, however it was drawn.
    #[test]
    fn a_widget_added_to_stays_marked_as_that() {
        let mut d = Damage::default();
        d.grew(4);
        d.grew(4);
        assert_eq!((d.widgets(), d.grown()), (&[][..], &[4][..]));
        d.widget(4);
        d.all();
        assert_eq!(d.grown(), &[4][..]);
    }

    /// **A hand's step is a mark of its own until something else marks the
    /// widget**, which then draws it whole.
    #[test]
    fn a_held_mark_gives_way_to_a_mark_of_the_widget() {
        let mut d = Damage::default();
        d.held_step(4);
        d.held_step(4);
        assert_eq!((d.widgets(), d.held()), (&[][..], &[4][..]));
        d.widget(4);
        d.held_step(4);
        assert_eq!((d.widgets(), d.held()), (&[4][..], &[][..]));
    }
}
