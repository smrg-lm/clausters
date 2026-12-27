//! The widget registry: a window/widget tree keyed by client-allocated ids.
//!
//! It reuses the audio server's node-tree shape verbatim -- integer ids the
//! client owns, a parent/children hierarchy, and **subtree freeing** (freeing a
//! widget frees its descendants, the way freeing a group frees its nodes). A
//! GuiDef is flattened into one record per widget on `/gui_def`; `/gui_set`
//! mutates a record's props, `/gui_free` removes a subtree, `/gui_query` reads
//! one back. It is bookkeeping only -- no geometry, no GPU: the renderers read
//! the tree it holds, and every one of them hangs off it.

use crate::host::diag;
use std::collections::HashMap;

use serde_json::{Map, Value};

use super::guidef::GuiNode;

/// One registered widget: its type, live properties, and place in the tree.
#[derive(Debug)]
pub struct Widget {
    pub kind: String,
    pub props: Map<String, Value>,
    pub parent: Option<i32>,
    pub children: Vec<i32>,
}

/// The flat map of widgets by id. Roots (def roots) have `parent == None`.
#[derive(Debug, Default)]
pub struct Registry {
    widgets: HashMap<i32, Widget>,
}

/// What a `/gui_def` ended up doing, for the host log.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DefineOutcome {
    /// Widgets actually inserted (the root plus accepted descendants).
    pub inserted: usize,
    /// Descendants dropped because their id was missing or already taken.
    pub skipped: usize,
    /// Whether a previous def under the same root id was replaced.
    pub replaced: bool,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Total widgets currently registered (across all defs).
    pub fn len(&self) -> usize {
        self.widgets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.widgets.is_empty()
    }

    pub fn contains(&self, id: i32) -> bool {
        self.widgets.contains_key(&id)
    }

    /// The type every registered widget was defined as, by id.
    ///
    /// Read **before** a def replaces them, and for one reason: reconciling has
    /// to know whether the widget an id named before is the same *kind* of
    /// widget it names now, and this is the only place the wire's own word for
    /// a widget's type is kept. The typed tree spells two different elements
    /// the same way.
    pub fn kinds(&self) -> HashMap<i32, String> {
        self.widgets
            .iter()
            .map(|(id, w)| (*id, w.kind.clone()))
            .collect()
    }

    /// Reads one widget back (for `/gui_query` -> `/gui_info`).
    pub fn get(&self, id: i32) -> Option<&Widget> {
        self.widgets.get(&id)
    }

    /// The def-root id of the subtree containing `id` (walking parents), or
    /// `None` if `id` is unknown. Used to find which window a `/gui_set` lands in.
    pub fn root_of(&self, id: i32) -> Option<i32> {
        let mut cur = id;
        loop {
            let widget = self.widgets.get(&cur)?;
            match widget.parent {
                Some(parent) => cur = parent,
                None => return Some(cur),
            }
        }
    }

    /// Installs a GuiDef rooted at `root_id`. If that id already names a def it
    /// is freed first (redefinition, like re-sending a `SynthDef`). Descendants
    /// without an id, or whose id is already taken, are skipped with a warning
    /// -- the tree is otherwise installed.
    ///
    /// **A redefined widget keeps its place.** A def of an id that is a child
    /// of another -- a widget inside an open window, redefined in place -- stays
    /// that child, at the same position among its siblings. It used to come back
    /// as a root of its own, which cut it and everything under it off from the
    /// window: a `/gui_free` of a dialog defined into a holder reached the
    /// registry and never the drawn tree, and a second def of the holder found
    /// no window to splice into.
    pub fn define(&mut self, root_id: i32, node: &GuiNode) -> DefineOutcome {
        let replaced = self.contains(root_id);
        let place = self.widgets.get(&root_id).and_then(|w| {
            let parent = w.parent?;
            let at = self
                .widgets
                .get(&parent)?
                .children
                .iter()
                .position(|&c| c == root_id)?;
            Some((parent, at))
        });
        if replaced {
            self.free(root_id);
        }
        let mut outcome = DefineOutcome {
            replaced,
            ..Default::default()
        };
        self.insert(root_id, place.map(|(parent, _)| parent), node, &mut outcome);
        if let Some((parent, at)) = place
            && self.widgets.contains_key(&root_id)
            && let Some(p) = self.widgets.get_mut(&parent)
        {
            let at = at.min(p.children.len());
            p.children.insert(at, root_id);
        }
        outcome
    }

    /// **`node` put in under widget `parent`**, the last of its children: a
    /// dialog the host opens over a window that is not its own.
    pub fn add(&mut self, parent: i32, id: i32, node: &GuiNode) -> bool {
        if !self.contains(parent) || self.contains(id) {
            return false;
        }
        self.insert(id, Some(parent), node, &mut DefineOutcome::default());
        if let Some(p) = self.widgets.get_mut(&parent) {
            p.children.push(id);
        }
        true
    }

    fn insert(
        &mut self,
        id: i32,
        parent: Option<i32>,
        node: &GuiNode,
        outcome: &mut DefineOutcome,
    ) {
        if self.widgets.contains_key(&id) {
            diag::warn!("gui_def: widget id {id} already in use, skipping (and its subtree)");
            outcome.skipped += 1;
            return;
        }
        let mut child_ids = Vec::with_capacity(node.children.len());
        // Insert this node first so children can link to it as their parent.
        self.widgets.insert(
            id,
            Widget {
                kind: node.kind.clone(),
                props: node.props.clone(),
                parent,
                children: Vec::new(),
            },
        );
        outcome.inserted += 1;
        for child in &node.children {
            match child.id {
                Some(child_id) => {
                    let before = self.widgets.len();
                    self.insert(child_id, Some(id), child, outcome);
                    // Only record the edge if the child was actually inserted.
                    if self.widgets.len() > before {
                        child_ids.push(child_id);
                    }
                }
                None => {
                    diag::warn!("gui_def: child of widget {id} has no id, skipping it");
                    outcome.skipped += 1;
                }
            }
        }
        // Re-borrow to attach the accepted children (the recursion held a
        // mutable borrow of the map, so we set this after it returns).
        if let Some(w) = self.widgets.get_mut(&id) {
            w.children = child_ids;
        }
    }

    /// Frees a widget and its whole subtree, returning the number of widgets
    /// removed (0 if `id` is unknown). Unlinks `id` from its parent's children.
    pub fn free(&mut self, id: i32) -> usize {
        if !self.widgets.contains_key(&id) {
            return 0;
        }
        // Detach from the parent so a freed non-root child leaves no dangling
        // edge behind.
        if let Some(parent) = self.widgets[&id].parent
            && let Some(p) = self.widgets.get_mut(&parent)
        {
            p.children.retain(|&c| c != id);
        }
        self.remove_subtree(id)
    }

    fn remove_subtree(&mut self, id: i32) -> usize {
        let Some(widget) = self.widgets.remove(&id) else {
            return 0;
        };
        let mut removed = 1;
        for child in widget.children {
            removed += self.remove_subtree(child);
        }
        removed
    }

    /// Updates a live widget's properties (the `/gui_set` payload). Returns
    /// false if `id` is unknown.
    pub fn set<I, K>(&mut self, id: i32, props: I) -> bool
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        let Some(widget) = self.widgets.get_mut(&id) else {
            return false;
        };
        for (k, v) in props {
            widget.props.insert(k.into(), v);
        }
        true
    }

    /// Puts prop `key` of widget `id` back at `was`, or takes it out where it
    /// had none.
    pub fn restore(&mut self, id: i32, key: &str, was: Option<Value>) {
        if let Some(widget) = self.widgets.get_mut(&id) {
            match was {
                Some(was) => widget.props.insert(key.to_string(), was),
                None => widget.props.remove(key),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A widget redefined in place keeps its parent and its position, so
    /// what is under it is still found under the window.
    #[test]
    fn a_redefined_child_keeps_its_place_in_the_window() {
        let mut reg = Registry::default();
        let node = |json: &str| -> GuiNode { serde_json::from_str(json).unwrap() };
        reg.define(
            1,
            &node(
                r#"{"type":"window","children":[{"id":2,"type":"label"},
                {"id":3,"type":"layout"},{"id":4,"type":"label"}]}"#,
            ),
        );
        reg.define(
            3,
            &node(r#"{"type":"layout","children":[{"id":5,"type":"button"}]}"#),
        );
        assert_eq!(
            reg.root_of(5),
            Some(1),
            "what the redefined holder holds is the window's"
        );
        assert_eq!(
            reg.get(1).unwrap().children,
            vec![2, 3, 4],
            "at the same place"
        );
        reg.define(3, &node(r#"{"type":"layout"}"#));
        assert_eq!(reg.root_of(3), Some(1), "and again");
        assert!(reg.get(5).is_none());
    }

    fn tree() -> GuiNode {
        let json = r#"{
            "type": "window", "title": "Filter",
            "children": [
                {"id": 10, "type": "knob",  "value": 800.0},
                {"id": 11, "type": "layout", "children": [
                    {"id": 20, "type": "slider", "value": 0.2}
                ]}
            ]
        }"#;
        GuiNode::parse(json.as_bytes()).unwrap()
    }

    #[test]
    fn define_flattens_the_tree_under_the_root_id() {
        let mut reg = Registry::new();
        let outcome = reg.define(1, &tree());
        assert_eq!(outcome.inserted, 4);
        assert_eq!(outcome.skipped, 0);
        assert!(!outcome.replaced);
        assert_eq!(reg.len(), 4);
        assert_eq!(reg.get(1).unwrap().kind, "window");
        assert_eq!(reg.get(1).unwrap().children, vec![10, 11]);
        assert_eq!(reg.get(20).unwrap().parent, Some(11));
    }

    #[test]
    fn free_removes_a_subtree_and_unlinks_the_parent() {
        let mut reg = Registry::new();
        reg.define(1, &tree());
        // Freeing the panel (11) takes its slider (20) with it.
        assert_eq!(reg.free(11), 2);
        assert!(!reg.contains(11));
        assert!(!reg.contains(20));
        assert_eq!(reg.get(1).unwrap().children, vec![10]);
        // Freeing the root takes the rest.
        assert_eq!(reg.free(1), 2);
        assert!(reg.is_empty());
    }

    #[test]
    fn redefining_a_root_replaces_the_old_def() {
        let mut reg = Registry::new();
        reg.define(1, &tree());
        let outcome = reg.define(1, &tree());
        assert!(outcome.replaced);
        assert_eq!(reg.len(), 4, "no leftover widgets from the first def");
    }

    #[test]
    fn duplicate_child_id_is_skipped() {
        let json = r#"{"type":"window","children":[
            {"id":10,"type":"knob"},
            {"id":10,"type":"slider"}
        ]}"#;
        let node = GuiNode::parse(json.as_bytes()).unwrap();
        let mut reg = Registry::new();
        let outcome = reg.define(1, &node);
        assert_eq!(outcome.inserted, 2); // root + first child
        assert_eq!(outcome.skipped, 1); // the duplicate
        assert_eq!(reg.get(10).unwrap().kind, "knob", "first wins");
        assert_eq!(reg.get(1).unwrap().children, vec![10]);
    }

    #[test]
    fn set_updates_props_only_for_known_ids() {
        let mut reg = Registry::new();
        reg.define(1, &tree());
        assert!(reg.set(10, [("value", Value::from(440.0))]));
        assert_eq!(reg.get(10).unwrap().props["value"], Value::from(440.0));
        assert!(!reg.set(999, [("value", Value::from(1.0))]));
    }
}
