//! The host's methods over what a window is left as
//! ([`crate::host::remember`], [`crate::host::widget::kept`]): what its
//! widgets keep, taken as it goes and laid over it the next time it is
//! defined.

use std::collections::HashSet;

use clausters_core::wire::osc::OscType;
use serde_json::{Map, Value};

use crate::host::widget::Widget;
use crate::host::widget::kept::With;
use crate::host::widget::reconcile::{Away, divided};
use crate::host::{Host, HostEffect};

impl Host {
    /// **What the widgets of window `id` keep now**, by the names they
    /// remember with `with`: each its state as the props a `/gui_set` takes.
    /// A view on a timeline keeps its group's horizontal window, which is
    /// where the window over it is held. A widget away from the tree (its
    /// panel closed) keeps what it was left as.
    pub(crate) fn kept_of(&self, id: i32, with: With) -> Map<String, Value> {
        let Some(tree) = self.window_def(id) else {
            return Map::new();
        };
        let mut out: Map<String, Value> = (self.away.get(&id).into_iter().flatten())
            .filter(|(_, (kept_with, _))| *kept_with == with)
            .map(|(name, (_, state))| (name.clone(), Value::Object(state.clone())))
            .collect();
        for widget in tree.descendants() {
            let Some(remember) = widget.remember.as_ref().filter(|r| r.with == with) else {
                continue;
            };
            let mut state = self.kept_by(widget);
            if let Some(wid) = widget.id
                && let Some((view, _)) = self.timeline_nav(wid)
            {
                state.insert("view_start".into(), Value::from(view.start));
                state.insert("view_len".into(), Value::from(view.len));
            }
            if !state.is_empty() {
                out.insert(remember.name.clone(), Value::Object(state));
            }
        }
        out
    }

    /// **Window `id` is going**: what its widgets keep with the application
    /// is kept under its `remember` key. A window that names none keeps
    /// nothing.
    pub fn remember_window(&mut self, id: i32) {
        let Some(key) = self.window_remember_key(id).map(str::to_string) else {
            return;
        };
        let widgets = self.kept_of(id, With::Application);
        self.remembered.keep_widgets(&key, widgets);
    }

    /// **Every window that names a key, taken as it is**: what the host
    /// keeps when it ends.
    pub fn remember_windows(&mut self) {
        let ids: Vec<i32> = self.window_defs.keys().copied().collect();
        for id in ids {
            self.remember_window(id);
        }
    }

    /// The names window `id` has had widgets under: the ones it holds that
    /// remember, and the ones `away`. None for one not defined yet.
    pub(crate) fn known_names(&self, id: i32, away: &Away) -> HashSet<String> {
        (self.window_def(id).into_iter())
            .flat_map(Widget::descendants)
            .filter_map(|widget| Some(widget.remember.as_ref()?.name.clone()))
            .chain(away.keys().cloned())
            .collect()
    }

    /// **A widget window `id` holds for the first time finds itself as it was
    /// left**: what was kept under the window's key is set on the widgets that
    /// remember those names with the application, and what its document kept
    /// on the ones that do with it, as a `/gui_set` sets them. `known` are the
    /// names it had before, whose state is the one they have now.
    pub(crate) fn restore_window(
        &mut self,
        id: i32,
        known: &HashSet<String>,
        effects: &mut Vec<HostEffect>,
    ) {
        let new = self.window_def(id).is_some_and(|tree| {
            (tree.descendants())
                .filter_map(|widget| widget.remember.as_ref())
                .any(|remember| !known.contains(&remember.name))
        });
        if !new {
            return;
        }
        let kept = match self.window_remember_key(id).map(str::to_string) {
            Some(key) => self.remembered.widgets(&key),
            None => Map::new(),
        };
        let handed = self.handed_kept.get(&id).cloned().unwrap_or_default();
        let Some(tree) = self.window_def(id) else {
            return;
        };
        let sets: Vec<(i32, Vec<(String, Value)>)> = tree
            .descendants()
            .filter_map(|widget| {
                let remember = widget.remember.as_ref()?;
                if known.contains(&remember.name) {
                    return None;
                }
                let from = match remember.with {
                    With::Application => &kept,
                    With::Document => &handed,
                };
                let Value::Object(state) = from.get(&remember.name)? else {
                    return None;
                };
                Some((widget.id?, laid(widget, state)))
            })
            .collect();
        for (widget, props) in sets {
            let moved = divided(&props.iter().cloned().collect());
            self.set_props(widget, props, effects);
            if moved
                && let Some(tree) = self.window_defs.get_mut(&id)
                && let Some(held) = tree.find_mut(widget)
            {
                held.place.split_moved = true;
            }
        }
    }

    /// **What window `window` keeps with the document, when it moved since
    /// its owner was last told**: the `"kept"` event's arguments, the state
    /// by the names of its widgets as JSON. Asked before the window tells its
    /// owner a verb of its own (a save, a close), so the owner has what to
    /// keep with the document when it writes it; `None` while nothing moved,
    /// and for a window none of whose widgets keeps with the document.
    pub(crate) fn kept_to_tell(&mut self, window: i32) -> Option<Vec<OscType>> {
        let state = self.kept_of(window, With::Document);
        let told = self.told_kept.get(&window);
        if told.is_none_or(|told| told == &state) {
            return None;
        }
        let text = Value::Object(state.clone()).to_string();
        self.told_kept.insert(window, state);
        // an application's document with no room for it in its file has it
        // kept by the project, written with the next save of the entry
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if self.owns_audio(window) {
            self.note_project_windows(false);
        }
        Some(vec![OscType::String(KEPT.into()), OscType::String(text)])
    }

    /// **What window `window` keeps with the document as it was defined** is
    /// what its owner has: only a move from it is told. A redefinition keeps
    /// what was told.
    pub(crate) fn kept_from(&mut self, window: i32) {
        if !self.told_kept.contains_key(&window) {
            let state = self.kept_of(window, With::Document);
            self.told_kept.insert(window, state);
        }
    }

    /// **Window `window` is handed what its document kept** (its `kept`
    /// prop, `{name: state}`): each state set on the widget that remembers
    /// that name with the document, as a `/gui_set` sets it, once for each
    /// state handed. What it was handed is what its owner holds, so it is
    /// not told back.
    pub(crate) fn lay_kept(&mut self, window: i32, kept: &Value, effects: &mut Vec<HostEffect>) {
        let kept = match kept {
            Value::String(text) => serde_json::from_str::<Value>(text).unwrap_or(Value::Null),
            other => other.clone(),
        };
        let Value::Object(kept) = kept else {
            return;
        };
        // **what was handed already is not laid again**: an owner hands the
        // same state with every tree it draws until it opens another document,
        // and laying it again would undo what a hand did since
        if self.handed_kept.get(&window) == Some(&kept) {
            return;
        }
        self.handed_kept.insert(window, kept.clone());
        let Some(tree) = self.window_def(window) else {
            return;
        };
        let sets: Vec<(i32, Vec<(String, Value)>)> = tree
            .descendants()
            .filter_map(|widget| {
                let remember = widget.remember.as_ref()?;
                if remember.with != With::Document {
                    return None;
                }
                let Value::Object(state) = kept.get(&remember.name)? else {
                    return None;
                };
                Some((widget.id?, laid(widget, state)))
            })
            .collect();
        for (widget, props) in sets {
            self.set_props(widget, props, effects);
        }
        self.told_kept.insert(window, kept);
    }
}

/// What of `state`, kept by `widget`'s name, is set on it, as props.
fn laid(widget: &Widget, state: &Map<String, Value>) -> Vec<(String, Value)> {
    widget
        .takes_kept(state)
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// The verb a window tells its owner what it keeps with the document by.
pub const KEPT: &str = "kept";
