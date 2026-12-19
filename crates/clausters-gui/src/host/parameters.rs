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
//! The table names no `Host`: what the host does with it when a tree is
//! defined, a prop set, a gesture delivered or an answer read is in
//! `host::concerns::parameters`.

use std::collections::{HashMap, HashSet};

use clausters_editing::parameter::{Parameter, Waiting};
use serde_json::Value;

use super::live::Moved;
use super::seams::BusSource;
use super::widget::element::{Control, ControlPart, Element, Wrote};
use super::widget::{Widget, WidgetKind};

/// **Which parameter**: a widget's own, or one of its parts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    /// The widget.
    pub widget: i32,
    /// Which of its parameters, `None` for an element of one.
    pub part: Option<ControlPart>,
}

/// A widget's parameters, by part.
type Of = Vec<(Option<ControlPart>, Parameter)>;

/// The parameters of every control the host draws, by widget.
#[derive(Debug, Default)]
pub struct Parameters {
    of: HashMap<i32, Of>,
    /// The widgets a hand is on: from a press to its release.
    held: HashSet<i32>,
    /// The bound field being typed in, until its text is committed or the
    /// focus leaves it.
    typing: Option<i32>,
}

/// Tells `el` what each of its parameters shows, where it shows another
/// value: a field's own undo and caret stand while its text does.
fn show(el: &mut dyn Element, of: &Of) {
    for (part, parameter) in of {
        if part.is_none() && whole(el).as_ref() == Some(parameter.shown()) {
            continue;
        }
        el.show(part.as_ref(), parameter.shown());
    }
}

/// The value of `el`'s one parameter as it stands.
fn whole(el: &dyn Element) -> Option<Value> {
    el.value_prop()?;
    el.controls().into_iter().next().map(|c| c.value)
}

impl Parameters {
    /// **Element `el` of widget `id` was defined**, over whatever it was:
    /// what it stands at is stated, and what drives it. A gesture open on it
    /// goes on; `anew`, what it had in flight is forgotten.
    pub fn defined(&mut self, id: i32, el: &mut dyn Element, answers: bool, anew: bool) {
        self.stated(id, el, answers);
        let Some(of) = self.of.get_mut(&id) else {
            return;
        };
        for (_, parameter) in of.iter_mut().filter(|_| anew) {
            parameter.forget();
        }
        self.tell(id, el);
    }

    /// Every parameter of `el` stated at what it stands at.
    fn stated(&mut self, id: i32, el: &dyn Element, answers: bool) {
        let controls = el.controls();
        if controls.is_empty() {
            self.of.remove(&id);
            return;
        }
        let mut was = self.of.remove(&id).unwrap_or_default();
        let of = controls
            .into_iter()
            .map(
                |Control {
                     part, value, bus, ..
                 }| {
                    let held = was.iter().position(|(p, _)| *p == part);
                    let mut parameter = match held {
                        Some(at) => was.swap_remove(at).1,
                        None => Parameter::new(value.clone(), answers),
                    };
                    parameter.set_answers(answers);
                    parameter.state(value);
                    parameter.drive(bus);
                    (part, parameter)
                },
            )
            .collect();
        self.of.insert(id, of);
    }

    /// **Whether a set of its value is for `el` to hear only through its
    /// parameter**: a hand or a bus is over what is stated.
    fn covered(&self, id: i32) -> bool {
        self.held.contains(&id)
            || self
                .of
                .get(&id)
                .is_some_and(|of| of.iter().any(|(_, p)| p.is_covered()))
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
        if let (true, Some(value), Some((_, parameter))) = (
            taken,
            whole(&*as_stated),
            self.of.get_mut(&id).and_then(|of| of.first_mut()),
        ) {
            parameter.state(value);
        }
        taken
    }

    /// **Props of `el` were set**: `states` whether one of them wrote what it
    /// is the control of and the element heard it. What drives it is read
    /// again, and it is told what it shows.
    pub fn set(&mut self, id: i32, el: &mut dyn Element, states: bool, answers: bool) {
        if !self.of.contains_key(&id) {
            return;
        }
        if states && (el.value_prop().is_none() || !self.covered(id)) {
            self.stated(id, el, answers);
        } else {
            let buses = el.controls();
            for (part, parameter) in self.of.get_mut(&id).into_iter().flatten() {
                if let Some(control) = buses.iter().find(|c| c.part == *part) {
                    parameter.drive(control.bus);
                }
            }
        }
        self.tell(id, el);
    }

    /// Tells `el` what it shows, but for what a hand is making of it and has
    /// not reported (a curve's point half dragged): that is the element's
    /// until it does, or lets go.
    fn tell(&self, id: i32, el: &mut dyn Element) {
        let Some(of) = self.of.get(&id) else {
            return;
        };
        let making = self.held.contains(&id) && el.value_prop().is_some();
        if !making || of.iter().any(|(_, p)| p.in_hand().is_some()) {
            show(el, of);
        }
    }

    /// **A hand took widget `id`**, until [`Self::let_go`].
    pub fn hold(&mut self, id: i32) {
        if self.of.contains_key(&id) {
            self.held.insert(id);
        }
    }

    /// **A hand wrote on `el`**: the part it says, or its one value, which
    /// the element already shows. Answers which parameter it was and what
    /// its report is to a queue, `None` for an element that is the control
    /// of nothing.
    pub fn wrote(
        &mut self,
        id: i32,
        el: &dyn Element,
        wrote: Option<Wrote>,
        answers: bool,
    ) -> Option<Waiting<Key>> {
        let of = self.of.get_mut(&id)?;
        let wrote = match wrote {
            Some(wrote) => wrote,
            None => {
                el.value_prop()?;
                let control = el.controls().into_iter().next()?;
                let (_, parameter) = of.first_mut()?;
                parameter.set_answers(answers);
                parameter.take(i64::from(id));
                parameter.step(control.value);
                return Some(about(id, None, control.continuous));
            }
        };
        let part = Some(wrote.part);
        let (_, parameter) = of.iter_mut().find(|(p, _)| *p == part)?;
        let Some(value) = wrote.value else {
            return Some(Waiting::Act(Some(Key { widget: id, part })));
        };
        parameter.set_answers(answers);
        parameter.take(i64::from(id));
        parameter.step(value);
        Some(about(id, part, wrote.continuous))
    }

    /// **The report of a hand on `key` went out** under `stamp`, or went
    /// straight to the server with none. One made with no press under way
    /// (a key, a wheel's notch, a click) is a gesture of its own, and over.
    pub fn sent(&mut self, key: &Key, stamp: Option<i32>) {
        let alone = !self.held.contains(&key.widget) && self.typing != Some(key.widget);
        let Some((_, parameter)) = self
            .of
            .get_mut(&key.widget)
            .and_then(|of| of.iter_mut().find(|(p, _)| *p == key.part))
        else {
            return;
        };
        if let Some(stamp) = stamp {
            parameter.sent(i64::from(stamp));
        }
        if alone {
            parameter.let_go();
        }
    }

    /// Something else of widget `id` was reported while a hand is on it (its
    /// release, on a control that reads a bus): its answer is the one the
    /// hand's value waits for.
    pub fn also_sent(&mut self, id: i32, stamp: i32) {
        for (_, parameter) in self.of.get_mut(&id).into_iter().flatten() {
            if parameter.is_held() {
                parameter.sent(i64::from(stamp));
            }
        }
    }

    /// **The hand let go of widget `id`**: what it left stays until it is
    /// answered, and whatever was stated under it shows where it was.
    pub fn let_go(&mut self, id: i32, el: Option<&mut dyn Element>) {
        if !self.held.remove(&id) && self.typing != Some(id) {
            return;
        }
        self.typing = self.typing.filter(|typing| *typing != id);
        let Some(of) = self.of.get_mut(&id) else {
            return;
        };
        for (_, parameter) in of.iter_mut() {
            parameter.let_go();
        }
        if let Some(el) = el {
            show(el, of);
        }
    }

    /// The bound field `id` is being typed in.
    pub fn type_in(&mut self, id: i32) {
        self.typing = Some(id);
    }

    /// The bound field being typed in.
    pub fn typing(&self) -> Option<i32> {
        self.typing
    }

    /// The widgets a hand is on.
    pub fn held(&self) -> Vec<i32> {
        self.held.iter().copied().collect()
    }

    /// **The edits of `el` up to `stamp` were answered.** Answers whether
    /// what it shows moved.
    pub fn answered(&mut self, id: i32, el: &mut dyn Element, stamp: i32) -> bool {
        let Some(of) = self.of.get_mut(&id) else {
            return false;
        };
        let mut moved = false;
        for (part, parameter) in of {
            let before = parameter.shown().clone();
            parameter.answered(i64::from(stamp));
            if *parameter.shown() != before {
                el.show(part.as_ref(), parameter.shown());
                moved = true;
            }
        }
        moved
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
            for (part, parameter) in of {
                let Some(bus) = parameter.bus().and_then(|bus| usize::try_from(bus).ok()) else {
                    continue;
                };
                let read = source.control(bus);
                if !read.is_finite() {
                    continue;
                }
                let value = el.bus_value(part.as_ref(), read);
                if parameter.read(value, mark, |since| source.passed(since)) {
                    el.show(part.as_ref(), parameter.shown());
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
            [(None, parameter)] => Some(parameter.kept()),
            _ => None,
        }
    }

    /// Keeps the parameters of the widgets `there` says are.
    pub fn retain(&mut self, there: impl Fn(i32) -> bool) {
        self.of.retain(|id, _| there(*id));
        self.held.retain(|id| there(*id));
        self.typing = self.typing.filter(|id| there(*id));
    }
}

/// What a value of a parameter is to a queue.
fn about(widget: i32, part: Option<ControlPart>, continuous: bool) -> Waiting<Key> {
    let key = Key { widget, part };
    if continuous {
        Waiting::State(key)
    } else {
        Waiting::Act(Some(key))
    }
}
