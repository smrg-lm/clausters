//! The host's methods over its controls' parameters
//! ([`crate::host::parameters`]): a tree defined, a parameter declared and
//! set, a hand on a control, an edit answered; and who answers which window.
//!
//! **What a def writes of a parameter** is a list at its root, `params`, and
//! `{"param": id}` where any prop takes a value. The references are read out
//! of the tree before it is built ([`Host::declare_params`]), which then
//! holds the values they stand for; the widgets that name them are joined to
//! them once the tree is in ([`Host::join_params`]).

use crate::host::ack::Owner;
use crate::host::guidef::GuiNode;
use crate::host::parameters::{Parameters, Written};
use crate::host::protocol::{ClientId, GUI_DEF, GUI_SET};
use crate::host::widget::element::Wrote;
use crate::host::widget::{Widget, WidgetKind};
use crate::host::{Host, HostEffect, diag};
use clausters_core::wire::osc::OscType;
use clausters_editing::parameter::{Report, Waiting};
use serde_json::{Map, Value};

/// The list of a def's root that declares its parameters, and the type of a
/// root that holds nothing else.
pub(crate) const PARAMS: &str = "params";

/// The key a prop names a parameter by, and the type a declared one is
/// registered as.
pub(crate) const PARAM: &str = "param";

/// What a control takes from the parameter it shows where it states none of
/// its own.
const TAKEN: [&str; 7] = ["min", "max", "curve", "warp", "step", "default", "label"];

/// The prop of a parameter that names the control bus that drives it.
const READS: &str = "reads";

/// **The props of a tree that name a parameter**: the widget, the prop, the
/// parameter.
pub(crate) type References = Vec<(i32, String, i32)>;

/// The parameter `value` names, for a prop written `{"param": id}`.
fn named(value: &Value) -> Option<i32> {
    let object = value.as_object().filter(|o| o.len() == 1)?;
    i32::try_from(object.get(PARAM)?.as_i64()?).ok()
}

/// The bus a `reads` prop names.
fn bus_of(value: Option<&Value>) -> Option<i32> {
    let bus = value?.as_i64().filter(|bus| *bus >= 0)?;
    i32::try_from(bus).ok()
}

impl Host {
    /// **Who answers the edits of window `def`**: the applications, for a
    /// window one holds, or the client that defined it.
    pub(crate) fn owner_of(&self, def: i32) -> Owner {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if self.owns_audio(def) {
            return Owner::Apps;
        }
        // a parameter's is its def's, while there is one
        if let Some(declared) = self.parameters.declared(def)
            && let Some(home) = declared.homes.first()
        {
            return self.owner_of(*home);
        }
        Owner::Client(self.definers.get(&def).copied().unwrap_or(ClientId::own()))
    }

    /// **Stamps an edit** of widget `widget` of window `def`, in flight until
    /// the window's owner answers it ([`crate::host::ack`]).
    pub(crate) fn stamp(&self, def: i32, widget: i32) -> i32 {
        let owner = self.owner_of(def);
        self.outbox.borrow_mut().stamp(owner, def, widget)
    }

    /// Stamps a report of widget `widget` that is no edit
    /// ([`crate::host::ack::Pending::edits`]).
    pub(crate) fn stamp_report(&self, def: i32, widget: i32) -> i32 {
        let owner = self.owner_of(def);
        self.outbox.borrow_mut().stamp_report(owner, def, widget)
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
        if let Some(declared) = self.parameters.declared(self.parameters.name_of(id)) {
            return declared.answers && !self.is_bound(id);
        }
        !self.is_bound(id)
            && self
                .registry
                .root_of(id)
                .and_then(|root| self.window_def(root))
                .is_some_and(|tree| matches!(tree.kind, WidgetKind::Window { answers: true, .. }))
    }

    /// **The tree of window `root`, or widget `within` of it, was defined**:
    /// its controls' parameters are stated at what it says. A whole window
    /// forgets what it had in flight. A control joined to a declared
    /// parameter shows it already ([`Self::join_params`]).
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
                if parameters.name_of(id) != id {
                    return;
                }
                let answers = answers.get(&id).copied().unwrap_or(false);
                parameters.defined(id, &mut **el, None, answers, anew);
                parameters.join_parts(id, &mut **el);
            }
        });
    }

    /// Window `def`'s tree and the parameters its tick reads.
    pub(crate) fn tree_ticked(&mut self, def: i32) -> Option<(&mut Widget, &mut Parameters)> {
        Some((self.window_defs.unmarked(def)?, &mut self.parameters))
    }

    /// **The parameters def `home` declares are registered**, and every prop of
    /// `node` that names one holds what it shows. Answers who named what. The
    /// ones `home` declared before and does not now are left to whatever still
    /// names them.
    pub(crate) fn declare_params(
        &mut self,
        home: i32,
        node: &mut GuiNode,
        from: Option<ClientId>,
    ) -> References {
        // a canvas's own `params` are the numbers of its shader, not these
        let lists = node.kind == PARAMS
            || matches!(node.props.get(PARAMS), Some(Value::Array(of)) if of.iter().any(Value::is_object));
        let listed = match lists.then(|| node.props.remove(PARAMS)).flatten() {
            Some(Value::Array(listed)) => listed,
            _ => Vec::new(),
        };
        self.params_listed(home, listed, from);
        let mut references = Vec::new();
        self.read_references(Some(home), node, &mut references);
        references
    }

    /// **The parameters def `home` declares are `listed`**, and no others.
    fn params_listed(&mut self, home: i32, listed: Vec<Value>, from: Option<ClientId>) {
        let before = self.parameters.declared_by(home);
        let mut now = Vec::new();
        for param in listed {
            let Value::Object(mut props) = param else {
                diag::warn!("{GUI_DEF} {home}: a parameter is an object with an id");
                continue;
            };
            let Some(id) = props
                .remove("id")
                .and_then(|id| i32::try_from(id.as_i64()?).ok())
            else {
                diag::warn!("{GUI_DEF} {home}: a parameter needs an integer id");
                continue;
            };
            if self.registry.contains(id) && self.parameters.declared(id).is_none() {
                diag::warn!("{GUI_DEF} {home}: parameter id {id} is a widget's, skipping it");
                continue;
            }
            let value = props.remove("value");
            self.parameters
                .declare(id, home, value, bus_of(props.get(READS)));
            if let Some(answers) = props.remove("answers") {
                self.param_answers(id, &answers);
            }
            if let Some(from) = from {
                self.definers.entry(id).or_insert(from);
            }
            let record = GuiNode {
                id: Some(id),
                kind: PARAM.into(),
                children: Vec::new(),
                props,
            };
            self.registry.define(id, &record);
            self.bind_inline(id, &record);
            now.push(id);
        }
        for id in before.into_iter().filter(|id| !now.contains(id)) {
            if let Some(declared) = self.parameters.declared_mut(id) {
                declared.homes.remove(&home);
            }
        }
    }

    /// **The list of the parameters window `home` declares is set**, its tree
    /// standing: what is new is there for a prop to name, what stays keeps
    /// its value and the hand on it, and what is gone goes once nothing names
    /// it.
    pub(crate) fn set_params(
        &mut self,
        home: i32,
        listed: Vec<Value>,
        effects: &mut Vec<HostEffect>,
    ) {
        let definer = self.definers.get(&home).copied();
        self.params_listed(home, listed, definer);
        let drives: Vec<i32> = self.parameters.declared_by(home);
        for id in drives {
            self.drive_views(id, effects);
        }
        self.spread(effects);
        self.forget_gone();
    }

    /// **What shows parameter `id` is told the bus that drives it**: what it
    /// reads, and draws on its live layer.
    fn drive_views(&mut self, id: i32, effects: &mut Vec<HostEffect>) {
        let bus = self.parameters.bus_of(id);
        let views: Vec<i32> = self
            .parameters
            .declared(id)
            .map(|d| d.views.iter().map(|(view, _)| *view).collect())
            .unwrap_or_default();
        for view in views {
            let parts = self.parameters.parts_of(view, id);
            let Some(root) = self.registry.root_of(view) else {
                continue;
            };
            let Some(el) = self
                .window_defs
                .get_mut(&root)
                .and_then(|tree| tree.find_mut(view))
                .and_then(|w| w.kind.as_element_mut())
            else {
                continue;
            };
            for part in parts {
                el.drive(part.as_ref(), bus);
            }
            // whole or in part, it moves between the picture and its live layer
            effects.push(HostEffect::Redraw(root));
        }
    }

    /// Every prop of `node` and of what is under it that names a parameter,
    /// put at what that shows.
    fn read_references(&self, id: Option<i32>, node: &mut GuiNode, out: &mut References) {
        let id = id.or(node.id);
        let naming: Vec<(String, i32)> = node
            .props
            .iter()
            .filter_map(|(key, value)| Some((key.clone(), named(value)?)))
            .collect();
        for (key, param) in naming {
            match (self.parameters.shown(param), id) {
                (Some(value), Some(id)) => {
                    node.props.insert(key.clone(), value.clone());
                    out.push((id, key, param));
                }
                _ => {
                    diag::warn!("{GUI_DEF}: {key} names parameter {param}, which nothing declares");
                    node.props.remove(&key);
                }
            }
        }
        for child in &mut node.children {
            self.read_references(None, child, out);
        }
    }

    /// **The widgets of window `root` joined to the parameters they name**,
    /// once the tree is in: a control whose value names one is a view of it,
    /// and takes from it what it does not state; any other prop reads it.
    pub(crate) fn join_params(&mut self, root: i32, within: i32, references: References) {
        // what a widget defined again named before is read anew
        let under: Vec<i32> = self
            .window_def(root)
            .and_then(|tree| tree.find(within))
            .map(|tree| tree.descendants().filter_map(|w| w.id).collect())
            .unwrap_or_default();
        self.parameters.unjoin(&under);
        for (id, key, param) in references {
            let props = self.registry.get(param).map(|p| p.props.clone());
            let stated = self.registry.get(id).map(|w| w.props.clone());
            let Some(widget) = self
                .window_defs
                .get_mut(&root)
                .and_then(|tree| tree.find_mut(id))
            else {
                continue;
            };
            let el = widget
                .kind
                .as_element_mut()
                .filter(|el| el.value_prop() == Some(key.as_str()));
            let Some(el) = el else {
                if let Some(declared) = self.parameters.declared_mut(param) {
                    declared.readers.push((id, key));
                }
                continue;
            };
            let mut taken = Map::new();
            let mut takes = Vec::new();
            for name in TAKEN {
                if stated.as_ref().is_some_and(|s| s.contains_key(name)) {
                    continue;
                }
                takes.push(name.to_string());
                if let Some(value) = props.as_ref().and_then(|p| p.get(name))
                    && el.set(name, value)
                {
                    taken.insert(name.into(), value.clone());
                }
            }
            self.parameters.defined(id, el, Some(param), false, false);
            if let Some(declared) = self.parameters.declared_mut(param) {
                declared.views.push((id, takes));
            }
            self.registry.set(id, taken);
        }
    }

    /// Whether the owner of parameter `id` answers it, as `answers` says.
    fn param_answers(&mut self, id: i32, answers: &Value) {
        let on = crate::host::widget::parse::truthy(answers).unwrap_or(false);
        if let Some(declared) = self.parameters.declared_mut(id) {
            declared.answers = on;
        }
        let answered = on && !self.is_bound(id);
        self.parameters.set_answers(id, answered);
    }

    /// **A set of declared parameter `id`**: its value is stated, and what it
    /// is beside it goes to the controls that take it from here.
    pub(crate) fn set_param(
        &mut self,
        id: i32,
        props: Vec<(String, Value)>,
        effects: &mut Vec<HostEffect>,
    ) {
        let mut kept = Vec::new();
        let mut driven = false;
        for (key, value) in props {
            match key.as_str() {
                "value" => self.parameters.state_declared(id, value),
                "answers" => self.param_answers(id, &value),
                _ => {
                    if key == READS {
                        driven = self.parameters.bus_of(id) != bus_of(Some(&value));
                        self.parameters.drive(id, bus_of(Some(&value)));
                    } else if !TAKEN.contains(&key.as_str()) {
                        diag::warn!("{GUI_SET} {id}: a parameter has no {key:?}");
                        continue;
                    }
                    kept.push((key, value));
                }
            }
        }
        if driven {
            self.drive_views(id, effects);
        }
        let views = self
            .parameters
            .declared(id)
            .map(|d| d.views.clone())
            .unwrap_or_default();
        for (view, takes) in views {
            let of_it: Vec<(String, Value)> = kept
                .iter()
                .filter(|(key, _)| takes.contains(key))
                .cloned()
                .collect();
            if !of_it.is_empty() {
                self.set_props(view, of_it, effects);
                // it goes on taking them: it is the parameter that was set
                if let Some(declared) = self.parameters.declared_mut(id)
                    && let Some(view) = declared.views.iter_mut().find(|(w, _)| *w == view)
                {
                    view.1 = takes;
                }
            }
        }
        self.registry.set(id, kept);
        self.spread(effects);
    }

    /// **Every other view of the parameters that moved is told what they
    /// show**, and every prop that reads one is set. It sets no parameter, so
    /// nothing cascades from here.
    pub(crate) fn spread(&mut self, effects: &mut Vec<HostEffect>) {
        for param in self.parameters.take_moved() {
            let Some(declared) = self.parameters.declared(param) else {
                continue;
            };
            let views: Vec<i32> = declared.views.iter().map(|(id, _)| *id).collect();
            let readers = declared.readers.clone();
            for id in views {
                let Some(root) = self.registry.root_of(id) else {
                    continue;
                };
                let Some(el) = self
                    .window_defs
                    .get_mut(&root)
                    .and_then(|tree| tree.find_mut(id))
                    .and_then(|w| w.kind.as_element_mut())
                else {
                    continue;
                };
                if self.parameters.tell(id, el) {
                    self.damage_widget(root, id);
                    effects.push(HostEffect::RedrawParts(root));
                }
            }
            let Some(value) = self.parameters.shown(param).cloned() else {
                continue;
            };
            for (id, key) in readers {
                self.set_props(id, vec![(key, value.clone())], effects);
            }
        }
    }

    /// **Declared parameter `id` is freed**: what showed it is a control of
    /// its own again, where it stands.
    pub(crate) fn free_param(&mut self, id: i32) {
        self.parameters.undeclare(id);
        self.registry.free(id);
        self.outbox.borrow_mut().forget(id);
        self.definers.remove(&id);
        self.bindings.remove(&id);
    }

    /// **The id widget `id`'s value goes by**: the declared parameter it
    /// shows, or its own.
    pub(crate) fn value_id(&self, id: i32) -> i32 {
        self.parameters.name_of(id)
    }

    /// **A hand wrote on widget `id`**: on the part it says, or on its one
    /// value. Answers which parameter the report is of, and what goes before
    /// it.
    pub(crate) fn hand_wrote(
        &mut self,
        def: i32,
        id: i32,
        wrote: Option<Wrote>,
    ) -> Option<Written> {
        let name = match &wrote {
            Some(wrote) => self.parameters.part_shows(id, &wrote.part)?,
            None => self.value_id(id),
        };
        let answers = self.answers(name);
        let el = self.window_defs.get(&def)?.find(id)?.kind.as_element()?;
        // **A field of the server's, or of a parameter others read, is a
        // gesture from its first character to its commit, or to the focus
        // leaving it**: what is made of a text half typed is not written over
        // the rest.
        if (self.bindings.contains_key(&name) || name != id)
            && self.focused == Some((def, id))
            && el.takes_text()
        {
            self.parameters.type_in(id);
        }
        let written = self.parameters.wrote(id, el, wrote, answers);
        if let Some(declared) = self.parameters.declared_mut(name) {
            declared.window = Some(def);
        }
        written
    }

    /// **The hand's report went out**, under `stamp`, or to the server with
    /// none. Answers the end of a gesture that was that value alone.
    pub(crate) fn hand_sent(
        &mut self,
        id: i32,
        of: Waiting<i32>,
        stamp: Option<i32>,
    ) -> Option<(i32, Report)> {
        let end = match &of {
            Waiting::State(key) | Waiting::Act(Some(key)) => {
                self.parameters.sent(id, *key, stamp).map(|end| (*key, end))
            }
            Waiting::Act(None) => None,
        };
        if let Some(stamp) = stamp {
            self.outbox.borrow_mut().note(stamp, of);
        }
        end
    }

    /// **A report of declared parameter `key`'s gesture that carries no
    /// value**, as its event says it, stamped: its begin or its end, and who
    /// is writing. Nothing for a bound one, whose owner hears none of it.
    pub(crate) fn act_of(&mut self, key: i32, report: &Report) -> Option<(i32, Vec<OscType>)> {
        if self.bindings.contains_key(&key) {
            return None;
        }
        let (word, writer) = match report {
            Report::Begin(writer) => ("begin", writer),
            Report::End(writer) => ("end", writer),
            Report::Value(_) => return None,
        };
        let seq = self.stamp(key, key);
        self.outbox.borrow_mut().note(seq, Waiting::Act(Some(key)));
        if matches!(report, Report::End(_)) {
            self.parameters.end_sent(key, seq);
        }
        let writer = i32::try_from(*writer).unwrap_or_default();
        Some((
            seq,
            vec![OscType::String(word.into()), OscType::Int(writer)],
        ))
    }

    /// **A hand let go of widget `id`**, or the keys of the field they were
    /// typing in. Answers the end of each gesture that says one.
    pub(crate) fn hand_off(&mut self, id: i32) -> Vec<(i32, Report)> {
        let el = self
            .registry
            .root_of(id)
            .and_then(|root| self.window_defs.get_mut(&root))
            .and_then(|tree| tree.find_mut(id))
            .and_then(|w| w.kind.as_element_mut());
        self.parameters.let_go(id, el)
    }

    /// **The text of a field is committed**, or the focus leaves it, with no
    /// gesture to carry what that says: it goes with the host's own effects.
    pub(crate) fn typing_over(&mut self) {
        let Some(id) = self.parameters.take_typing() else {
            return;
        };
        let def_id = self.registry.root_of(id).unwrap_or(id);
        for (key, end) in self.hand_off(id) {
            if let Some((seq, args)) = self.act_of(key, &end) {
                let message = self.event_message(key, seq, args);
                self.pending_effects
                    .push(HostEffect::Emit { def_id, message });
            }
        }
        let mut effects = Vec::new();
        self.spread(&mut effects);
        self.pending_effects.extend(effects);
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
            if self.parameters.declared(id).is_some() {
                self.parameters.declared_answered(id, stamp);
                continue;
            }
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
                effects.push(HostEffect::RedrawParts(def));
            }
        }
        self.spread(effects);
    }

    /// **What widget `widget` keeps**, as its parameter has it: what its
    /// owner states or a hand left, never what a bus reads.
    pub(super) fn kept_by(&self, widget: &Widget) -> Map<String, Value> {
        let mut state = widget.kept();
        if let Some(id) = widget.id
            && let Some(el) = widget.kind.as_element()
            && let Some(key) = el.value_prop().filter(|key| state.contains_key(*key))
            && let Some(kept) = self.parameters.kept(id)
            && el.control().is_some_and(|c| c.value != *kept)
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
