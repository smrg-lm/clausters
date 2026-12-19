//! **The parameters of the host's controls**: the value of each one, and who
//! is heard.
//!
//! A control on a screen is written by a hand, by its owner, by a script, by
//! a reading of the server and by a bus. None of them sets the widget: each
//! writes its own layer of the control's parameter
//! ([`clausters_editing::parameter`], which is the rule), and this table tells
//! the element what the parameter shows ([`Element::show`]). An element with
//! one value has one parameter; one that is the control of several -- a
//! multitrack's headers -- has one a part.
//!
//! A parameter is a control's own, or **declared** by a def (`params`) and
//! shared: several controls are then views of one value, and any other prop
//! reads it ([`Declared`]). A declared one has an id of its own, in the space
//! of the widgets', which is the one it reports under.
//!
//! The table names no `Host`: what the host does with it when a tree is
//! defined, a prop set, a gesture delivered or an answer read is in
//! `host::concerns::parameters`.

use std::collections::{BTreeSet, HashMap, HashSet};

use clausters_editing::parameter::{Parameter, Report, Waiting};
use serde_json::Value;

use super::live::Moved;
use super::seams::BusSource;
use super::widget::element::{Control, ControlPart, Element, Wrote};
use super::widget::{Widget, WidgetKind};

/// **Which parameter**: a declared one by its id, or a control's own by its
/// widget and which of its parts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    /// The id it reports under: the parameter's, or the widget's.
    pub id: i32,
    /// Which of the widget's parameters, `None` for an element of one and for
    /// a declared parameter.
    pub part: Option<ControlPart>,
}

impl Key {
    /// The one parameter that answers to `id`.
    pub fn of(id: i32) -> Self {
        Self { id, part: None }
    }
}

/// **One part of a control, as a view of a parameter.**
#[derive(Debug)]
struct View {
    part: Option<ControlPart>,
    of: Key,
    /// The value the element was last told, or last told us.
    told: Option<Value>,
}

/// **A parameter a def declares**: what it is beside its value.
#[derive(Debug, Default)]
pub struct Declared {
    /// The def that declares it, `None` once that is gone and only its views
    /// keep it.
    pub home: Option<i32>,
    /// The window a hand last wrote it in.
    pub window: Option<i32>,
    /// Whether its owner answers its reports.
    pub answers: bool,
    /// The controls that show it, each with the props it takes from the
    /// parameter, stating none of its own.
    pub views: Vec<(i32, Vec<String>)>,
    /// The props that read it.
    pub readers: Vec<(i32, String)>,
}

/// **What a hand's value is to send**, as [`Parameters::wrote`] leaves it.
#[derive(Debug)]
pub struct Written {
    /// Which parameter, and what its report is to a queue.
    pub about: Waiting<Key>,
    /// What goes before the value: another writer's end, this one's begin.
    pub before: Vec<Report>,
}

/// The parameters of every control the host draws.
#[derive(Debug, Default)]
pub struct Parameters {
    values: HashMap<Key, Parameter>,
    /// What each widget's parts are views of.
    of: HashMap<i32, Vec<View>>,
    declared: HashMap<i32, Declared>,
    /// The widgets a hand is on: from a press to its release.
    held: HashSet<i32>,
    /// The field being typed in, until its text is committed or the focus
    /// leaves it.
    typing: Option<i32>,
    /// The declared parameters whose shown value moved and whose other views
    /// and readers have not been told.
    moved: BTreeSet<i32>,
}

/// A switch's state as every prop and every event carries it: `0` or `1`.
fn number_of(value: Value) -> Value {
    match value {
        Value::Bool(on) => Value::from(i32::from(on)),
        other => other,
    }
}

/// The value of `el`'s one parameter as it stands.
fn whole(el: &dyn Element) -> Option<Value> {
    el.value_prop()?;
    el.controls().into_iter().next().map(|c| c.value)
}

/// What `view` of `el` shows of `parameter`: its value, or what a reading of
/// its bus stands for there.
fn shows(el: &dyn Element, view: &View, parameter: &Parameter) -> Value {
    match parameter.showing_live().and_then(Value::as_f64) {
        Some(read) => el.bus_value(view.part.as_ref(), read as f32),
        None => parameter.shown().clone(),
    }
}

/// Tells `el` what `view` shows, where it stands at another value: a field's
/// own undo and caret stand while its text does. Answers whether it did.
fn tell_view(el: &mut dyn Element, view: &mut View, parameter: &Parameter) -> bool {
    let value = shows(el, view, parameter);
    let stands = match view.part {
        None => whole(el),
        Some(_) => None,
    };
    let same = stands.as_ref() == Some(&value);
    view.told = Some(value);
    if !same {
        el.show(
            view.part.as_ref(),
            view.told.as_ref().unwrap_or(&Value::Null),
        );
    }
    !same
}

impl Parameters {
    /// **Parameter `id` is declared** by def `home`, at `value` where it says
    /// one. One declared before keeps what it has and the hand on it.
    pub fn declare(&mut self, id: i32, home: i32, value: Option<Value>, bus: Option<i32>) {
        let declared = self.declared.entry(id).or_default();
        declared.home = Some(home);
        let answers = declared.answers;
        let parameter = self.values.entry(Key::of(id)).or_insert_with(|| {
            Parameter::declared(value.clone().unwrap_or_else(|| Value::from(0.0)), answers)
        });
        if let Some(value) = value {
            parameter.state(number_of(value));
        }
        parameter.drive(bus);
        self.moved.insert(id);
    }

    /// The declared parameter `id`.
    pub fn declared(&self, id: i32) -> Option<&Declared> {
        self.declared.get(&id)
    }

    pub fn declared_mut(&mut self, id: i32) -> Option<&mut Declared> {
        self.declared.get_mut(&id)
    }

    /// The parameters def `home` declares.
    pub fn declared_by(&self, home: i32) -> Vec<i32> {
        self.declared
            .iter()
            .filter(|(_, d)| d.home == Some(home))
            .map(|(id, _)| *id)
            .collect()
    }

    /// **Declared parameter `id` is gone**: its views are controls of their
    /// own again, where they stood.
    pub fn undeclare(&mut self, id: i32) {
        let Some(declared) = self.declared.remove(&id) else {
            return;
        };
        self.moved.remove(&id);
        let Some(was) = self.values.remove(&Key::of(id)) else {
            return;
        };
        for (widget, _) in declared.views {
            for view in self.of.get_mut(&widget).into_iter().flatten() {
                if view.of == Key::of(id) {
                    view.of = Key {
                        id: widget,
                        part: view.part.clone(),
                    };
                    let own = Parameter::new(was.shown().clone(), false);
                    self.values.insert(view.of.clone(), own);
                }
            }
        }
    }

    /// The value parameter `id` shows.
    pub fn shown(&self, id: i32) -> Option<&Value> {
        self.values.get(&Key::of(id)).map(Parameter::shown)
    }

    /// What element `el` of widget `id` shows of its one parameter, as `el`
    /// would be told it; none for one that is the control of nothing.
    pub fn shown_on(&self, id: i32, el: &dyn Element) -> Option<Value> {
        let view = self.of.get(&id)?.iter().find(|view| view.part.is_none())?;
        Some(shows(el, view, self.values.get(&view.of)?))
    }

    /// **The id widget `widget`'s value reports under**: the declared
    /// parameter it is a view of, or its own.
    pub fn name_of(&self, widget: i32) -> i32 {
        self.of
            .get(&widget)
            .and_then(|of| of.iter().find(|view| view.part.is_none()))
            .map_or(widget, |view| view.of.id)
    }

    /// **Parameter `id` is stated at `value`**, whatever is over it.
    pub fn state_declared(&mut self, id: i32, value: Value) {
        let value = number_of(value);
        if let Some(parameter) = self.values.get_mut(&Key::of(id)) {
            parameter.state(value);
            self.moved.insert(id);
        }
    }

    /// Whether the owner of declared parameter `id` answers, from now on.
    pub fn set_answers(&mut self, id: i32, answers: bool) {
        if let Some(parameter) = self.values.get_mut(&Key::of(id)) {
            parameter.set_answers(answers);
            self.moved.insert(id);
        }
    }

    /// The widgets `ids` name no declared parameter until they are joined to
    /// one again.
    pub fn unjoin(&mut self, ids: &[i32]) {
        for declared in self.declared.values_mut() {
            declared.views.retain(|(id, _)| !ids.contains(id));
            declared.readers.retain(|(id, _)| !ids.contains(id));
        }
        for id in ids {
            if self.name_of(*id) != *id {
                self.of.remove(id);
            }
        }
    }

    /// **Control `id` states `key` itself** from now on, where it took it
    /// from its parameter.
    pub fn states_itself(&mut self, id: i32, key: &str) {
        let name = self.name_of(id);
        if name != id
            && let Some(declared) = self.declared.get_mut(&name)
            && let Some((_, takes)) = declared.views.iter_mut().find(|(view, _)| *view == id)
        {
            takes.retain(|taken| taken != key);
        }
    }

    /// The bus that drives declared parameter `id`, or that none does.
    pub fn drive(&mut self, id: i32, bus: Option<i32>) {
        if let Some(parameter) = self.values.get_mut(&Key::of(id)) {
            parameter.drive(bus);
            self.moved.insert(id);
        }
    }

    /// The declared parameters whose other views and readers are to be told
    /// what they show.
    pub fn take_moved(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.moved).into_iter().collect()
    }

    /// **Element `el` of widget `id` was defined**, over whatever it was:
    /// what it stands at is stated, and what drives it. `of` is the declared
    /// parameter its value names, which says what it shows instead. A gesture
    /// open on it goes on; `anew`, what it had in flight is forgotten.
    pub fn defined(
        &mut self,
        id: i32,
        el: &mut dyn Element,
        of: Option<i32>,
        answers: bool,
        anew: bool,
    ) {
        match of {
            Some(of) if el.value_prop().is_some() => {
                self.drop_own(id);
                self.of.insert(
                    id,
                    vec![View {
                        part: None,
                        of: Key::of(of),
                        told: None,
                    }],
                );
            }
            _ => {
                if self.name_of(id) != id {
                    self.of.remove(&id);
                }
                self.stated(id, el, answers);
                for view in self.of.get(&id).into_iter().flatten().filter(|_| anew) {
                    if let Some(parameter) = self.values.get_mut(&view.of) {
                        parameter.forget();
                    }
                }
            }
        }
        self.tell(id, el);
    }

    /// Drops the parameters widget `id` has of its own.
    fn drop_own(&mut self, id: i32) {
        for view in self.of.remove(&id).into_iter().flatten() {
            if view.of.id == id {
                self.values.remove(&view.of);
            }
        }
    }

    /// Every parameter of `el` stated at what it stands at.
    fn stated(&mut self, id: i32, el: &dyn Element, answers: bool) {
        let name = self.name_of(id);
        if name != id {
            if let Some(value) = whole(el) {
                self.state_declared(name, value);
            }
            return;
        }
        let controls = el.controls();
        let was = self.of.remove(&id).unwrap_or_default();
        if controls.is_empty() {
            for view in was {
                self.values.remove(&view.of);
            }
            return;
        }
        let mut of = Vec::with_capacity(controls.len());
        for Control {
            part, value, bus, ..
        } in controls
        {
            let key = Key {
                id,
                part: part.clone(),
            };
            let parameter = self
                .values
                .entry(key.clone())
                .or_insert_with(|| Parameter::new(value.clone(), answers));
            parameter.set_answers(answers);
            parameter.state(value.clone());
            parameter.drive(bus);
            of.push(View {
                part,
                of: key,
                told: Some(value),
            });
        }
        // a part that is gone takes its parameter with it
        for view in was {
            if !of.iter().any(|now| now.of == view.of) {
                self.values.remove(&view.of);
            }
        }
        self.of.insert(id, of);
    }

    /// **Whether a set of its value is for `el` to hear only through its
    /// parameter**: a hand or a bus is over what is stated.
    fn covered(&self, id: i32) -> bool {
        self.held.contains(&id)
            || self.of.get(&id).is_some_and(|of| {
                of.iter()
                    .filter_map(|view| self.values.get(&view.of))
                    .any(Parameter::is_covered)
            })
    }

    /// **The authority states prop `key` of `el`**, which writes its value.
    /// Answers whether the element takes it. Under a hand or a bus the
    /// element is not told: what it would make of it is what is stated.
    pub fn state(&mut self, id: i32, el: &mut dyn Element, key: &str, value: &Value) -> bool {
        if el.value_prop().is_none() || !self.covered(id) {
            return el.set(key, value);
        }
        let mut as_stated = el.clone_box();
        let taken = as_stated.set(key, value);
        if let (true, Some(value)) = (taken, whole(&*as_stated)) {
            let name = self.name_of(id);
            if name != id {
                self.state_declared(name, value);
            } else if let Some(parameter) = self.values.get_mut(&Key::of(id)) {
                parameter.state(value);
            }
        }
        taken
    }

    /// **Props of `el` were set**: `states` whether one of them wrote what it
    /// is the control of and the element heard it. What drives it is read
    /// again, and it is told what it shows.
    pub fn set(&mut self, id: i32, el: &mut dyn Element, states: bool, answers: bool) {
        let Some(of) = self.of.get(&id) else {
            return;
        };
        if states && (el.value_prop().is_none() || !self.covered(id)) {
            self.stated(id, el, answers);
        } else if self.name_of(id) == id {
            let buses = el.controls();
            for view in of {
                if let (Some(control), Some(parameter)) = (
                    buses.iter().find(|c| c.part == view.part),
                    self.values.get_mut(&view.of),
                ) {
                    parameter.drive(control.bus);
                }
            }
        }
        self.tell(id, el);
    }

    /// Tells `el` what it shows, but for what a hand is making of it and has
    /// not reported (a curve's point half dragged): that is the element's
    /// until it does, or lets go. Answers whether it stood elsewhere.
    pub fn tell(&mut self, id: i32, el: &mut dyn Element) -> bool {
        let making = self.held.contains(&id) && el.value_prop().is_some();
        let values = &self.values;
        let Some(of) = self.of.get_mut(&id) else {
            return false;
        };
        let written = |view: &View| values.get(&view.of).is_some_and(|p| p.in_hand().is_some());
        if making && !of.iter().any(written) {
            return false;
        }
        let mut told = false;
        for view in of {
            if let Some(parameter) = values.get(&view.of) {
                told |= tell_view(el, view, parameter);
            }
        }
        told
    }

    /// **A hand took widget `id`**, until [`Self::let_go`].
    pub fn hold(&mut self, id: i32) {
        if self.of.contains_key(&id) {
            self.held.insert(id);
        }
    }

    /// **A hand wrote on `el`**: the part it says, or its one value, which
    /// the element already shows. Answers which parameter it was and what is
    /// to be sent, `None` for an element that is the control of nothing.
    pub fn wrote(
        &mut self,
        id: i32,
        el: &dyn Element,
        wrote: Option<Wrote>,
        answers: bool,
    ) -> Option<Written> {
        let (part, value, continuous) = match wrote {
            Some(wrote) => (Some(wrote.part), wrote.value, wrote.continuous),
            None => {
                el.value_prop()?;
                let control = el.controls().into_iter().next()?;
                (None, Some(control.value), control.continuous)
            }
        };
        let alone = self.is_alone(id);
        let view = self
            .of
            .get_mut(&id)?
            .iter_mut()
            .find(|view| view.part == part)?;
        let key = view.of.clone();
        let Some(value) = value else {
            return Some(Written {
                about: Waiting::Act(Some(key)),
                before: Vec::new(),
            });
        };
        view.told = Some(value.clone());
        let parameter = self.values.get_mut(&key)?;
        parameter.set_answers(answers);
        let writer = i64::from(id);
        let mut before = if alone && continuous {
            parameter.nudge(writer, value)
        } else {
            let mut out: Vec<Report> = parameter.take(writer).into_iter().collect();
            out.extend(parameter.step(value));
            out
        };
        before.retain(|report| !matches!(report, Report::Value(_)));
        if self.declared.contains_key(&key.id) {
            self.moved.insert(key.id);
        }
        Some(Written {
            about: if continuous {
                Waiting::State(key)
            } else {
                Waiting::Act(Some(key))
            },
            before,
        })
    }

    /// Whether a report of widget `id` has no press under way around it (a
    /// key, a wheel's notch, a click), so it is a gesture of its own.
    fn is_alone(&self, id: i32) -> bool {
        !self.held.contains(&id) && self.typing != Some(id)
    }

    /// **The value a hand put on `key` with widget `id` went out** under
    /// `stamp`, or went straight to the server with none. A gesture of its own
    /// is over: its end is answered, where it says one.
    pub fn sent(&mut self, id: i32, key: &Key, stamp: Option<i32>) -> Option<Report> {
        let alone = self.is_alone(id);
        let parameter = self.values.get_mut(key)?;
        if let Some(stamp) = stamp {
            parameter.sent(i64::from(stamp));
        }
        if alone { parameter.let_go() } else { None }
    }

    /// The end of a gesture on `key` went out under `stamp`.
    pub fn end_sent(&mut self, key: &Key, stamp: i32) {
        if let Some(parameter) = self.values.get_mut(key) {
            parameter.sent(i64::from(stamp));
        }
    }

    /// Something else of widget `id` was reported while a hand is on it (its
    /// release, on a control that reads a bus): its answer is the one the
    /// hand's value waits for. A declared parameter says its own end.
    pub fn also_sent(&mut self, id: i32, stamp: i32) {
        for view in self.of.get(&id).into_iter().flatten() {
            if view.of.id == id
                && let Some(parameter) = self.values.get_mut(&view.of)
                && parameter.is_held()
            {
                parameter.sent(i64::from(stamp));
            }
        }
    }

    /// **The hand let go of widget `id`**: what it left stays until it is
    /// answered, and whatever was stated under it shows where it was. Answers
    /// the end of each gesture that says one.
    pub fn let_go(&mut self, id: i32, el: Option<&mut dyn Element>) -> Vec<(Key, Report)> {
        self.held.remove(&id);
        self.typing = self.typing.filter(|typing| *typing != id);
        let mut ends = Vec::new();
        for view in self.of.get(&id).into_iter().flatten() {
            let Some(parameter) = self
                .values
                .get_mut(&view.of)
                .filter(|p| p.is_held_by(i64::from(id)))
            else {
                continue;
            };
            ends.extend(parameter.let_go().map(|end| (view.of.clone(), end)));
            if self.declared.contains_key(&view.of.id) {
                self.moved.insert(view.of.id);
            }
        }
        if let Some(el) = el {
            self.tell(id, el);
        }
        ends
    }

    /// The field `id` is being typed in.
    pub fn type_in(&mut self, id: i32) {
        self.typing = Some(id);
    }

    /// The field being typed in, which is no longer.
    pub fn take_typing(&mut self) -> Option<i32> {
        self.typing.take()
    }

    /// The widgets a hand is on.
    pub fn held(&self) -> Vec<i32> {
        self.held.iter().copied().collect()
    }

    /// **The edits of `el` up to `stamp` were answered**, those of the
    /// parameters it has of its own. Answers whether what it shows moved.
    pub fn answered(&mut self, id: i32, el: &mut dyn Element, stamp: i32) -> bool {
        for view in self.of.get(&id).into_iter().flatten() {
            if view.of.id == id
                && let Some(parameter) = self.values.get_mut(&view.of)
            {
                parameter.answered(i64::from(stamp));
            }
        }
        self.tell(id, el)
    }

    /// **The reports of declared parameter `id` up to `stamp` were
    /// answered.**
    pub fn declared_answered(&mut self, id: i32, stamp: i32) {
        if let Some(parameter) = self.values.get_mut(&Key::of(id)) {
            parameter.answered(i64::from(stamp));
            self.moved.insert(id);
        }
    }

    /// **A tick**: every driven parameter of `tree` reads its bus off
    /// `source`, and its element is told what it shows. Answers what moved.
    pub(crate) fn tick(&mut self, tree: &mut Widget, source: &dyn BusSource) -> Moved {
        let mut moved = Moved::default();
        if self.of.is_empty() {
            return moved;
        }
        let mark = source.mark();
        tree.walk_mut(&mut |widget| {
            let Some(of) = widget.id.and_then(|id| self.of.get_mut(&id)) else {
                return;
            };
            let WidgetKind::Custom(el) = &mut widget.kind else {
                return;
            };
            let mut any = false;
            for view in of {
                let Some(parameter) = self.values.get_mut(&view.of) else {
                    continue;
                };
                let Some(bus) = parameter.bus().and_then(|bus| usize::try_from(bus).ok()) else {
                    continue;
                };
                let read = source.control(bus);
                if !read.is_finite() {
                    continue;
                }
                if parameter.read(Value::from(read), mark, |since| source.passed(since))
                    && self
                        .declared
                        .get(&view.of.id)
                        .is_some_and(|d| !d.readers.is_empty())
                {
                    self.moved.insert(view.of.id);
                }
                let value = shows(&**el, view, parameter);
                if view.told.as_ref() != Some(&value) {
                    el.show(view.part.as_ref(), &value);
                    view.told = Some(value);
                    any = true;
                }
            }
            if any {
                moved |= Moved::of(widget);
            }
        });
        moved
    }

    /// **What is worth keeping of widget `id`'s one value**
    /// ([`Parameter::kept`]).
    pub fn kept(&self, id: i32) -> Option<&Value> {
        match self.of.get(&id)?.as_slice() {
            [view] if view.part.is_none() => self.values.get(&view.of).map(Parameter::kept),
            _ => None,
        }
    }

    /// Keeps the parameters of the widgets `there` says are, and answers the
    /// declared ones nothing names any more: their def is gone, and their
    /// views.
    pub fn retain(&mut self, there: impl Fn(i32) -> bool) -> Vec<i32> {
        let gone: Vec<i32> = self.of.keys().copied().filter(|id| !there(*id)).collect();
        for id in gone {
            self.drop_own(id);
        }
        self.held.retain(|id| there(*id));
        self.typing = self.typing.filter(|id| there(*id));
        for (id, declared) in &mut self.declared {
            declared.home = declared.home.filter(|home| there(*home));
            let of = &self.of;
            declared.views.retain(|(widget, _)| {
                of.get(widget)
                    .is_some_and(|of| of.iter().any(|view| view.of.id == *id))
            });
            declared.readers.retain(|(widget, _)| there(*widget));
        }
        self.declared
            .iter()
            .filter(|(_, d)| d.home.is_none() && d.views.is_empty() && d.readers.is_empty())
            .map(|(id, _)| *id)
            .collect()
    }
}
