//! The host's methods over its diagnostics ([`crate::host::diag`]): the
//! note a debug build says on a window's status bar.

#![cfg(any(debug_assertions, feature = "diagnostics"))]

use crate::host::Host;
use crate::host::diag::{Level, emit};
use crate::host::status::Line;

impl Host {
    /// Says one note on a window's status bar, and in the platform log with
    /// it.
    ///
    /// Called only through `diag::note!`, which is what keeps the formatting
    /// out of a release build; it is `pub` because the macro expands at the
    /// call site.
    pub fn note_on(&self, def_id: i32, verb: &str, text: String) {
        emit(Level::Debug, &text);
        self.say(def_id, Line::of_note(verb, text));
    }
}
