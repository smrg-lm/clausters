//! The host's methods over a window's status line
//! ([`crate::host::status`]).

use crate::host::menu::Entry;
use crate::host::status::*;
use crate::host::{Host, HostEffect};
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
    pub fn say(&self, def_id: i32, line: Line) {
        if let Some(reason) = line.refusal() {
            self.heard(def_id, reason);
        }
        self.status
            .borrow_mut()
            .entry(def_id)
            .or_default()
            .say(line);
    }

    /// **[`Self::say`] of what comes with no gesture to draw it**, an answer
    /// or the end of a run: the bar it is said on is drawn again, the dock's
    /// footer where the window has none of its own.
    ///
    /// **It is what the owner did with the last report**, so nothing else is
    /// said of it: a dialog's answer refused is a refusal, and the verb the
    /// dialog was for ([`Self::say_did`]) does not cover it.
    pub(crate) fn say_late(&self, def_id: i32, line: Line, effects: &mut Vec<HostEffect>) {
        self.unsaid(def_id, false);
        self.say(def_id, line);
        self.status_drawn_late(def_id, effects);
    }

    /// The bar window `def_id`'s lines are said on, drawn again.
    fn status_drawn_late(&self, def_id: i32, effects: &mut Vec<HostEffect>) {
        if self.status_away(def_id) {
            effects.extend(
                (self.status_footers().into_iter())
                    .filter(|&footer| self.status_moved(footer))
                    .map(HostEffect::Redraw),
            );
        } else {
            effects.push(HostEffect::Redraw(def_id));
        }
    }

    /// **Says what `args`, reported to the owner of window `def_id`, did**: its
    /// `line`, or, where a report says none, what its owner did with it, once
    /// it answers ([`Self::say_did`]).
    ///
    /// What a file dialog's own widgets report is not said: it goes to the
    /// host and to no owner, and the dialog shows it. What the owner answers
    /// to the dialog's report is, as any answer.
    pub(crate) fn say_report(
        &self,
        def_id: i32,
        line: Option<Line>,
        args: &[clausters_core::wire::osc::OscType],
    ) {
        if line.is_some() || !Line::holds(args) {
            self.unsaid(def_id, line.is_none());
        }
        if let Some(line) = line
            && !line.widget.is_some_and(|id| self.file_dialog_hears(id))
        {
            self.say(def_id, line);
        }
    }

    fn unsaid(&self, def_id: i32, unsaid: bool) {
        let mut status = self.status.borrow_mut();
        status.entry(def_id).or_default().unsaid = unsaid;
    }

    /// **What the owner of window `def_id` did with the last report**, said
    /// where the report itself said nothing: a list or a dialog reports what
    /// was pressed, and only its owner knows what that did. An undo or a redo
    /// says of itself only that, so its line names the entry it stepped over,
    /// `step`.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(crate) fn say_did(
        &self,
        def_id: i32,
        what: &str,
        step: Option<&str>,
        effects: &mut Vec<HostEffect>,
    ) {
        let line = {
            let status = self.status.borrow();
            let said = status.get(&def_id);
            if said.is_some_and(|s| s.unsaid) {
                Some(Line::of_owner(what))
            } else {
                (step.zip(said.and_then(Status::last))).and_then(|(step, last)| last.stepped(step))
            }
        };
        if let Some(line) = line {
            self.say_late(def_id, line, effects);
        }
    }

    /// **Work of window `def_id` ended**: its bar stops saying what was
    /// refused for it.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(crate) fn status_settled(&self, def_id: i32, effects: &mut Vec<HostEffect>) {
        let settled = |s: &mut Status| s.settle();
        if !(self.status.borrow_mut().get_mut(&def_id)).is_some_and(settled) {
            return;
        }
        self.status_drawn_late(def_id, effects);
    }

    /// **Says on window `def_id`'s bar that verb `verb` was not performed**,
    /// and why.
    pub(crate) fn refuse_verb(&self, def_id: i32, verb: &str, why: &str) {
        let none = serde_json::Map::new();
        let props = self.registry.get(def_id).map_or(&none, |w| &w.props);
        self.say(def_id, Line::of_refused(verb, props, why));
    }

    /// The verb being performed, if one is.
    pub(crate) fn performing(&self) -> Option<Performing> {
        self.performing.borrow().clone()
    }

    /// **Does `act` as the verb `name` performed**: every edit it reports is
    /// said by the verb's label, or by the entry's it was picked by
    /// ([`Self::as_picked`]).
    pub(crate) fn as_verb<T>(&mut self, name: &str, act: impl FnOnce(&mut Self) -> T) -> T {
        let picked = (self.performing.borrow().as_ref())
            .filter(|p| p.verb == name)
            .and_then(|p| p.picked.clone());
        self.as_performing(name, picked, act)
    }

    /// [`Self::as_verb`] of an entry of a list, `label` being what the entry
    /// says: one verb may stand under several.
    pub(crate) fn as_picked<T>(
        &mut self,
        name: &str,
        label: String,
        act: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.as_performing(name, Some(label), act)
    }

    fn as_performing<T>(
        &mut self,
        name: &str,
        picked: Option<String>,
        act: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let performing = Performing {
            verb: name.to_string(),
            picked,
        };
        let before = self.performing.replace(Some(performing));
        let out = act(self);
        self.performing.replace(before);
        out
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

    /// **Whom window `def_id`'s bar speaks for**: itself, or -- for a
    /// dock's footer -- the pane with the keyboard.
    pub(crate) fn status_voice(&self, def_id: i32) -> i32 {
        self.status_voice
            .get(&def_id)
            .copied()
            .filter(|pane| self.window_def(*pane).is_some())
            .unwrap_or(def_id)
    }

    /// **Pane `def_id`'s bar is its dock's footer's** (`away`), or its own.
    /// Answers whether that changed.
    pub(crate) fn set_status_away(&mut self, def_id: i32, away: bool) -> bool {
        if away {
            self.status_away.insert(def_id)
        } else {
            self.status_away.remove(&def_id)
        }
    }

    /// Whether pane `def_id`'s bar is its dock's footer's.
    pub(crate) fn status_away(&self, def_id: i32) -> bool {
        self.status_away.contains(&def_id)
    }

    /// **Dock footer `footer` speaks for `pane`**, or for itself alone.
    /// Answers whether that changed.
    pub(crate) fn set_status_voice(&mut self, footer: i32, pane: Option<i32>) -> bool {
        let was = match pane {
            Some(p) => self.status_voice.insert(footer, p),
            None => self.status_voice.remove(&footer),
        };
        was != pane
    }

    /// The dock footers there are, whatever they speak for.
    pub(crate) fn status_footers(&self) -> Vec<i32> {
        self.status_voice.keys().copied().collect()
    }

    /// **The sections window `def_id`'s bar shows**, each with the window
    /// whose verb it performs. A dock's footer holds the pane's it speaks
    /// for inside its own, at both ends: its left ones first and its right
    /// ones last, so what the application says stands at the bar's edges
    /// and what the pane says beside it.
    pub(crate) fn status_sections(&self, def_id: i32) -> Vec<(i32, Section)> {
        let of = |window: i32, side: Side| -> Vec<(i32, Section)> {
            let Some(tree) = self.window_def(window) else {
                return Vec::new();
            };
            sections(tree)
                .iter()
                .cloned()
                .chain(self.element_sections(window))
                .filter(|s| s.side == side)
                .map(|s| (window, s))
                .collect()
        };
        let voice = self.status_voice(def_id);
        let mut out = of(def_id, Side::Left);
        if voice != def_id {
            out.extend(of(voice, Side::Left));
            out.extend(of(voice, Side::Right));
        }
        out.extend(of(def_id, Side::Right));
        // **the server, at the far end**: the host's, said once per bar
        if let Some(server) = self.bar_server(def_id) {
            out.push((def_id, server.section()));
        }
        out
    }

    /// **Which server window `def_id`'s bar speaks of**: the one its window
    /// plays on, or -- for a dock's footer -- the one the pane it speaks for
    /// does. An application's window plays on the applications' engine,
    /// whose rate and load are its own beside the attached server's.
    pub(crate) fn player_of(&self, def_id: i32) -> Player {
        if self.source_of(self.status_voice(def_id)).is_some() {
            Player::Applications
        } else {
            Player::Attached
        }
    }

    /// How the server window `def_id`'s bar speaks of last said it is.
    fn bar_server(&self, def_id: i32) -> Option<&ServerStatus> {
        match self.player_of(def_id) {
            Player::Applications => self.apps_said.as_ref(),
            Player::Attached => (self.server_said.as_ref()).filter(|_| self.server().is_some()),
        }
    }

    /// Whether window `def_id` has a bar of its own on screen.
    fn carves_bar(&self, def_id: i32) -> bool {
        !self.status_away(def_id) && self.window_def(def_id).is_some_and(shown)
    }

    /// Whether a bar of `windows` says how `player` is.
    fn says(&self, player: Player, windows: &[i32]) -> bool {
        (player == Player::Applications || self.server().is_some())
            && !self.status_hidden().contains(SERVER)
            && windows
                .iter()
                .any(|&def| self.carves_bar(def) && self.player_of(def) == player)
    }

    /// **Whether a bar of `windows` says a server**: one carved and shown,
    /// whose window has a server to speak of, and whose reader did not hide
    /// it. The fronts ask how they are ([`Self::ask_servers`]) every
    /// [`SERVER_MS`], and only while one does.
    pub(crate) fn says_server(&self, windows: &[i32]) -> bool {
        self.says(Player::Attached, windows) || self.says(Player::Applications, windows)
    }

    /// **Asks each server a bar of `windows` speaks of how it is**; what it
    /// answers is heard by [`Self::heard_server`].
    pub(crate) fn ask_servers(&mut self, windows: &[i32]) {
        if self.says(Player::Attached, windows)
            && let Some(server) = self.server()
        {
            let _ = server.send(server_status_ask());
        }
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if self.says(Player::Applications, windows) {
            self.ask_applications_engine();
        }
    }

    /// **`player` said how it is** (its `/server_status.reply`): what the
    /// bars say of it and the list of its figures where one is open, and
    /// the windows to draw again where that moved, each with whether its
    /// frame is a whole one.
    ///
    /// The bar's section of the server is a reading, drawn on the live
    /// layer ([`Section::live`](crate::host::widget::Section::live)), so a
    /// reply that moves what it says draws that layer alone, and the frame places it anew only
    /// when it no longer fits where it stood. A window with the list of the
    /// figures open is drawn whole: the list is in its picture.
    pub(crate) fn heard_server(
        &mut self,
        player: Player,
        args: &[clausters_core::wire::osc::OscType],
    ) -> Vec<(i32, bool)> {
        let said = ServerStatus::read(args);
        let held = match player {
            Player::Attached => &mut self.server_said,
            Player::Applications => &mut self.apps_said,
        };
        if said == *held {
            return Vec::new();
        }
        // the measures move at every reply, and the bar says them rounded
        let section = |of: &Option<ServerStatus>| of.as_ref().map(ServerStatus::section);
        let moved = section(&said) != section(held);
        *held = said;
        let speak: Vec<i32> = (self.window_def_ids().into_iter())
            .filter(|&def| self.carves_bar(def) && self.player_of(def) == player)
            .collect();
        // **an open list of the figures says them again**, where it is
        let rows = speak.first().map(|&def| self.server_rows(def));
        let mut listing = Vec::new();
        for (&def, popups) in &mut self.popups {
            if let Some(rows) = rows.as_ref().filter(|_| speak.contains(&def))
                && let Some(stack) = popups.stack.as_mut()
                && stack.owner == crate::host::popup::Owner::Server
                && let Some(level) = stack.levels.first_mut()
            {
                level.entries = rows.clone();
                listing.push(def);
            }
        }
        speak
            .into_iter()
            .map(|def| (def, listing.contains(&def)))
            .filter(|(_, listed)| moved || *listed)
            .collect()
    }

    /// **The figures of the server window `def_id`'s bar speaks of**, as
    /// rows of a list that is read: what a press on its section opens, and
    /// what an open one is rewritten with as each reply comes.
    pub(crate) fn server_rows(&self, def_id: i32) -> Vec<Entry> {
        let Some(status) = self.bar_server(def_id) else {
            return Vec::new();
        };
        status
            .rows()
            .into_iter()
            .map(|row| match row {
                Some((what, value)) => Entry::note(what, &value),
                None => Entry::separator(),
            })
            .collect()
    }

    /// **What window `window`'s element says of itself on the bar**
    /// ([`Element::status_items`](crate::host::widget::Element::status_items)):
    /// the one with the keys there, else the window's `main`.
    fn element_sections(&self, window: i32) -> Vec<Section> {
        let Some(tree) = self.window_def(window) else {
            return Vec::new();
        };
        let main = match &tree.kind {
            crate::host::widget::WidgetKind::Window { main, .. } => *main,
            _ => None,
        };
        let id = self
            .focused()
            .filter(|(d, _)| *d == window)
            .map(|(_, id)| id)
            .or(main);
        id.and_then(|id| tree.find(id))
            .and_then(|w| w.kind.as_element())
            .map(|el| el.status_items())
            .unwrap_or_default()
    }

    /// **The work in progress window `def_id`'s bar shows**: its own, or
    /// the pane's its footer speaks for.
    pub(crate) fn status_progress(&self, def_id: i32) -> Option<(f32, String)> {
        match &self.window_def(self.status_voice(def_id))?.kind {
            crate::host::widget::WidgetKind::Window { progress, .. } => progress.clone(),
            _ => None,
        }
    }

    /// **What window `def_id`'s element under the pointer said** in its last
    /// whole frame. Answers whether that changed.
    pub(crate) fn set_reading(&self, def_id: i32, reading: Option<String>) -> bool {
        let mut readings = self.readings.borrow_mut();
        match reading {
            Some(r) => readings.insert(def_id, r.clone()) != Some(r),
            None => readings.remove(&def_id).is_some(),
        }
    }

    /// **What is under the pointer in another window**, for a dock's
    /// footer: what a pane whose bar it is said last. `None` for any other
    /// window, which reads its own.
    pub(crate) fn status_reading(&self, def_id: i32) -> Option<String> {
        if !self.status_voice.contains_key(&def_id) {
            return None;
        }
        let readings = self.readings.borrow();
        let voice = self.status_voice(def_id);
        readings.get(&voice).cloned().or_else(|| {
            self.status_away
                .iter()
                .find_map(|pane| readings.get(pane).cloned())
        })
    }

    /// **A stamp of what window `def_id`'s bar says**: whom it speaks for,
    /// the lines, the sections, the progress and the reading. A front
    /// redraws a dock's footer when a pane's frame moved it.
    pub(crate) fn status_stamp(&self, def_id: i32) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let voice = self.status_voice(def_id);
        voice.hash(&mut h);
        if let Some(status) = self.status.borrow().get(&voice) {
            status.len().hash(&mut h);
            if let Some(last) = status.last() {
                last.text.hash(&mut h);
            }
        }
        for (window, section) in self.status_sections(def_id) {
            window.hash(&mut h);
            format!("{section:?}").hash(&mut h);
        }
        if let Some((fraction, label)) = self.status_progress(def_id) {
            fraction.to_bits().hash(&mut h);
            label.hash(&mut h);
        }
        self.status_reading(def_id).hash(&mut h);
        h.finish()
    }

    /// **Window `def_id`'s bar was drawn now**, saying what it says.
    pub(crate) fn status_drawn(&self, def_id: i32) {
        // only a footer is drawn for what another window says
        if !self.status_voice.contains_key(&def_id) {
            return;
        }
        let stamp = self.status_stamp(def_id);
        self.status_drawn.borrow_mut().insert(def_id, stamp);
    }

    /// Whether what window `def_id`'s bar says moved since it was drawn.
    pub(crate) fn status_moved(&self, def_id: i32) -> bool {
        self.status_drawn.borrow().get(&def_id) != Some(&self.status_stamp(def_id))
    }

    /// **Where each part of window `def_id`'s bar is**, as the frame drew
    /// it with nothing under the pointer -- which is the case whenever the
    /// pointer is on the bar.
    pub(crate) fn status_parts(&self, def_id: i32, fb_w: u32, fb_h: u32) -> Vec<(Part, Rect)> {
        let Some(band) = self.status_bar_rect(def_id, fb_w, fb_h) else {
            return Vec::new();
        };
        let sections = self.status_sections(def_id);
        let progress = self.status_progress(def_id);
        let statuses = self.status.borrow();
        let row_of = Row {
            sections: &sections,
            hidden: Some(self.status_hidden()),
            status: statuses.get(&self.status_voice(def_id)),
            reading: None,
            progress: progress.as_ref(),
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
            if !rect.contains(x, y) {
                return None;
            }
            // the last thing done, where the bar has no room for all of it
            if *part == Part::History {
                let said = self.status.borrow();
                let line = said.get(&self.status_voice(def_id))?.last()?;
                let m = self.metrics_for(def_id);
                let cut =
                    clausters_gui_draw::font::width(&line.text, crate::host::status::text_size(m))
                        > rect.w - m.pad;
                return cut.then(|| crate::host::popup::Tip {
                    widget: def_id,
                    text: line.text.clone(),
                    key: None,
                    anchor: *rect,
                    fill: None,
                    at_once: false,
                });
            }
            let Part::Section(i) = part else { return None };
            let (_, section) = self.status_sections(def_id).get(*i)?.clone();
            let key = section
                .verb
                .as_deref()
                .and_then(|v| self.key_label(def_id, v));
            let text = section
                .tip
                .clone()
                .or_else(|| section.verb.as_deref().map(crate::host::keymap::describe))?;
            Some(crate::host::popup::Tip {
                widget: def_id,
                text,
                key,
                anchor: *rect,
                fill: None,
                at_once: false,
            })
        });
        Some(tip)
    }

    /// **The window's recent lines**, oldest first, as rows of a list that
    /// is read: what a press on the last thing done opens. A dock's
    /// footer's are the pane's it speaks for. A line longer than the widest
    /// list goes on in the rows under it, so a refusal's reason is read whole.
    pub(crate) fn status_lines(&self, def_id: i32) -> Vec<Entry> {
        let m = self.metrics_for(def_id);
        let size = crate::host::popup::list_size(m);
        let room = m.menu_max_w - 2.0 * (m.menu_inset + m.menu_item_x) - m.scrollbar_w;
        let rows = |text: &str| clausters_gui_draw::font::wrap(text, room, size);
        self.status
            .borrow()
            .get(&self.status_voice(def_id))
            .map(|s| {
                s.lines()
                    .flat_map(|l| rows(&l.text))
                    .map(|row| Entry::note(&row, ""))
                    .collect()
            })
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
        for (_, section) in self.status_sections(def_id) {
            // the server's is one of the host's own, below
            let own = OWN.iter().any(|(key, _)| *key == section.key);
            if !own && seen.insert(section.key.clone()) {
                entries.push(check(section.name(), &section.key));
            }
        }
        if !entries.is_empty() {
            entries.push(Entry::separator());
        }
        entries.extend(OWN.iter().map(|(key, name)| check(name, key)));
        entries
    }
}
