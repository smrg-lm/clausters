//! The host's methods over a window's status line
//! ([`crate::host::status`]).

use crate::host::Host;
use crate::host::menu::Entry;
use crate::host::status::*;
use clausters_gui_draw::rect::Rect;
use std::collections::HashMap;

/// What the host keeps the hidden sections under, among what it remembers.
const KEPT: &str = "status_hidden";

impl Host {
    /// **Says one line on window `def_id`'s status bar** (see this module).
    ///
    /// `&self` rather than `&mut self` because the two things that say
    /// anything -- an edit going out, and the answer coming back -- both hold
    /// the widget tree while they do it. It is the same `RefCell` reasoning as
    /// [`outbox`](Self::outbox), and for the same reason: the alternative is
    /// each front keeping its own copy of the log, which is two logs.
    ///
    /// What a file dialog's own widgets report is not said: it goes to the
    /// host and to no owner, and the dialog shows it.
    pub fn say(&self, def_id: i32, line: Line) {
        if line.widget.is_some_and(|id| self.file_dialog_hears(id)) {
            return;
        }
        self.status
            .borrow_mut()
            .entry(def_id)
            .or_default()
            .say(line);
    }

    /// Every window's status, for a front about to draw one. The `Ref` is held
    /// by the caller for the length of the frame it feeds.
    pub(crate) fn statuses(&self) -> std::cell::Ref<'_, HashMap<i32, Status>> {
        self.status.borrow()
    }

    /// **The sections the reader hid**, in every window: read from what the
    /// host remembers the first time it is asked.
    pub fn status_hidden(&self) -> &Hidden {
        self.status_hidden.get_or_init(|| {
            self.remembered
                .host(KEPT)
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default()
        })
    }

    /// **Shows or hides the section `key`** on every bar, kept at once
    /// among what the host remembers. Answers whether it is shown now.
    pub fn toggle_status_section(&mut self, key: &str) -> bool {
        let mut hidden = self.status_hidden().clone();
        let shown = !hidden.remove(key);
        if shown {
            hidden.insert(key.to_string());
        }
        self.remembered.keep_host(KEPT, serde_json::json!(hidden));
        self.remembered.save();
        self.status_hidden = std::cell::OnceCell::from(hidden);
        !shown
    }

    /// **Where each part of window `def_id`'s bar is**, as the frame drew
    /// it with nothing under the pointer -- which is the case whenever the
    /// pointer is on the bar.
    pub(crate) fn status_parts(&self, def_id: i32, fb_w: u32, fb_h: u32) -> Vec<(Part, Rect)> {
        let Some(band) = self.status_bar_rect(def_id, fb_w, fb_h) else {
            return Vec::new();
        };
        let Some(tree) = self.window_def(def_id) else {
            return Vec::new();
        };
        let statuses = self.status.borrow();
        let row_of = Row {
            sections: sections(tree),
            hidden: Some(self.status_hidden()),
            status: statuses.get(&def_id),
            reading: None,
            progress: match &tree.kind {
                crate::host::widget::WidgetKind::Window { progress, .. } => progress.as_ref(),
                _ => None,
            },
        };
        row(&row_of, band, self.metrics_for(def_id))
    }

    /// **The tip of the status bar's section at `(x, y)`**: `None` off the
    /// bar, `Some(None)` on a part of it that names none. A section's tip
    /// names it and the key its verb is bound to, as a tool's does; one with
    /// no tip of its own that performs a verb is named by the verb.
    pub(crate) fn status_tip(
        &self,
        def_id: i32,
        fb_w: u32,
        fb_h: u32,
        x: f64,
        y: f64,
    ) -> Option<Option<crate::host::popup::Tip>> {
        let band = self.status_bar_rect(def_id, fb_w, fb_h)?;
        if !band.contains(x, y) {
            return None;
        }
        let parts = self.status_parts(def_id, fb_w, fb_h);
        let tip = parts.iter().find_map(|(part, rect)| {
            let Part::Section(i) = part else { return None };
            if !rect.contains(x, y) {
                return None;
            }
            let section = sections(self.window_def(def_id)?).get(*i)?;
            let key = section.verb.as_deref().and_then(|v| self.keys.label(v));
            let text = section
                .tip
                .clone()
                .or_else(|| section.verb.as_deref().map(crate::host::keymap::describe))?;
            Some(crate::host::popup::Tip {
                widget: def_id,
                text,
                key,
                anchor: *rect,
            })
        });
        Some(tip)
    }

    /// **The window's recent lines**, oldest first, as rows of a list that
    /// is read: what a press on the last thing done opens.
    pub(crate) fn status_lines(&self, def_id: i32) -> Vec<Entry> {
        self.status
            .borrow()
            .get(&def_id)
            .map(|s| s.lines().map(|l| Entry::note(&l.text, "")).collect())
            .unwrap_or_default()
    }

    /// **The list of window `def_id`'s sections**, each with a check that
    /// says whether it is shown: what a right press on the bar opens.
    pub(crate) fn status_menu(&self, def_id: i32) -> Vec<Entry> {
        let hidden = self.status_hidden();
        let check = |name: &str, key: &str| {
            Entry::check(name, &format!("{SHOW}{key}"), !hidden.contains(key))
        };
        let mut entries: Vec<Entry> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        if let Some(tree) = self.window_def(def_id) {
            for section in sections(tree) {
                if seen.insert(section.key.clone()) {
                    entries.push(check(section.name(), &section.key));
                }
            }
        }
        if !entries.is_empty() {
            entries.push(Entry::separator());
        }
        entries.extend(OWN.iter().map(|(key, name)| check(name, key)));
        entries
    }
}
