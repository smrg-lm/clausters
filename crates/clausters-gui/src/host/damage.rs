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
//! The marks are what a frame of parts may draw; whether a frame is one is
//! the front's to ask, and it asks only where everything the change touched
//! is marked: every other redraw is a whole frame, whatever the marks say.

/// **The marks of one window**: the whole of it, or the widgets that changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Damage {
    whole: bool,
    widgets: Vec<i32>,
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

    /// Marks widget `id`, unless all of the window is marked.
    pub(crate) fn widget(&mut self, id: i32) {
        if !self.whole && !self.widgets.contains(&id) {
            self.widgets.push(id);
        }
    }

    /// Marks all of the window.
    pub(crate) fn all(&mut self) {
        self.whole = true;
        self.widgets.clear();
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
}
