//! The host's methods over a panel's history ([`crate::host::panel`]): a
//! window defined, a value seen, a node ended.

use crate::host::panel::*;
use crate::host::widget::WidgetKind;
use crate::host::{Host, status};
use clausters_core::wire::osc::OscType;
use clausters_document::history::{Entry, Step};
use serde_json::Value;
use std::collections::HashMap;

impl Host {
    /// Whether window `id` asked for an undo order of its own (its `history`
    /// prop).
    pub fn window_history(&self, id: i32) -> bool {
        matches!(
            self.window_def(id).map(|w| &w.kind),
            Some(WidgetKind::Window { history: true, .. })
        )
    }

    /// **Window `root` was defined, or a subtree of it**: an order is opened
    /// for it when it asks for one and kept across a redefinition, and what
    /// its controls show is read again; a window that does not ask has none.
    pub(crate) fn panel_defined(&mut self, root: i32) {
        if !self.window_history(root) {
            self.panels.remove(&root);
            return;
        }
        let shown: HashMap<i32, OscType> = self
            .window_def(root)
            .map(|tree| {
                tree.descendants()
                    .filter_map(|w| Some((w.id?, w.kind.event_value()?)))
                    .collect()
            })
            .unwrap_or_default();
        let panel = self.panels.entry(root).or_default();
        panel.shown = shown;
        panel.open = None;
    }

    /// **Widget `id` was set from outside** (a `/gui_set`, a read-back): what
    /// it shows is the baseline its next gesture starts from, and nothing is
    /// recorded.
    pub(crate) fn panel_saw(&mut self, id: i32) {
        let Some(root) = self.registry.root_of(id) else {
            return;
        };
        if !self.panels.contains_key(&root) {
            return;
        }
        let value = self
            .window_def(root)
            .and_then(|tree| tree.find(id))
            .and_then(|w| w.kind.event_value());
        if let (Some(panel), Some(value)) = (self.panels.get_mut(&root), value) {
            panel.shown.insert(id, value);
        }
    }

    /// Windows that are gone take their orders with them.
    pub(crate) fn panels_forget_gone(&mut self) {
        let windows = &self.window_defs;
        self.panels.retain(|id, _| windows.contains_key(id));
    }

    /// **Node `node` ended**: every entry that writes one of its controls is
    /// walked past from now on, in every window.
    pub(crate) fn panels_node_ended(&mut self, node: i32) {
        for panel in self.panels.values_mut() {
            let lost: Vec<String> = panel
                .targets
                .iter()
                .filter(|(_, t)| t.node == Some(node))
                .map(|(key, _)| key.clone())
                .collect();
            for key in lost {
                panel.lose(&key);
            }
        }
    }

    /// The target widget `id` writes: its key, and the node it names.
    fn panel_target(&self, id: i32) -> (String, Option<i32>) {
        // controls that show one parameter are one target
        let id = self.value_id(id);
        match self.bindings.get(&id) {
            Some(binding) => {
                let (addr, prefix) = (&binding.addr, &binding.prefix);
                let node = match prefix.first() {
                    Some(OscType::Int(node)) if addr.starts_with("/node_") => Some(*node),
                    _ => None,
                };
                (format!("server {addr} {prefix:?}"), node)
            }
            None => (format!("widget {id}"), None),
        }
    }

    /// The widgets of window `root` that write target `key`, in widget order.
    fn panel_writers(&self, root: i32, key: &str) -> Vec<i32> {
        let Some(tree) = self.window_def(root) else {
            return Vec::new();
        };
        let mut ids: Vec<i32> = tree
            .descendants()
            .filter_map(|w| w.id)
            .filter(|id| self.panel_target(*id).0 == key)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// **A hand's change of widget `id` in window `def_id`**: recorded in the
    /// window's order when it has one, merged into the open run when it is
    /// the same target's.
    pub(crate) fn panel_record(&mut self, def_id: i32, id: i32, value: &OscType) {
        if !self.panels.contains_key(&def_id) {
            return;
        }
        let Some(record) = self.registry.get(id) else {
            return;
        };
        // A command is never an entry: a button's gate opens and closes
        // within its gesture.
        if record.kind == "button" {
            return;
        }
        let label = ["label", "title", "name"]
            .iter()
            .find_map(|key| record.props.get(*key).and_then(Value::as_str))
            .unwrap_or(record.kind.as_str())
            .to_string();
        let (key, node) = self.panel_target(id);
        let Some(panel) = self.panels.get_mut(&def_id) else {
            return;
        };
        let Some(before) = panel.shown.insert(id, value.clone()) else {
            // Nothing known to go back to: what it shows now is the baseline.
            return;
        };
        let continuing = panel.open.as_deref() == Some(key.as_str());
        if !continuing && same(&before, value) {
            return;
        }
        let structure = panel.structure(&key, node);
        let mut entry = Entry::new(
            format!("set {label}"),
            structure,
            Step::Edit(encode(value)),
            encode(&before),
        )
        .keyed(key.clone());
        if continuing {
            entry = entry.continuing();
        }
        panel.history.record(entry);
        panel.open = Some(key);
    }

    /// **The run in window `def_id` closes**: what the next change delivers
    /// is an entry of its own. At a walk and as the focus leaves a widget;
    /// a press and a release close it through [`Host::panel_gesture_over`].
    pub(crate) fn panel_close(&mut self, def_id: i32) {
        if let Some(panel) = self.panels.get_mut(&def_id) {
            panel.open = None;
        }
    }

    /// **A press on widget `id`, or its release**: a gesture of its own, so
    /// the open run closes -- but for the field the keys are typing in,
    /// where a press moves the caret and its run lasts from focus to blur.
    pub(crate) fn panel_gesture_over(&mut self, def_id: i32, id: i32) {
        let typing_here = self.focused() == Some((def_id, id))
            && self
                .widget_kind(def_id, id)
                .is_some_and(|kind| kind.takes_text());
        if !typing_here {
            self.panel_close(def_id);
        }
    }

    /// **Walks window `def_id`'s order one step**, back for an undo: what to
    /// write, or `None` when the window has no order of its own (the verb is
    /// then its owner's, as it always was). An order with nothing to walk
    /// answers no writes, and says so on the status line.
    pub(crate) fn panel_walk(&mut self, def_id: i32, undo: bool) -> Option<Vec<Write>> {
        let keys: Vec<String> = self.panels.get(&def_id)?.targets.keys().cloned().collect();
        // A target nothing in the window writes any more is lost first, so the
        // walk passes over it rather than stopping on a value it cannot write.
        let writers: HashMap<String, Vec<i32>> = keys
            .into_iter()
            .map(|key| {
                let ids = self.panel_writers(def_id, &key);
                (key, ids)
            })
            .collect();
        let panel = self.panels.get_mut(&def_id)?;
        for (key, ids) in &writers {
            if ids.is_empty() {
                panel.lose(key);
            }
        }
        panel.open = None;
        let (label, legs) = if undo {
            match panel.history.undo() {
                Some(undone) => (undone.label, undone.legs),
                None => (String::new(), Vec::new()),
            }
        } else {
            match panel.history.redo() {
                Some(redone) => (redone.label, redone.edits),
                None => (String::new(), Vec::new()),
            }
        };
        let verb = if undo { "undo" } else { "redo" };
        let mut writes = Vec::new();
        for (structure, stored) in legs {
            let Some(key) = panel
                .targets
                .iter()
                .find(|(_, t)| t.structure == structure)
                .map(|(key, _)| key.clone())
            else {
                continue;
            };
            let (Some(ids), Some(value)) = (writers.get(&key), decode(&stored)) else {
                continue;
            };
            for id in ids {
                panel.shown.insert(*id, value.clone());
            }
            writes.push(Write {
                writers: ids.clone(),
                value,
            });
        }
        let line = if writes.is_empty() {
            status::Line::of_reason(None, &format!("{verb}: nothing to {verb}"))
        } else {
            status::Line {
                kind: status::Kind::Did,
                widget: None,
                verb: verb.into(),
                text: format!("{verb} {label}"),
            }
        };
        self.say(def_id, line);
        Some(writes)
    }
}
