//! **The reader's preferences, as the host keeps them and shows them**:
//! what each application starts as ([`clausters_apps::preferences`] says
//! what may be chosen, and draws the window it is chosen in).
//!
//! They are kept in a file of their own beside the user configuration, or in
//! a page's storage, through the [`Record`] every memory of the host's is
//! kept by, and read again before an application opens and before the
//! window shows them, since two programs share the file. Only what was
//! chosen is written, over what the file holds then. **A file with a mistake
//! in it is left as it is**: the host goes by the applications' own values,
//! keeps what is chosen for as long as it runs, and says so, rather than
//! write over what a reader wrote.
//!
//! The window is the host's over an application's ([`Host::open_preferences`]),
//! as the storage's is: in the window's tree as any dialog, no client's, and
//! freed as it closes. It shows the sections of the application whose window
//! it was asked from, and no other's.
//!
//! **A choice moves the windows open at once**: the applications' thread
//! is told (`Host::go_by`) and moves each window of the application by
//! the verbs its menus use. **What is chosen of the engine they play on boots
//! it again** ([`Host::booted`]), and is in force and kept only once it runs
//! so: refused by the device, the engine is as it was and the window says why.
//! **The space bar is moved here instead**: what
//! it does is the key table's `play` in a window whose application plays or pauses
//! ([`Host::key_verb`]), so a menu, a tip and the key sheet say the same as
//! the press does; where `[gui.keys]` or a script binds `play`, their word
//! stands. **The view that goes to the position cursor is read here too**
//! ([`Host::cursor_in_view`]), where the cursor is put.

use std::collections::VecDeque;
use std::sync::Arc;

use clausters_apps::preferences::{self, ENGINE, Preferences, Row, Said, Section, Shown};
use clausters_core::wire::osc::{OscMessage, OscType};
use serde_json::{Value, json};

use super::guidef::GuiNode;
use super::protocol::{int_arg, string_arg};
use super::remember::{Merge, Record};
use super::widget::element::{Key, Mods};
use super::{ClientId, Host, HostEffect, diag};

/// The file they are kept in, beside the user configuration or in a page's
/// storage.
pub const FILE: &str = "preferences.json";

/// The file the native host keeps them in (`$XDG_CONFIG_HOME/clausters/`).
#[cfg(not(target_arch = "wasm32"))]
pub fn default_path() -> Option<std::path::PathBuf> {
    let config = clausters_core::formats::config::user_config_path()?;
    Some(config.parent()?.join(FILE))
}

/// **What the host holds of the preferences.**
#[derive(Default)]
pub(crate) struct Held {
    chosen: Arc<Preferences>,
    /// Where they are kept, or `None` for a host that keeps none: a
    /// headless one, whose hand is a script's.
    record: Option<Box<dyn Record>>,
    /// What the record held when last read, so an unchanged file is not
    /// read through again.
    read: Option<Vec<u8>>,
    /// **What was asked of the engine and is not in force yet**, in order:
    /// the request and who is answered. The first is being booted
    /// ([`Host::booted`]).
    booting: VecDeque<(Value, Option<(ClientId, i32)>)>,
    /// The windows they are being chosen in, each over a window.
    pub(super) up: Vec<(i32, Shown)>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("chosen", &self.chosen)
            .field("kept", &self.record.is_some())
            .finish()
    }
}

impl Held {
    /// What was chosen, shared with whoever goes by it.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(super) fn chosen(&self) -> Arc<Preferences> {
        self.chosen.clone()
    }
}

impl Host {
    /// **Keeps the preferences in `record`**, and goes by what it holds: a
    /// shell hands it over as it starts, as it hands its memory.
    pub fn keep_preferences(&mut self, record: Box<dyn Record>) {
        self.preferences.record = Some(record);
        self.read_preferences();
    }

    /// What was chosen, as last read.
    pub fn preferences(&self) -> &Preferences {
        &self.preferences.chosen
    }

    /// **What the record holds, read again** where it can be: another
    /// program may have kept another choice since.
    pub(super) fn read_preferences(&mut self) {
        let held = &mut self.preferences;
        let Some(bytes) = held.record.as_ref().and_then(|r| r.read()) else {
            return;
        };
        if held.read.as_ref() == Some(&bytes) {
            return;
        }
        let kept = match serde_json::from_slice::<Value>(&bytes) {
            Ok(kept) => kept,
            Err(_) if bytes.trim_ascii().is_empty() => json!({}),
            Err(e) => {
                diag::warn!("{FILE} is not read, and nothing is written over it: {e}");
                held.read = Some(bytes);
                return;
            }
        };
        held.read = Some(bytes);
        let (chosen, passed) = self.preferences.chosen.read(&kept);
        for why in passed {
            diag::warn!("{FILE}: {why}");
        }
        self.go_by(chosen);
    }

    /// The preferences are `chosen` now: the applications told, and the
    /// windows that show them corrected.
    fn go_by(&mut self, chosen: Preferences) {
        if *self.preferences.chosen == chosen {
            return;
        }
        let was = std::mem::replace(&mut self.preferences.chosen, Arc::new(chosen));
        self.midi_preferred(&was, &self.preferences.chosen.clone());
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        {
            let chosen = self.preferences.chosen.clone();
            if let Some(audio) = &mut self.audio {
                audio.prefer(chosen);
            }
        }
        self.correct_preferences(None);
    }

    /// **The windows they are chosen in show what is in force**, and `why`
    /// the last choice of the engine's was not taken, or that it was.
    fn correct_preferences(&mut self, why: Option<&str>) {
        let mut up = std::mem::take(&mut self.preferences.up);
        let mut effects = Vec::new();
        for (window, shown) in &mut up {
            let Some(app) = self.preferring(*window) else {
                continue;
            };
            let chosen = self.preferences.chosen.clone();
            let mut set = shown.refresh(&|section, row| in_force(&chosen, app, section, row));
            set.extend(why.map_or_else(Vec::new, |why| shown.note(ENGINE, why)));
            for (widget, props) in set {
                self.set_props(widget, props.into_iter().collect(), &mut effects);
            }
        }
        self.preferences.up = up;
        self.pending_effects.extend(effects);
    }

    /// **Chooses what `request` names** (`{"audio": {"rms": false}}`, a null
    /// giving one back), whole or not at all and why, and keeps it at once.
    /// What it changes of the applications' engine is in force, and kept, once
    /// the engine is booted again with it, on a later turn; refused then, the
    /// request changes nothing.
    ///
    /// # Errors
    ///
    /// What [`Preferences::set`] refuses.
    pub fn set_preferences(&mut self, request: &Value) -> Result<(), String> {
        self.choose(request, None).map(|_| ())
    }

    /// [`Self::set_preferences`], answering whether it is in force already:
    /// `reply` is answered later where it is not ([`Self::booted`]).
    fn choose(&mut self, request: &Value, reply: Option<(ClientId, i32)>) -> Result<bool, String> {
        self.read_preferences();
        let mut chosen = Preferences::clone(&self.preferences.chosen);
        let moved = chosen.set(request)?;
        if moved.get(ENGINE).is_some() && self.boots(&chosen)? {
            self.preferences.booting.push_back((request.clone(), reply));
            return Ok(false);
        }
        self.keep_chosen(chosen, moved);
        Ok(true)
    }

    /// **Has the engine booted again as `chosen` says**, or waits to, behind
    /// another change of it; `false` where it runs so already, or is not open
    /// yet and is opened so.
    fn boots(&mut self, chosen: &Preferences) -> Result<bool, String> {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if let Some(audio) = &mut self.audio {
            return Ok(!self.preferences.booting.is_empty() || audio.boot(chosen)?);
        }
        let _ = chosen;
        Ok(false)
    }

    /// **The engine was booted again with the first change waiting**, or
    /// refused it and is as it was: whoever asked is answered, the windows
    /// that show the preferences are corrected, and the next is taken up.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(super) fn booted(&mut self, taken: Result<(), String>) {
        let Some((request, reply)) = self.preferences.booting.pop_front() else {
            return;
        };
        let taken = taken.map_err(|why| ("command", why)).and_then(|()| {
            self.read_preferences();
            let mut chosen = Preferences::clone(&self.preferences.chosen);
            let moved = chosen.set(&request).map_err(|why| ("value", why))?;
            self.keep_chosen(chosen, moved);
            Ok(())
        });
        let why = taken.as_ref().err().map_or("", |(_, why)| why);
        if !why.is_empty() {
            diag::warn!("the engine is as it was: {why}");
        }
        self.correct_preferences(Some(why));
        self.answer_chosen(reply, taken);
        for (request, reply) in std::mem::take(&mut self.preferences.booting) {
            match self.choose(&request, reply) {
                Ok(true) => self.answer_chosen(reply, Ok(())),
                Ok(false) => {}
                Err(why) => self.answer_chosen(reply, Err(("value", why))),
            }
        }
    }

    /// Answers `reply`, if anybody asked, how its choice went.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    fn answer_chosen(&mut self, reply: Option<(ClientId, i32)>, taken: Result<(), (&str, String)>) {
        if let Some((to, seq)) = reply {
            let answer = taken
                .map(|()| self.preferences.chosen.all())
                .map_err(|(kind, why)| (kind.to_string(), why));
            let msg = super::apps::app_reply(seq, answer);
            self.pending_effects.push(HostEffect::Send { to, msg });
        }
    }

    /// **The devices this machine has**, for the windows the engine's are
    /// chosen in.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(super) fn devices_found(&mut self, outputs: &[String], inputs: &[String]) {
        use preferences::engine::{INPUT, OUTPUT};
        let mut up = std::mem::take(&mut self.preferences.up);
        let mut effects = Vec::new();
        for (_, shown) in &mut up {
            for (key, names) in [(OUTPUT, outputs), (INPUT, inputs)] {
                for (widget, props) in shown.offer(ENGINE, key, names) {
                    self.set_props(widget, props.into_iter().collect(), &mut effects);
                }
            }
        }
        self.preferences.up = up;
        self.pending_effects.extend(effects);
    }

    /// `chosen` in force, and what `moved` to it kept.
    fn keep_chosen(&mut self, chosen: Preferences, moved: Value) {
        self.go_by(chosen);
        if let Some(record) = &self.preferences.record {
            let merge: Merge = Box::new(move |kept| {
                preferences::merged(kept, &moved).unwrap_or_else(|e| {
                    diag::warn!("{FILE} is left as it is, and the choice is not kept: {e}");
                    kept.unwrap_or_default().to_vec()
                })
            });
            if let Err(e) = record.update(merge) {
                diag::warn!("preferences: not kept: {e}");
            }
        }
    }

    /// **The application whose preferences window `def_id` offers**, if it is
    /// one's.
    pub(crate) fn preferring(&self, def_id: i32) -> Option<&'static str> {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        return self.app_of(def_id);
        #[cfg(not(any(not(target_arch = "wasm32"), feature = "apps")))]
        {
            let _ = def_id;
            None
        }
    }

    /// **Performs verb `name` where it is the preferences'** -- their window
    /// shown, or the settings a panel shows made what a new window starts
    /// with -- or `None` for another verb, and in a window of no application.
    pub(crate) fn preferences_verb(&mut self, def_id: i32, name: &str) -> Option<Vec<HostEffect>> {
        self.preferring(def_id)?;
        let mut effects = Vec::new();
        match name {
            preferences::VERB => self.open_preferences(def_id, None, &mut effects),
            clausters_apps::transport::MIDI_PORTS => {
                self.open_preferences(def_id, Some(preferences::MIDI), &mut effects);
            }
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            preferences::SETTINGS_DEFAULT => {
                let asked = self
                    .audio_host()
                    .ask(super::audio_app::ToApp::Settings { def_id });
                if let Err(why) = asked {
                    diag::warn!("preferences: {why}");
                }
            }
            _ => return None,
        }
        Some(effects)
    }

    /// **The preferences of window `window`'s application shown over it**
    /// (the `preferences` verb), each in force as it is chosen, at the section
    /// named `at` or the first. Nothing happens under another dialog.
    pub(super) fn open_preferences(
        &mut self,
        window: i32,
        at: Option<&str>,
        effects: &mut Vec<HostEffect>,
    ) {
        let Some(app) = self.preferring(window) else {
            return;
        };
        if self.window_def(window).is_none() || self.dialog(window).is_some() {
            return;
        }
        self.read_preferences();
        let sections = self.preferences.chosen.shown_in(app);
        let ids = Shown::ids(&sections);
        let Some(base) = self
            .widget_ids
            .alloc_block(ids)
            .and_then(|id| i32::try_from(id).ok())
        else {
            return diag::warn!("the preferences: the host's widget ids are spent");
        };
        let chosen = self.preferences.chosen.clone();
        let shown = Shown::new(&sections, base, at, &|section, row| {
            in_force(&chosen, app, section, row)
        });
        let Some(node) = node_of(&shown) else {
            return;
        };
        if self.put_over(window, &node, effects) {
            self.preferences.up.push((window, shown));
            // the names of the devices come in while it is up
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            self.audio_host().find_devices();
        }
    }

    /// **A window defined again under its preferences keeps them up**: its
    /// owner's tree does not name them.
    pub(super) fn keep_preferences_up(&self, window: i32, node: &mut GuiNode) {
        for (over, shown) in &self.preferences.up {
            if *over == window
                && let Some(dialog) = node_of(shown)
            {
                node.children.push(dialog);
            }
        }
    }

    /// **An event of the preferences' own widgets**, which no owner hears:
    /// `true` when it was one.
    pub(super) fn preferences_event(&mut self, message: &OscMessage) -> bool {
        let Some(OscType::Int(widget)) = message.args.first() else {
            return false;
        };
        let (tag, values) = match message.args.get(3) {
            Some(OscType::String(tag)) => (tag.as_str(), message.args.get(4..)),
            _ => ("", message.args.get(3..)),
        };
        let values: Vec<Value> = values
            .unwrap_or(&[])
            .iter()
            .map(super::document::atom)
            .collect();
        let Some((window, change, id, of)) =
            self.preferences.up.iter_mut().find_map(|(window, shown)| {
                let change = shown.event(*widget, tag, &values)?;
                let of = change.of;
                Some((*window, change, shown.id(), of))
            })
        else {
            return false;
        };
        let mut effects = Vec::new();
        for (widget, props) in change.set {
            self.set_props(widget, props.into_iter().collect(), &mut effects);
        }
        self.pending_effects.append(&mut effects);
        let Some(app) = self.preferring(window) else {
            return true;
        };
        let app = if of.is_empty() { app } else { of };
        let set = match change.said {
            Some(Said::Chosen { key, value }) => json!({app: {key: value}}),
            Some(Said::Restored(keys)) => {
                let keys: serde_json::Map<String, Value> =
                    keys.into_iter().map(|key| (key, Value::Null)).collect();
                json!({ app: keys })
            }
            Some(Said::Closed) => {
                // a name still being typed is the one it has
                let up = self.preferences.up.iter_mut();
                let left =
                    (up.filter(|(_, shown)| shown.id() == id)).find_map(|(_, shown)| shown.leave());
                self.free_own(id, &mut effects);
                self.pending_effects.extend(effects);
                let Some(change) = left else {
                    return true;
                };
                let Some(Said::Chosen { key, value }) = change.said else {
                    return true;
                };
                json!({change.of: {key: value}})
            }
            Some(Said::Pressed { .. }) | None => return true,
        };
        if let Err(e) = self.set_preferences(&set) {
            diag::warn!("preferences: {e}");
        }
        true
    }

    /// The preferences' windows that are gone, forgotten, and their ids
    /// given back.
    pub(super) fn preferences_forget_gone(&mut self) {
        let gone: Vec<(i32, Shown)> = {
            let registry = &self.registry;
            self.preferences
                .up
                .extract_if(.., |(_, shown)| !registry.contains(shown.id()))
                .collect()
        };
        for (_, shown) in gone {
            for id in shown.widgets() {
                self.widget_ids.free(i64::from(id));
            }
        }
    }

    /// `/gui_preferences <seq> [json]` ([`super::GUI_PREFERENCES`]).
    pub(super) fn on_preferences(
        &mut self,
        args: &[OscType],
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) {
        let Some(seq) = int_arg(args, 0) else {
            return diag::warn!("{from}: {} needs a seq", super::GUI_PREFERENCES);
        };
        let set = match string_arg(args, 1).map(serde_json::from_str::<Value>) {
            None => {
                self.read_preferences();
                Ok(true)
            }
            Some(Ok(request)) => self.choose(&request, Some((from, seq))),
            Some(Err(e)) => Err(format!("the preferences are no JSON: {e}")),
        };
        if set == Ok(false) {
            // answered once the engine is booted again
            return;
        }
        let answer = set
            .map(|_| self.preferences.chosen.all())
            .map_err(|why| ("value".to_string(), why));
        effects.push(HostEffect::Reply(super::apps::app_reply(seq, answer)));
    }

    /// **Whether the space bar pauses in window `def_id`**: its application's
    /// reader chose it, the window has a pause, and nobody bound `play`
    /// otherwise.
    fn space_pauses(&self, def_id: i32) -> bool {
        self.preferring(def_id).is_some_and(|app| {
            self.preferences.chosen.word(app, preferences::SPACE_BAR) == preferences::PLAY_PAUSE
        }) && !self.keys.user_bound(PLAY)
            && self.action_state(def_id, PAUSE, &self.clipboard).is_some()
    }

    /// **Whether window `def_id`'s view goes to the position cursor** where
    /// anything but the pointer on the view puts it: as its application's
    /// reader chose, and in a window of no application it does.
    pub(crate) fn cursor_in_view(&self, def_id: i32) -> bool {
        self.preferring(def_id)
            .is_none_or(|app| self.preferences.chosen.on(app, preferences::CURSOR_IN_VIEW))
    }

    /// **The verb a key performs in window `def_id`**, as the key table and
    /// the window's scopes have it, the space bar's as its reader chose.
    pub(crate) fn key_verb(&self, def_id: i32, key: &Key, mods: Mods) -> Option<String> {
        let scopes = self.window_keys(def_id);
        let verb = self.keys.lookup_in(key, mods, &scopes)?;
        Some(match verb {
            PLAY if self.space_pauses(def_id) => PAUSE.into(),
            verb => verb.into(),
        })
    }

    /// **The key window `def_id` performs `verb` by**, as a menu and a tip
    /// show it: [`Host::key_verb`]'s, read the other way.
    pub(crate) fn key_label(&self, def_id: i32, verb: &str) -> Option<String> {
        let scopes = self.window_keys(def_id);
        let label = |verb: &str| self.keys.label(verb, &scopes);
        match verb {
            PLAY if self.space_pauses(def_id) => None,
            PAUSE if self.space_pauses(def_id) => label(PAUSE).or_else(|| label(PLAY)),
            verb => label(verb),
        }
    }

    /// The key table as window `def_id` goes by it, for its key sheet.
    pub(crate) fn window_keymap(&self, def_id: i32) -> std::borrow::Cow<'_, super::keymap::Keymap> {
        use std::borrow::Cow;
        if !self.space_pauses(def_id) {
            return Cow::Borrowed(&self.keys);
        }
        let mut keys = self.keys.clone();
        keys.hand_over(PLAY, PAUSE);
        Cow::Owned(keys)
    }
}

/// The verb the space bar performs until its reader chooses.
const PLAY: &str = "play";
/// The one it performs once they choose a pause.
const PAUSE: &str = clausters_apps::transport::PAUSE;

/// What the preference `row` of `section`, shown in application `app`'s
/// window, is in `chosen`.
fn in_force(chosen: &Preferences, app: &str, section: &Section, row: &Row) -> Value {
    let word = if section.of.is_empty() {
        app
    } else {
        section.of
    };
    chosen.get(word, &row.key)
}

/// The dialog of `shown`, as a node of the tree.
fn node_of(shown: &Shown) -> Option<GuiNode> {
    serde_json::from_value(shown.dialog())
        .map_err(|e| diag::warn!("the preferences: {e}"))
        .ok()
}
