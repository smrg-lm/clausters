//! The host's methods over the look the reader chose ([`crate::host::look`]).

use std::sync::Arc;

use crate::host::Host;
use crate::host::look::{Look, Pref};
use crate::host::remember::Remembered;
use crate::host::widget;

/// What the host keeps the choice under, among what it remembers.
const KEPT: &str = "look";

impl Host {
    /// **The memory the host keeps what windows were left as in**, and the
    /// look the reader chose there, laid on at once: a shell hands it its
    /// memory as it starts.
    pub fn keep_memory(&mut self, remembered: Remembered) {
        self.remembered = remembered;
        self.look.pref = self
            .remembered
            .host(KEPT)
            .and_then(|v| serde_json::from_value::<Pref>(v).ok());
        self.lay_look();
    }

    /// The look the reader chose, if one is.
    pub fn look_pref(&self) -> Option<Pref> {
        self.look.pref
    }

    /// **Verb `verb` chooses the look**, kept at once: answers the windows
    /// to draw again, none for a verb that is not the look's.
    pub fn choose_look(&mut self, verb: &str) -> Vec<i32> {
        let drawn = crate::host::graphics::controls::dark(&self.theme);
        let Some(pref) = Look::chosen(verb, drawn) else {
            return Vec::new();
        };
        self.look.pref = Some(pref);
        self.remembered.keep_host(KEPT, serde_json::json!(pref));
        self.remembered.save();
        self.lay_look()
    }

    /// **The platform prefers dark** (`dark`), as its front says: answers
    /// the windows to draw again where the look followed it.
    pub fn set_system_dark(&mut self, dark: bool) -> Vec<i32> {
        if self.look.set_system(dark) {
            self.lay_look()
        } else {
            Vec::new()
        }
    }

    /// **The look chosen, laid over the host's colors** where it is not
    /// the one drawn: every window's theme groups resolved again over it.
    /// Answers the windows to draw again.
    fn lay_look(&mut self) -> Vec<i32> {
        let Some(dark) = self.look.dark() else {
            return Vec::new();
        };
        if crate::host::graphics::controls::dark(&self.theme) == dark {
            return Vec::new();
        }
        let look = if dark { "dark" } else { "light" };
        self.theme
            .overlay([(clausters_gui_draw::theme::LOOK, look)]);
        let base = Arc::new(self.theme.clone());
        let ids = self.window_def_ids();
        for &id in &ids {
            if let Some(tree) = self.window_def_mut(id) {
                widget::resolve_style(tree, &base);
            }
        }
        ids
    }
}
