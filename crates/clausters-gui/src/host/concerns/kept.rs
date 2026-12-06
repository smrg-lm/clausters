//! The host's methods over what a window is left as
//! ([`crate::host::remember`], [`crate::host::widget::kept`]): what its
//! widgets keep, taken as it goes and laid over it the next time it is
//! defined.

use serde_json::{Map, Value};

use crate::host::widget::kept::With;
use crate::host::{Host, HostEffect};

impl Host {
    /// **What the widgets of window `id` keep now**, by the names they
    /// remember with `with`: each its state as the props a `/gui_set` takes.
    /// A view on a timeline keeps its group's horizontal window, which is
    /// where the window over it is held.
    pub(crate) fn kept_of(&self, id: i32, with: With) -> Map<String, Value> {
        let Some(tree) = self.window_def(id) else {
            return Map::new();
        };
        let mut out = Map::new();
        for widget in tree.descendants() {
            let Some(remember) = widget.remember.as_ref().filter(|r| r.with == with) else {
                continue;
            };
            let mut state = widget.kept();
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

    /// **Window `id`, defined the first time, finds its widgets as they were
    /// left**: what was kept under its key is set on the widgets that
    /// remember those names with the application, as a `/gui_set` sets them.
    pub(crate) fn restore_window(&mut self, id: i32, effects: &mut Vec<HostEffect>) {
        let Some(key) = self.window_remember_key(id).map(str::to_string) else {
            return;
        };
        self.remembered.read_in();
        let kept = self.remembered.widgets(&key);
        if kept.is_empty() {
            return;
        }
        let Some(tree) = self.window_def(id) else {
            return;
        };
        let sets: Vec<(i32, Vec<(String, Value)>)> = tree
            .descendants()
            .filter_map(|widget| {
                let remember = widget.remember.as_ref()?;
                if remember.with != With::Application {
                    return None;
                }
                let Value::Object(state) = kept.get(&remember.name)? else {
                    return None;
                };
                Some((widget.id?, state.clone().into_iter().collect()))
            })
            .collect();
        for (widget, props) in sets {
            self.set_props(widget, props, effects);
        }
    }
}
