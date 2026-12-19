//! The host's methods over its controls' parameters
//! ([`crate::host::parameters`]): a tree defined, a hand on a control, an
//! edit answered; and who answers which window.

use crate::host::ack::Owner;
use crate::host::parameters::{Key, Parameters};
use crate::host::protocol::ClientId;
use crate::host::widget::element::Wrote;
use crate::host::widget::{Widget, WidgetKind};
use crate::host::{Host, HostEffect};
use clausters_editing::parameter::Waiting;
use serde_json::{Map, Value};

impl Host {
    /// **Who answers the edits of window `def`**: the applications, for a
    /// window one holds, or the client that defined it.
    pub(crate) fn owner_of(&self, def: i32) -> Owner {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if self.owns_audio(def) {
            return Owner::Apps;
        }
        Owner::Client(self.definers.get(&def).copied().unwrap_or(ClientId::own()))
    }

    /// **Stamps an edit** of widget `widget` of window `def`, in flight until
    /// the window's owner answers it ([`crate::host::ack`]).
    pub(crate) fn stamp(&self, def: i32, widget: i32) -> i32 {
        let owner = self.owner_of(def);
        self.outbox.borrow_mut().stamp(owner, def, widget)
    }

    /// The version of the document widget `widget` draws: its owner's.
    pub(crate) fn version_of(&self, widget: i32) -> i64 {
        let root = self.registry.root_of(widget).unwrap_or(widget);
        self.outbox.borrow().version(self.owner_of(root))
    }

    /// **Whether a report of widget `id` is answered**: its window says so
    /// (the `answers` prop of its root), and no binding takes the value past
    /// the owner.
    pub(crate) fn answers(&self, id: i32) -> bool {
        !self.is_bound(id)
            && self
                .registry
                .root_of(id)
                .and_then(|root| self.window_def(root))
                .is_some_and(|tree| matches!(tree.kind, WidgetKind::Window { answers: true, .. }))
    }

    /// **The tree of window `root`, or widget `within` of it, was defined**:
    /// its controls' parameters are stated at what it says. A whole window
    /// forgets what it had in flight.
    pub(crate) fn parameters_defined(&mut self, root: i32, within: i32) {
        let anew = root == within;
        let answers: Vec<i32> = self
            .window_def(root)
            .and_then(|tree| tree.find(within))
            .map(|tree| tree.descendants().filter_map(|w| w.id).collect())
            .unwrap_or_default();
        let answers: std::collections::HashMap<i32, bool> = answers
            .into_iter()
            .map(|id| (id, self.answers(id)))
            .collect();
        let parameters = &mut self.parameters;
        let Some(tree) = self
            .window_defs
            .get_mut(&root)
            .and_then(|tree| tree.find_mut(within))
        else {
            return;
        };
        tree.walk_mut(&mut |widget| {
            if let (Some(id), WidgetKind::Custom(el)) = (widget.id, &mut widget.kind) {
                let answers = answers.get(&id).copied().unwrap_or(false);
                parameters.defined(id, &mut **el, answers, anew);
            }
        });
    }

    /// Window `def`'s tree and the parameters its tick reads.
    pub(crate) fn tree_ticked(&mut self, def: i32) -> Option<(&mut Widget, &mut Parameters)> {
        Some((self.window_defs.get_mut(&def)?, &mut self.parameters))
    }

    /// **A hand wrote on widget `id`**: on the part it says, or on its one
    /// value. Answers which parameter the report is of.
    pub(crate) fn hand_wrote(
        &mut self,
        def: i32,
        id: i32,
        wrote: Option<Wrote>,
    ) -> Option<Waiting<Key>> {
        let answers = self.answers(id);
        let el = self.window_defs.get(&def)?.find(id)?.kind.as_element()?;
        let of = self.parameters.wrote(id, el, wrote, answers);
        // **A bound field is a gesture from its first character to its
        // commit, or to the focus leaving it**: what the server makes of a
        // text half typed is not written over the rest.
        if of.is_some()
            && self.bindings.contains_key(&id)
            && self.focused == Some((def, id))
            && el.takes_text()
        {
            self.parameters.type_in(id);
        }
        of
    }

    /// **The hand's report went out**, under `stamp`, or to the server with
    /// none.
    pub(crate) fn hand_sent(&mut self, of: Option<Waiting<Key>>, stamp: Option<i32>) {
        let Some(of) = of else {
            return;
        };
        if let Waiting::State(key) | Waiting::Act(Some(key)) = &of {
            self.parameters.sent(key, stamp);
        }
        if let Some(stamp) = stamp {
            self.outbox.borrow_mut().note(stamp, of);
        }
    }

    /// **A hand let go of widget `id`**, or the keys of the field they were
    /// typing in.
    pub(crate) fn hand_off(&mut self, id: i32) {
        let el = self
            .registry
            .root_of(id)
            .and_then(|root| self.window_defs.get_mut(&root))
            .and_then(|tree| tree.find_mut(id))
            .and_then(|w| w.kind.as_element_mut());
        self.parameters.let_go(id, el);
    }

    /// **The text of a bound field is committed**, or the focus leaves it.
    pub(crate) fn typing_over(&mut self) {
        if let Some(id) = self.parameters.typing() {
            self.hand_off(id);
        }
    }

    /// **`owner` answered its edits up to `acked`**: the hand's value of each
    /// control is let go of where nothing newer is out, and what its owner
    /// has shows.
    pub(crate) fn parameters_answered(
        &mut self,
        widgets: &[(i32, i32)],
        stamp: i32,
        effects: &mut Vec<HostEffect>,
    ) {
        for &(def, id) in widgets {
            let Some(el) = self
                .window_defs
                .get_mut(&def)
                .and_then(|tree| tree.find_mut(id))
                .and_then(|w| w.kind.as_element_mut())
            else {
                continue;
            };
            if self.parameters.answered(id, el, stamp) {
                self.damage_widget(def, id);
                self.panel_saw(id);
                effects.push(HostEffect::RedrawParts(def));
            }
        }
    }

    /// **What widget `widget` keeps**, as its parameter has it: what its
    /// owner states or a hand left, never what a bus reads.
    pub(super) fn kept_by(&self, widget: &Widget) -> Map<String, Value> {
        let mut state = widget.kept();
        if let Some(id) = widget.id
            && let Some(el) = widget.kind.as_element()
            && let Some(key) = el.value_prop().filter(|key| state.contains_key(*key))
            && let Some(kept) = self.parameters.kept(id)
            && el.controls().first().is_some_and(|c| c.value != *kept)
        {
            state.insert(key.into(), kept.clone());
        }
        state
    }

    /// The last thing the owner of window `def` said.
    #[cfg(test)]
    pub(crate) fn last_said(&self, def: i32) -> Option<crate::host::ack::Acked> {
        self.outbox.borrow().last(self.owner_of(def)).cloned()
    }
}
