//! Editing orders and object membership, independent of an editor vocabulary.

use std::collections::{BTreeSet, HashMap};

use clausters_document::SourceId;
use clausters_document::history::{Direction, Entry, History, StructureId, Undone, Walked};

/// An undo order within an application service. Zero is the shared context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ScopeId(pub u64);

/// The order of a window that holds nothing: always empty, and nobody's.
const NOTHING: ScopeId = ScopeId(u64::MAX);

/// An object observed by a member. Its number is independent of server ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Object {
    /// The member observing it.
    pub member: u32,
    /// The member's stable object number.
    pub id: i64,
}

#[derive(Debug, Default)]
struct Order {
    history: History,
    keys: HashMap<String, StructureId>,
}

#[derive(Clone, Copy, Debug)]
struct Binding {
    scope: ScopeId,
    structure: StructureId,
}

/// Named shared orders and independent object orders over the existing engine.
///
/// Selecting an order changes neither another order's cursor nor its storage.
/// Source retention is read across all orders, including inactive ones.
#[derive(Debug)]
pub struct Histories {
    selected: ScopeId,
    next: u64,
    orders: HashMap<ScopeId, Order>,
    objects: HashMap<Object, Binding>,
    released: BTreeSet<SourceId>,
    /// What is read and walked while [`NOTHING`] is selected.
    nothing: History,
}

impl Default for Histories {
    fn default() -> Self {
        Self::new()
    }
}

impl Histories {
    /// A service whose selected order is the shared context.
    pub fn new() -> Self {
        Self {
            orders: [(ScopeId(0), Order::default())].into(),
            selected: ScopeId(0),
            next: 0,
            objects: HashMap::new(),
            released: BTreeSet::new(),
            nothing: History::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn orders_len(&self) -> usize {
        self.orders.len()
    }

    /// Read the explicitly selected order. This never routes a recorded entry.
    pub fn selected_history(&self) -> &History {
        self.orders
            .get(&self.selected)
            .map_or(&self.nothing, |order| &order.history)
    }

    /// Mutate the explicitly selected order, for a history walk or external applier.
    pub fn selected_history_mut(&mut self) -> &mut History {
        self.orders
            .get_mut(&self.selected)
            .map_or(&mut self.nothing, |order| &mut order.history)
    }

    /// Record in the order bound to the entry's structures, regardless of focus.
    /// An entry spanning independent orders is refused atomically.
    pub fn record(&mut self, entry: Entry) -> bool {
        let structures = entry.structures();
        let mut scopes = structures
            .iter()
            .filter_map(|structure| {
                self.objects
                    .values()
                    .find(|binding| binding.structure == *structure)
                    .map(|binding| binding.scope)
            })
            .collect::<Vec<_>>();
        if scopes.len() != structures.len() {
            return false;
        }
        scopes.sort_by_key(|scope| scope.0);
        scopes.dedup();
        if scopes.len() != 1 {
            return false;
        }
        self.orders
            .get_mut(&scopes[0])
            .is_some_and(|order| order.history.record(entry))
    }

    /// Whether the selected order can undo.
    pub fn can_undo(&self) -> bool {
        self.selected_history().can_undo()
    }
    /// Whether the selected order can redo.
    pub fn can_redo(&self) -> bool {
        self.selected_history().can_redo()
    }
    /// Label in the selected order.
    pub fn undo_label(&self) -> Option<String> {
        self.selected_history().undo_label()
    }
    /// Label in the selected order.
    pub fn redo_label(&self) -> Option<String> {
        self.selected_history().redo_label()
    }
    /// Preview a selected walk without consuming its cursor.
    pub fn peek_walk(&self, direction: Direction) -> Option<Walked> {
        self.selected_history().peek_walk(direction)
    }
    /// Commit a selected walk.
    pub fn walk(&mut self, direction: Direction) -> Option<Walked> {
        self.selected_history_mut().walk(direction)
    }
    /// Walk a selected cursor.
    pub fn step(&mut self, direction: Direction) -> bool {
        self.selected_history_mut().step(direction)
    }
    /// Undo the selected order.
    pub fn undo(&mut self) -> Option<Undone> {
        self.selected_history_mut().undo()
    }
    /// Clear the selected order.
    pub fn clear(&mut self) {
        self.selected_history_mut().clear();
    }

    /// The selected order.
    pub fn selected(&self) -> ScopeId {
        self.selected
    }

    /// Select an existing order, or the shared context when it was removed.
    pub fn select(&mut self, scope: ScopeId) {
        self.selected = if self.orders.contains_key(&scope) {
            scope
        } else {
            ScopeId(0)
        };
    }

    /// **Select no order**, for a window that holds nothing: there is nothing
    /// to walk, whatever order another window left selected.
    pub fn select_nothing(&mut self) {
        self.selected = NOTHING;
    }

    /// Join the context under a key; a second observer shares its structure.
    pub fn join(&mut self, object: Object, key: &str, domain: &str) -> StructureId {
        self.join_scope(object, ScopeId(0), key, domain)
    }

    /// Join the order `anchor` is bound to, under a key of that order: a view
    /// opened from inside another editor shares its history and no other.
    /// Keys are per order, so the same key in two orders names two
    /// structures. An unbound anchor joins the shared context.
    pub fn join_with(
        &mut self,
        object: Object,
        anchor: Object,
        key: &str,
        domain: &str,
    ) -> StructureId {
        let scope = self
            .objects
            .get(&anchor)
            .map_or(ScopeId(0), |binding| binding.scope);
        self.join_scope(object, scope, key, domain)
    }

    fn join_scope(
        &mut self,
        object: Object,
        scope: ScopeId,
        key: &str,
        domain: &str,
    ) -> StructureId {
        if let Some(binding) = self.objects.get(&object) {
            return binding.structure;
        }
        let order = self.orders.entry(scope).or_default();
        let structure = *order
            .keys
            .entry(key.into())
            .or_insert_with(|| order.history.register(domain));
        self.objects.insert(object, Binding { scope, structure });
        structure
    }

    /// Select an object's order, creating an independent one if it is new.
    pub fn focus(&mut self, object: Object, domain: &str) -> StructureId {
        let binding = *self.objects.entry(object).or_insert_with(|| {
            self.next += 1;
            let scope = ScopeId(self.next);
            let mut order = Order::default();
            let structure = order.history.register(domain);
            self.orders.insert(scope, order);
            Binding { scope, structure }
        });
        self.selected = binding.scope;
        binding.structure
    }

    /// An order of the object's own, as `focus` makes, with its structure under
    /// `key`, so a view opened beside it (`join_with`) is the same structure.
    pub fn own(&mut self, object: Object, key: &str, domain: &str) -> StructureId {
        let structure = self.focus(object, domain);
        if let Some(order) = self
            .objects
            .get(&object)
            .and_then(|binding| self.orders.get_mut(&binding.scope))
        {
            order.keys.insert(key.into(), structure);
        }
        structure
    }

    /// **The file of `object` was written**, with the state its order stands at
    /// when `current` ([`History::mark_saved_of`]).
    pub fn mark_saved(&mut self, object: Object, current: bool) {
        if let Some(binding) = self.objects.get(&object)
            && let Some(order) = self.orders.get_mut(&binding.scope)
        {
            order.history.mark_saved_of(binding.structure, current);
        }
    }

    /// Forget an observer; the last observer removes its structure and order.
    pub fn close(&mut self, object: Object) {
        let Some(binding) = self.objects.remove(&object) else {
            return;
        };
        if self
            .objects
            .values()
            .any(|b| b.structure == binding.structure)
        {
            return;
        }
        let order = self.orders.get_mut(&binding.scope).expect("bound order");
        order.history.forget(binding.structure);
        order.keys.retain(|_, id| *id != binding.structure);
        self.released.extend(order.history.released_sources());
        // an order outlives the structure while another observer is in it
        let observed = self.objects.values().any(|b| b.scope == binding.scope);
        if binding.scope != ScopeId(0) && !observed {
            self.released.extend(order.history.held_sources());
            self.orders.remove(&binding.scope);
            if self.selected == binding.scope {
                self.selected = ScopeId(0);
            }
        }
    }

    /// **Close the order `object` is in, with every view in it**: a multitrack
    /// let go of takes the rolls opened from it along. In the shared context
    /// only `object` leaves, since the others there are their own.
    pub fn close_order(&mut self, object: Object) {
        let Some(scope) = self.objects.get(&object).map(|binding| binding.scope) else {
            return;
        };
        if scope == ScopeId(0) {
            return self.close(object);
        }
        let bound: Vec<Object> = self
            .objects
            .iter()
            .filter(|(_, binding)| binding.scope == scope)
            .map(|(object, _)| *object)
            .collect();
        for object in bound {
            self.close(object);
        }
    }

    /// A structure registered under a shared-context key.
    pub fn named(&self, key: &str) -> Option<StructureId> {
        self.orders.get(&ScopeId(0))?.keys.get(key).copied()
    }

    /// Every source retained by any order, deduplicated.
    pub fn held_sources(&self) -> Vec<SourceId> {
        self.orders
            .values()
            .flat_map(|o| o.history.held_sources())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// All structures observed by a member, including inactive objects.
    pub fn structures_for(&self, member: u32) -> Vec<StructureId> {
        self.objects
            .iter()
            .filter(|(object, _)| object.member == member)
            .map(|(_, binding)| binding.structure)
            .collect()
    }

    /// Apply an endpoint-aware byte budget independently to each order.
    pub fn trim_orders(&mut self, bytes: u64, held_bytes: &dyn Fn(&History) -> u64) {
        for order in self.orders.values_mut() {
            order.history.trim_to_bytes_with(bytes, held_bytes);
        }
    }

    /// Resolve a recorded object's structure without changing the selected order.
    pub fn structure_of(&self, object: Object) -> Option<StructureId> {
        self.objects.get(&object).map(|binding| binding.structure)
    }

    /// The object a member observes for a recorded structure, even out of focus.
    pub fn object_for(&self, member: u32, structure: StructureId) -> Option<Object> {
        self.objects.iter().find_map(|(object, binding)| {
            (object.member == member && binding.structure == structure).then_some(*object)
        })
    }

    /// Sources retained by all objects observed by one member, across orders.
    pub fn sources_for(&self, member: u32) -> Vec<SourceId> {
        self.objects
            .iter()
            .filter(|(object, _)| object.member == member)
            .flat_map(|(_, binding)| {
                self.orders[&binding.scope]
                    .history
                    .held_sources_for(binding.structure)
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Releases across orders; sources still held elsewhere remain pending.
    pub fn released_sources(&mut self) -> Vec<SourceId> {
        for order in self.orders.values_mut() {
            self.released.extend(order.history.released_sources());
        }
        let held: BTreeSet<_> = self.held_sources().into_iter().collect();
        let ready: Vec<_> = self.released.difference(&held).copied().collect();
        for source in &ready {
            self.released.remove(source);
        }
        ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::history::{Entry, Step};
    use serde_json::json;

    fn record(histories: &mut Histories, structure: StructureId, label: &str, source: u64) {
        histories.record(
            Entry::new(
                label,
                structure,
                Step::Edit(clausters_document::Opaque(json!({"value": 1}))),
                clausters_document::Opaque(json!({"value": 0})),
            )
            .holding(vec![SourceId(source)], vec![SourceId(source)]),
        );
    }

    #[test]
    fn domains_share_an_order_by_membership_and_extra_objects_are_independent() {
        let mut histories = Histories::default();
        let a = Object { member: 0, id: 1 };
        let b = Object { member: 1, id: 0 };
        let a_structure = histories.join(a, "a", "samples");
        let b_structure = histories.join(b, "b", "points");
        record(&mut histories, a_structure, "a", 7);
        record(&mut histories, b_structure, "b", 8);
        let extra = Object { member: 0, id: 2 };
        let structure = histories.focus(extra, "samples");
        record(&mut histories, structure, "extra", 9);
        assert_eq!(histories.undo_label().as_deref(), Some("extra"));
        histories.focus(a, "samples");
        assert_eq!(histories.undo_label().as_deref(), Some("b"));
        histories.undo();
        assert_eq!(histories.undo_label().as_deref(), Some("a"));
        histories.focus(extra, "samples");
        assert_eq!(histories.undo_label().as_deref(), Some("extra"));
        assert_eq!(
            histories.held_sources(),
            [SourceId(7), SourceId(8), SourceId(9)]
        );
        assert_eq!(histories.sources_for(0), [SourceId(7), SourceId(9)]);
    }

    #[test]
    fn recording_a_shared_structure_ignores_the_focused_independent_order() {
        let mut histories = Histories::new();
        let joined = Object { member: 0, id: 1 };
        let shared = histories.join(joined, "shared", "samples");
        let extra = Object { member: 0, id: 2 };
        let independent = histories.focus(extra, "samples");
        record(&mut histories, independent, "extra", 8);
        record(&mut histories, shared, "shared edit", 7);
        assert_eq!(histories.undo_label().as_deref(), Some("extra"));
        histories.focus(joined, "samples");
        assert_eq!(histories.undo_label().as_deref(), Some("shared edit"));
    }

    #[test]
    fn closing_the_last_observer_releases_inactive_history_without_reusing_identity() {
        let mut histories = Histories::new();
        let a = Object { member: 0, id: 1 };
        let b = Object { member: 1, id: 1 };
        let structure = histories.join(a, "same", "samples");
        assert_eq!(histories.join(b, "same", "samples"), structure);
        record(&mut histories, structure, "shared", 7);
        histories.close(a);
        assert!(histories.can_undo());
        let extra = Object { member: 1, id: 2 };
        let independent = histories.focus(extra, "samples");
        record(&mut histories, independent, "independent", 8);
        histories.focus(b, "samples");
        histories.close(extra);
        assert_eq!(histories.released_sources(), [SourceId(8)]);
        histories.close(b);
        histories.clear();
        assert_eq!(histories.released_sources(), [SourceId(7)]);
        assert_ne!(histories.join(a, "same", "samples"), structure);
    }

    #[test]
    fn a_view_joins_its_anchors_order_and_the_same_key_elsewhere_is_another_structure() {
        let mut histories = Histories::new();
        let first = Object { member: 0, id: 1 };
        let second = Object { member: 1, id: 1 };
        let first_structure = histories.focus(first, "multitrack");
        histories.focus(second, "multitrack");
        let view = Object { member: 2, id: 0 };
        let other_view = Object { member: 3, id: 0 };
        let view_structure = histories.join_with(view, first, "sequence:1", "notes");
        let other_structure = histories.join_with(other_view, second, "sequence:1", "notes");
        assert_ne!(view_structure, other_structure);
        record(&mut histories, first_structure, "box", 7);
        record(&mut histories, view_structure, "note", 8);
        histories.focus(view, "notes");
        assert_eq!(histories.undo_label().as_deref(), Some("note"));
        histories.focus(second, "multitrack");
        assert!(!histories.can_undo(), "the other editor's order is its own");
        histories.focus(first, "multitrack");
        assert_eq!(histories.undo_label().as_deref(), Some("note"));
        // the editor closing first leaves its view's order in place
        histories.close(first);
        histories.focus(view, "notes");
        assert_eq!(histories.undo_label().as_deref(), Some("note"));
        assert_eq!(histories.sources_for(2), [SourceId(8)]);
    }
}
