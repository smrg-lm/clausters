//! The host's methods over a window's status line
//! ([`crate::host::status`]).

use crate::host::Host;
use crate::host::status::*;
use std::collections::HashMap;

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

    /// **Scrolls window `def_id`'s open status log** by `steps` notches of
    /// the wheel (positive is back through it), answering whether it moved
    /// -- which is what tells a front whether to repaint.
    ///
    /// The band is measured here rather than passed in, so the clamp is
    /// against the lines actually on screen and not against a caller's guess.
    pub fn scroll_status(&self, def_id: i32, fb_w: u32, fb_h: u32, steps: f64) -> bool {
        let Some(band) = self.status_bar_rect(def_id, fb_w, fb_h) else {
            return false;
        };
        let visible = Status::visible_lines(band, self.metrics_for(def_id));
        let mut status = self.status.borrow_mut();
        let status = status.entry(def_id).or_default();
        // a notch of lines (`Span::notch_lines`), a line of the log a line
        let lines =
            crate::host::scroll::Span::new(status.len() as f32, visible as f32).notch_lines(1.0);
        status.scroll_by((steps * f64::from(lines)).round() as isize, visible)
    }

    /// Whether window `def_id`'s status bar is opened into its log area.
    pub fn status_open(&self, def_id: i32) -> bool {
        self.status
            .borrow()
            .get(&def_id)
            .is_some_and(Status::is_open)
    }

    /// Opens or closes window `def_id`'s status bar, answering whether that
    /// moved anything -- which is what tells a front whether to repaint.
    pub fn set_status_open(&self, def_id: i32, open: bool) -> bool {
        self.status
            .borrow_mut()
            .entry(def_id)
            .or_default()
            .set_open(open)
    }
}
