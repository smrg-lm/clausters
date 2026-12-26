//! The host's methods over the look the reader chose ([`crate::host::look`]).

use crate::host::Host;
use crate::host::look::{Look, Pref};
use crate::host::remember::Remembered;
use crate::host::style::Layer;
use crate::host::widget;
use clausters_gui_draw::metrics::Metrics;
use serde_json::{Map, Value};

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
        let Some(pref) = Look::chosen(verb, self.styles.dark()) else {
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

    /// **The look chosen, put under what was laid over the host's colors**
    /// where it is not the one drawn ([`crate::host::style`]): every window's
    /// theme groups resolved again over it. Answers the windows to draw
    /// again.
    fn lay_look(&mut self) -> Vec<i32> {
        match self.look.dark() {
            Some(dark) if self.styles.choose(dark) => self.restyle(),
            _ => Vec::new(),
        }
    }

    /// **A table of colors laid on `layer`** ([`crate::host::style`]), every
    /// window resolved again from what results. Answers what of it could not
    /// be read.
    pub fn lay_theme(&mut self, layer: Layer, table: &Map<String, Value>) -> Vec<String> {
        let warnings = self.styles.lay_theme(layer, table);
        // a script that gives its look up gives it back to the reader's
        if table.get(clausters_gui_draw::theme::LOOK) == Some(&Value::Null)
            && let Some(dark) = self.look.dark()
        {
            self.styles.choose(dark);
        }
        self.restyle();
        warnings
    }

    /// **A table of sizes laid on `layer`**, every window's read again at the
    /// scale it is on. Answers what of it could not be read.
    pub fn lay_metrics(&mut self, layer: Layer, table: &Map<String, Value>) -> Vec<String> {
        let warnings = self.styles.lay_metrics(layer, table);
        self.metrics = self.styles.metrics(&[]);
        for id in self.window_def_ids() {
            self.settle_sizes(id);
        }
        warnings
    }

    /// The colors read from the layers again, in every window: the windows to
    /// draw again.
    fn restyle(&mut self) -> Vec<i32> {
        self.theme = self.styles.theme(&[]);
        let ids = self.window_def_ids();
        for &id in &ids {
            self.style_window(id);
        }
        ids
    }

    /// Window `id`'s theme groups resolved again over its scopes' colors.
    pub(crate) fn style_window(&mut self, id: i32) {
        let colors = self.window_def(id).map(|tree| self.styles.theme_of(tree));
        if let (Some(colors), Some(tree)) = (colors, self.window_def_mut(id)) {
            widget::resolve_style(tree, &colors);
        }
    }

    /// The logical sizes of window `id`: its scopes' ([`crate::host::style`]).
    pub(crate) fn sizes_of(&self, id: i32) -> Metrics {
        if self.styles.any_scoped() {
            self.styles.metrics(&self.window_keys(id))
        } else {
            self.metrics
        }
    }

    /// **Window `id`'s sizes read again** at the scale it is on, after its
    /// scopes or the tables changed.
    pub(crate) fn settle_sizes(&mut self, id: i32) {
        let scale = self.ui_scale(id);
        let sizes = self.sizes_of(id).resolved(scale);
        self.resolved_metrics.insert(id, sizes);
    }
}
