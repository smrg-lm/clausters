//! The host's methods over a file request ([`crate::host::files`]).

use crate::host::Host;
use crate::host::files::*;

impl Host {
    /// Every directory an element of an open window is waiting to have listed,
    /// as `(window, widget, ask)` -- asked once each: the element clears its
    /// ask as it answers.
    pub fn pending_listings(&mut self) -> Vec<(i32, i32, Ask)> {
        let mut out = Vec::new();
        for (&def, tree) in self.window_defs.each_unmarked() {
            tree.walk_mut(&mut |w| {
                if let (Some(id), Some(el)) = (w.id, w.kind.as_element_mut()) {
                    while let Some(ask) = el.wants_listing() {
                        out.push((def, id, ask));
                    }
                }
            });
        }
        out
    }

    /// **What window `def` shows of the storage is listed again**, where it is
    /// something that stays shown while the storage changes
    /// ([`Element::relist`](crate::host::widget::element::Element::relist)).
    pub fn relist(&mut self, def: i32) {
        if let Some(tree) = self.window_def_mut(def) {
            tree.walk_mut(&mut |w| {
                if let Some(el) = w.kind.as_element_mut() {
                    el.relist();
                }
            });
        }
    }

    /// **Every file an element of an open window waits to have read**, as
    /// `(window, widget, ask)`: each asked once, as a listing is.
    pub fn pending_reads(&mut self) -> Vec<(i32, i32, Ask)> {
        let mut out = Vec::new();
        for (&def, tree) in self.window_defs.each_unmarked() {
            tree.walk_mut(&mut |w| {
                if let (Some(id), Some(el)) = (w.id, w.kind.as_element_mut()) {
                    for ask in el.wants_files() {
                        out.push((def, id, ask));
                    }
                }
            });
        }
        out
    }

    /// Hands widget `widget` of window `def` the bytes the read `ticket`
    /// read, answering whether it took them.
    pub fn deliver_read(
        &mut self,
        def: i32,
        widget: i32,
        ticket: u64,
        bytes: Result<Vec<u8>, String>,
    ) -> bool {
        self.window_def_mut(def)
            .and_then(|tree| tree.find_mut(widget))
            .and_then(|w| w.kind.as_element_mut())
            .is_some_and(|el| el.read(ticket, bytes))
    }

    /// **Every change of the storage an element of an open window asks
    /// for**, as `(window, widget, ask)`: each asked once, as a listing is.
    pub fn pending_changes(&mut self) -> Vec<(i32, i32, ChangeAsk)> {
        let mut out = Vec::new();
        for (&def, tree) in self.window_defs.each_unmarked() {
            tree.walk_mut(&mut |w| {
                if let (Some(id), Some(el)) = (w.id, w.kind.as_element_mut())
                    && let Some(ask) = el.wants_change()
                {
                    out.push((def, id, ask));
                }
            });
        }
        out
    }

    /// Hands widget `widget` of window `def` the answer to the ask `ticket`,
    /// answering whether it took it -- an element that asked again since, or
    /// was freed or drawn again meanwhile, does not, and the window has
    /// nothing new to draw.
    pub fn deliver_listing(
        &mut self,
        def: i32,
        widget: i32,
        ticket: u64,
        listing: Result<Listing, String>,
    ) -> bool {
        // a file dialog's chooser: the dialog hears where it is too
        let heard = self.file_dialog_hears(widget).then(|| listing.clone());
        let taken = self
            .window_def_mut(def)
            .and_then(|tree| tree.find_mut(widget))
            .and_then(|w| w.kind.as_element_mut())
            .is_some_and(|el| el.listed(ticket, listing));
        if taken && let Some(listing) = heard {
            self.file_dialog_listed(widget, listing.as_ref().map_err(String::as_str));
        }
        taken
    }
}
