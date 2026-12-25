//! **A parameter: one value, with many views and many writers.**
//!
//! A value on a screen is written by a hand, by its owner's answers, by a
//! script, by another window and by whatever the engine drives it with. This
//! is the one rule for what is shown, and it is the host's end of the
//! conversation [`crate::conversation`] holds the owner's end of.
//!
//! # Three layers, and every writer writes its own
//!
//! - **hand**: what a gesture put there, while it is open, and after it ends
//!   until the authority has answered its last report;
//! - **live**: what the engine says, while something drives the parameter;
//! - **stated**: what the authority last stated.
//!
//! The first that is present is shown. Nothing is filtered: an old answer, an
//! unasked push and a script's set all write **stated**, under the hand, and
//! show as the hand leaves. So no correction is ever lost, whatever order it
//! came in.
//!
//! # Leaving the hand's value
//!
//! A closed gesture is dropped when the authority has answered its newest
//! report. **An answer that says no value took the one reported**: an owner
//! that clamped, snapped or refused it states what it has in the same answer,
//! so an answer is read first ([`Parameter::answered`]) and what it states
//! after ([`Parameter::state`]). Over a live value the hand's was heard and
//! not written, so nothing is taken from it, and one thing more is waited for: a reading made
//! after the answer, since the bus still carries what it did before the owner
//! acted ([`Parameter::read`]). An authority that does not answer cannot hold
//! the hand's layer open: what the hand left is then taken as stated.
//!
//! # State and acts
//!
//! A value is **state**: of several waiting in a queue only the newest
//! matters. A `begin`, an `end`, a click, a cut are **acts**: ordered, and
//! never dropped. [`moot`] is that rule, for any queue of reports.

use std::collections::{HashSet, VecDeque};
use std::hash::Hash;

use serde_json::Value;

/// Who holds a gesture: a widget, or whatever else a host tells apart.
pub type Writer = i64;

/// **What a gesture says as it goes**, in order: it begins, it writes, it
/// ends. A gesture that writes nothing says nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Report {
    /// The writer began to change the parameter.
    Begin(Writer),
    /// The value it put there.
    Value(Value),
    /// It let go.
    End(Writer),
}

/// What a gesture put on a parameter.
#[derive(Clone, Debug, PartialEq)]
struct Hand {
    writer: Writer,
    /// The value, `None` until the first step.
    value: Option<Value>,
    /// Whether the gesture is open.
    open: bool,
    /// Whether the open gesture has written.
    begun: bool,
    /// Whether it wrote since its last report went out.
    wrote: bool,
    /// Whether its end is still to go out, under a stamp to come.
    ending: bool,
    /// Where the readings stood when the answer was known, while one made
    /// after it is waited for.
    since: Option<f64>,
}

/// One value, its layers, and what moves between them.
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    stated: Value,
    /// The bus that drives it.
    bus: Option<i32>,
    /// The last reading of that bus.
    live: Option<Value>,
    hand: Option<Hand>,
    /// The reports out: each one's stamp, and the value it carried.
    out: VecDeque<(i64, Option<Value>)>,
    /// Whether the authority answers a report.
    answers: bool,
    /// Whether a gesture says when it begins and ends.
    acts: bool,
}

impl Parameter {
    /// **A control's own parameter**, at `value`, whose authority `answers`
    /// a report or not. Its gestures report their values and nothing else.
    pub fn new(value: Value, answers: bool) -> Self {
        Self {
            stated: value,
            bus: None,
            live: None,
            hand: None,
            out: VecDeque::new(),
            answers,
            acts: false,
        }
    }

    /// **A declared parameter**: one whose gestures say when they begin and
    /// when they end.
    pub fn declared(value: Value, answers: bool) -> Self {
        Self {
            acts: true,
            ..Self::new(value, answers)
        }
    }

    /// Whether its authority answers a report from now on.
    pub fn set_answers(&mut self, answers: bool) {
        self.answers = answers;
        self.settle();
    }

    /// **What is shown**: the hand's value, else the live one, else the
    /// stated one.
    pub fn shown(&self) -> &Value {
        self.in_hand()
            .or(self.live.as_ref())
            .unwrap_or(&self.stated)
    }

    /// The reading of its bus, where that is what is shown.
    pub fn showing_live(&self) -> Option<&Value> {
        self.live.as_ref().filter(|_| self.in_hand().is_none())
    }

    /// What the authority last stated.
    pub fn stated(&self) -> &Value {
        &self.stated
    }

    /// **What is worth keeping of it**: what a hand left, where nothing
    /// drives it, and what is stated otherwise. A live reading is the
    /// engine's, and what a hand holds over it ends with the hand.
    pub fn kept(&self) -> &Value {
        self.in_hand()
            .filter(|_| self.bus.is_none())
            .unwrap_or(&self.stated)
    }

    /// The value on the hand's layer.
    pub fn in_hand(&self) -> Option<&Value> {
        self.hand.as_ref()?.value.as_ref()
    }

    /// Whether something is over what is stated: a hand, or a live value.
    pub fn is_covered(&self) -> bool {
        self.in_hand().or(self.live.as_ref()).is_some()
    }

    /// Whether a gesture is open on it.
    pub fn is_held(&self) -> bool {
        self.hand.as_ref().is_some_and(|hand| hand.open)
    }

    /// Whether `writer` has a gesture open on it.
    pub fn is_held_by(&self, writer: Writer) -> bool {
        self.hand
            .as_ref()
            .is_some_and(|hand| hand.open && hand.writer == writer)
    }

    /// The bus that drives it.
    pub fn bus(&self) -> Option<i32> {
        self.bus
    }

    /// **The authority states a value**, asked or not and whatever is held.
    pub fn state(&mut self, value: Value) {
        self.stated = value;
    }

    /// **Something drives it, or nothing does.** From one bus to another the
    /// last reading is shown until the new one is read: what was heard, never
    /// the stated value for a moment.
    pub fn drive(&mut self, bus: Option<i32>) {
        if self.bus != bus {
            self.bus = bus;
            self.live = self.live.take().filter(|_| bus.is_some());
            self.settle();
        }
    }

    /// **A reading of its bus**: `mark` is where the source's readings stand
    /// now, and `passed` whether they have gone past an earlier mark, so the
    /// reading was made after it. Answers whether what is shown moved.
    pub fn read(&mut self, value: Value, mark: f64, passed: impl Fn(f64) -> bool) -> bool {
        if self.bus.is_none() {
            return false;
        }
        let before = self.shown().clone();
        self.live = Some(value);
        if self.is_answered() {
            let since = self.hand.as_mut().map(|h| *h.since.get_or_insert(mark));
            if since.is_some_and(passed) {
                self.hand = None;
            }
        }
        *self.shown() != before
    }

    /// **A writer opens a gesture.** One open by another ends first, and its
    /// end is reported before this one begins: the last to take it has it.
    pub fn take(&mut self, writer: Writer) -> Option<Report> {
        if self.is_held() && self.hand.as_ref().is_some_and(|h| h.writer == writer) {
            return None;
        }
        let ended = self.let_go();
        // what an earlier gesture left stays shown until this one writes
        let left = self.hand.take();
        self.hand = Some(Hand {
            writer,
            value: left.and_then(|h| h.value),
            open: true,
            begun: false,
            wrote: false,
            ending: false,
            since: None,
        });
        ended
    }

    /// **The writer holding it writes.** The first write of a declared
    /// parameter's gesture is preceded by its `begin`. Nothing while no gesture is open.
    pub fn step(&mut self, value: Value) -> Vec<Report> {
        let Some(hand) = self.hand.as_mut().filter(|h| h.open) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if !hand.begun {
            hand.begun = true;
            if self.acts {
                out.push(Report::Begin(hand.writer));
            }
        }
        hand.value = Some(value.clone());
        hand.wrote = true;
        out.push(Report::Value(value));
        out
    }

    /// **A value with no gesture around it** (a notch of the wheel, an arrow
    /// key): said alone, and the run of them is its authority's to join. In
    /// the hand of a writer that holds it, it is a step.
    pub fn nudge(&mut self, writer: Writer, value: Value) -> Vec<Report> {
        let mut out: Vec<Report> = self.take(writer).into_iter().collect();
        let Some(hand) = &mut self.hand else {
            return out;
        };
        if hand.begun {
            out.extend(self.step(value));
            return out;
        }
        hand.value = Some(value.clone());
        hand.wrote = true;
        out.push(Report::Value(value));
        out
    }

    /// The gesture's newest report went out under `stamp`.
    pub fn sent(&mut self, stamp: i64) {
        let Some(hand) = &mut self.hand else {
            return;
        };
        hand.ending = false;
        hand.since = None;
        let wrote = std::mem::take(&mut hand.wrote);
        if self.answers {
            let value = hand.value.clone().filter(|_| wrote);
            self.out.push_back((stamp, value));
        }
    }

    /// **The hand lets go.** Its value stays until the authority has
    /// answered; where it does not answer, it is stated.
    pub fn let_go(&mut self) -> Option<Report> {
        let hand = self.hand.as_mut().filter(|h| h.open)?;
        hand.open = false;
        hand.ending = hand.begun && self.acts;
        let ended = hand.ending.then_some(Report::End(hand.writer));
        self.settle();
        ended
    }

    /// **The authority answered every report up to `stamp`**, and took the
    /// value of the newest of them, unless something drives the parameter.
    /// What the answer states instead is stated after ([`Self::state`]).
    pub fn answered(&mut self, stamp: i64) {
        while self.out.front().is_some_and(|(sent, _)| *sent <= stamp) {
            if let Some((_, Some(value))) = self.out.pop_front()
                && self.bus.is_none()
            {
                self.stated = value;
            }
        }
        self.settle();
    }

    /// The reports out are forgotten: no answer to them is coming, so a
    /// closed gesture goes, and an open one waits for its next report's.
    pub fn forget(&mut self) {
        self.out.clear();
        self.hand = self.hand.take().filter(|hand| hand.open);
    }

    /// Whether the gesture is closed and its newest report answered.
    fn is_answered(&self) -> bool {
        self.answers
            && self.out.is_empty()
            && self.hand.as_ref().is_some_and(|h| !h.open && !h.ending)
    }

    /// Drops the hand's layer where nothing is left to wait for.
    fn settle(&mut self) {
        let Some(hand) = self.hand.as_ref().filter(|h| !h.open) else {
            return;
        };
        if !self.answers {
            if let Some(value) = hand.value.clone().filter(|_| self.bus.is_none()) {
                self.stated = value;
            }
            self.hand = None;
        } else if hand.value.is_none() || (self.is_answered() && self.live.is_none()) {
            self.hand = None;
        }
    }
}

/// **One report waiting in a queue**, by the parameter `K` it is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting<K> {
    /// A value of a continuous parameter.
    State(K),
    /// An act: of one parameter, or of the whole window (`None`), which is
    /// an act of every one.
    Act(Option<K>),
}

/// **Which reports of a queue, oldest first, are moot**: a value is, when a
/// newer one of the same parameter waits behind it with no act of that
/// parameter between. An act never is.
pub fn moot<K: Eq + Hash + Clone>(queue: &[Waiting<K>]) -> Vec<bool> {
    let mut newer: HashSet<K> = HashSet::new();
    let mut out: Vec<bool> = queue
        .iter()
        .rev()
        .map(|waiting| match waiting {
            Waiting::State(of) => !newer.insert(of.clone()),
            Waiting::Act(Some(of)) => {
                newer.remove(of);
                false
            }
            Waiting::Act(None) => {
                newer.clear();
                false
            }
        })
        .collect();
    out.reverse();
    out
}

/// [`moot`] over JSON, for a client's own queue: each report as
/// `{"state": id}`, a value of parameter `id`, or `{"act": id}`, an act of it
/// (`null` for one of the whole window). Answers the list of booleans; nothing
/// is moot in what cannot be read.
pub fn moot_json(queue: &str) -> String {
    let read = |item: &Value| match (item.get("state"), item.get("act")) {
        (Some(id), _) => id.as_i64().map_or(Waiting::Act(None), Waiting::State),
        (None, act) => Waiting::Act(act.and_then(Value::as_i64)),
    };
    let queue: Vec<Value> = serde_json::from_str(queue).unwrap_or_default();
    let waiting: Vec<Waiting<i64>> = queue.iter().map(read).collect();
    Value::from(moot(&waiting)).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **From one bus to another what was heard stays shown** until the new
    /// one is read, and with no bus what is stated is.
    #[test]
    fn a_change_of_bus_keeps_the_last_reading() {
        let mut p = Parameter::declared(Value::from(0.0), true);
        p.drive(Some(4));
        p.read(Value::from(0.5), 0.0, |_| true);
        p.drive(Some(9));
        assert_eq!(p.shown(), &Value::from(0.5));
        p.read(Value::from(-0.5), 1.0, |_| true);
        assert_eq!(p.shown(), &Value::from(-0.5));
        p.drive(None);
        assert_eq!(p.shown(), &Value::from(0.0));
    }
    use clausters_core::math::rng::Rng;
    use serde_json::json;
    use std::collections::VecDeque;

    fn held(stated: f64) -> Parameter {
        let mut p = Parameter::new(json!(stated), true);
        p.take(1);
        p
    }

    /// **An old answer writes under the hand**, and only the newest step's
    /// settles it.
    #[test]
    fn an_old_answer_writes_under_the_hand() {
        let mut p = held(0.0);
        p.step(json!(0.9));
        p.sent(1);
        p.step(json!(0.9));
        p.sent(2);
        p.let_go();
        p.answered(1);
        p.state(json!(0.5));
        assert_eq!(p.shown(), &json!(0.9), "the newest step is not answered");
        assert_eq!(p.stated(), &json!(0.5));
        p.answered(2);
        p.state(json!(0.5));
        assert_eq!(p.shown(), &json!(0.5));
    }

    /// An answer that says no value took the one reported.
    #[test]
    fn a_bare_answer_took_what_was_reported() {
        let mut p = held(0.0);
        p.step(json!(0.4));
        p.sent(1);
        p.let_go();
        p.answered(1);
        assert_eq!((p.shown(), p.in_hand()), (&json!(0.4), None));
    }

    /// A push nothing asked for does not move what the hand holds, and is
    /// what shows once it lets go and is answered.
    #[test]
    fn an_unasked_state_waits_under_the_hand() {
        let mut p = held(0.0);
        p.step(json!(0.9));
        p.sent(1);
        p.answered(0);
        p.state(json!(0.2));
        assert_eq!(p.shown(), &json!(0.9));
        p.answered(1);
        p.state(json!(0.3));
        assert_eq!(p.shown(), &json!(0.9), "the gesture is open");
        p.let_go();
        assert_eq!(p.shown(), &json!(0.3));
    }

    #[test]
    fn an_owner_that_does_not_answer_takes_what_the_hand_left() {
        let mut p = Parameter::new(json!(0.0), false);
        p.take(1);
        p.step(json!(0.9));
        p.sent(1);
        p.let_go();
        assert_eq!((p.stated(), p.in_hand()), (&json!(0.9), None));
        p.state(json!(0.4));
        assert_eq!(p.shown(), &json!(0.4));
    }

    #[test]
    fn a_press_that_changes_nothing_reports_nothing() {
        let mut p = held(0.3);
        assert_eq!(p.let_go(), None);
        assert_eq!(p.shown(), &json!(0.3));
    }

    #[test]
    fn the_last_writer_to_take_it_has_it() {
        let mut p = Parameter::declared(json!(0.0), true);
        p.take(1);
        assert_eq!(
            p.step(json!(1)),
            [Report::Begin(1), Report::Value(json!(1))]
        );
        assert_eq!(p.take(2), Some(Report::End(1)));
        assert_eq!(p.shown(), &json!(1), "until the other writes");
        assert_eq!(
            p.step(json!(2)),
            [Report::Begin(2), Report::Value(json!(2))]
        );
        assert_eq!(p.take(2), None, "it has it already");
        assert_eq!(p.let_go(), Some(Report::End(2)));
    }

    /// A wheel's notch says its value and nothing more, and over once it is
    /// sent.
    #[test]
    fn a_value_with_no_gesture_around_it_is_said_alone() {
        let mut p = Parameter::declared(json!(0.0), true);
        assert_eq!(p.nudge(1, json!(0.1)), [Report::Value(json!(0.1))]);
        p.sent(1);
        assert_eq!(p.let_go(), None, "no end to say");
        p.answered(1);
        assert_eq!((p.shown(), p.in_hand()), (&json!(0.1), None));
        p.take(2);
        p.step(json!(0.2));
        assert_eq!(
            p.nudge(1, json!(0.3)),
            [Report::End(2), Report::Value(json!(0.3))],
            "another writer's gesture ends first"
        );
    }

    /// Over a bus, the hand's value stands until a reading made after the
    /// answer: the one under way still carries the value before it.
    #[test]
    fn a_driven_parameter_waits_for_a_reading_newer_than_the_answer() {
        let mut p = Parameter::new(json!(0.5), true);
        p.drive(Some(7));
        assert_eq!(p.shown(), &json!(0.5), "no reading yet");
        let read = |p: &mut Parameter, v: f64, at: f64| p.read(json!(v), at, |m| at >= m + 2.0);
        assert!(read(&mut p, 0.1, 10.0));
        p.take(1);
        p.step(json!(0.9));
        p.sent(1);
        assert!(!read(&mut p, 0.2, 11.0), "under the hand");
        p.let_go();
        p.answered(1);
        assert!(!read(&mut p, 0.2, 12.0));
        assert!(!read(&mut p, 0.2, 13.0));
        assert!(read(&mut p, 0.3, 14.0));
        assert_eq!(p.shown(), &json!(0.3));
        assert_eq!(p.kept(), &json!(0.5), "the reading is not the parameter's");
        p.drive(None);
        assert_eq!(p.shown(), &json!(0.5));
    }

    #[test]
    fn what_was_out_is_forgotten_with_a_window_defined_again() {
        let mut p = held(0.0);
        p.step(json!(0.9));
        p.sent(1);
        p.forget();
        assert_eq!(p.shown(), &json!(0.9), "an open gesture goes on");
        p.let_go();
        assert_eq!(p.shown(), &json!(0.0), "with no report of its own");
        p.take(1);
        p.step(json!(0.8));
        p.sent(2);
        p.let_go();
        p.forget();
        assert_eq!(p.shown(), &json!(0.0));
    }

    #[test]
    fn a_value_is_moot_when_a_newer_one_waits_with_no_act_between() {
        use Waiting::{Act, State};
        let queue = [
            State('a'),
            State('b'),
            State('a'),
            Act(Some('a')),
            State('b'),
            State('a'),
            Act(None),
            State('a'),
            State('b'),
        ];
        assert_eq!(
            moot(&queue),
            [true, true, false, false, false, false, false, false, false]
        );
        assert_eq!(
            moot_json(r#"[{"state":5},{"act":6},{"state":5},{"act":null},{"state":5}]"#),
            "[true,false,false,false,false]"
        );
        assert_eq!(moot_json("not a list"), "[]");
    }

    /// A message from the host to the owner.
    #[derive(Clone, Debug)]
    enum Out {
        Begin,
        Value(i64, f64),
        End(i64),
    }

    /// What the owner sends back: what it states, and what it has answered.
    struct Back {
        state: Option<f64>,
        bus: Option<f64>,
        driven: Option<bool>,
        stamp: i64,
    }

    /// One random conversation: a host's parameter and its owner, with
    /// queues of random length between them in both directions.
    struct Run {
        rng: Rng,
        seed: u64,
        p: Parameter,
        stamp: i64,
        out: VecDeque<Out>,
        back: VecDeque<Back>,
        /// The owner's value, and what its bus carries while it drives.
        owner: f64,
        curve: Option<f64>,
        /// What the engine has taken of the owner's, a block behind it.
        bus: f64,
        clock: f64,
        acts: Vec<char>,
        heard: Vec<char>,
        last: Option<(i64, f64)>,
        arrived: Option<(i64, f64)>,
    }

    impl Run {
        fn value(&mut self) -> f64 {
            self.rng.next_below(8) as f64 / 8.0
        }

        fn chance(&mut self, one_in: u64) -> bool {
            self.rng.next_below(one_in) == 0
        }

        fn report(&mut self, reports: Vec<Report>) {
            for report in reports {
                self.stamp += 1;
                match report {
                    Report::Begin(_) => {
                        self.acts.push('b');
                        self.out.push_back(Out::Begin);
                    }
                    Report::Value(v) => {
                        let v = v.as_f64().unwrap();
                        self.last = Some((self.stamp, v));
                        self.out.push_back(Out::Value(self.stamp, v));
                    }
                    Report::End(_) => {
                        self.acts.push('e');
                        self.out.push_back(Out::End(self.stamp));
                    }
                }
                self.p.sent(self.stamp);
            }
        }

        fn host_acts(&mut self) {
            let (held, before) = (self.p.is_held(), self.p.shown().clone());
            match self.rng.next_below(6) {
                0 => {
                    let writer = 1 + self.rng.next_below(2) as i64;
                    let ended = self.p.take(writer);
                    self.report(ended.into_iter().collect());
                    // one that pressed and wrote nothing may have ended here
                    if !held {
                        assert_eq!(*self.p.shown(), before, "seed {}", self.seed);
                    }
                }
                1 => {
                    let ended = self.p.let_go();
                    self.report(ended.into_iter().collect());
                }
                _ => {
                    let v = self.value();
                    let reports = self.p.step(json!(v));
                    assert_eq!(held, !reports.is_empty());
                    self.report(reports);
                }
            }
        }

        fn say(&mut self, state: Option<f64>, driven: Option<bool>, stamp: i64) {
            let bus = self.curve;
            self.back.push_back(Back {
                state,
                bus,
                driven,
                stamp,
            });
        }

        /// The owner takes a turn: what waits, less what is moot, or an edit
        /// nobody here asked for.
        fn owner_acts(&mut self) {
            if self.chance(6) {
                self.owner = self.value();
                return self.say(Some(self.owner), None, 0);
            }
            if self.chance(12) {
                self.curve = match self.curve {
                    Some(_) => None,
                    None => Some(self.value()),
                };
                return self.say(None, Some(self.curve.is_some()), 0);
            }
            let some = self.rng.next_below(self.out.len() as u64 + 1) as usize;
            let turn: Vec<Out> = self.out.drain(..some).collect();
            let waiting: Vec<Waiting<()>> = turn
                .iter()
                .map(|m| match m {
                    Out::Value(..) => Waiting::State(()),
                    _ => Waiting::Act(Some(())),
                })
                .collect();
            for (message, moot) in turn.into_iter().zip(moot(&waiting)) {
                match message {
                    Out::Begin => self.heard.push('b'),
                    Out::End(stamp) => {
                        self.heard.push('e');
                        self.say(None, None, stamp);
                    }
                    Out::Value(..) if moot => {}
                    Out::Value(stamp, v) => {
                        self.arrived = Some((stamp, v));
                        if self.curve.is_some() {
                            // a hand over a curve is heard and not written
                            self.say(None, None, stamp);
                            continue;
                        }
                        self.owner = match self.rng.next_below(3) {
                            0 => v,
                            1 => v.min(0.5),
                            _ => self.owner,
                        };
                        // what was asked is said only where it is not what is
                        let state = (self.owner != v).then_some(self.owner);
                        self.say(state, None, stamp);
                    }
                }
            }
        }

        fn hear(&mut self) {
            let Some(back) = self.back.pop_front() else {
                return;
            };
            let (held, shown) = (self.p.is_held(), self.p.shown().clone());
            let written = self.p.in_hand().is_some();
            if let Some(driven) = back.driven {
                self.p.drive(driven.then_some(3));
                self.bus = back.bus.unwrap_or(self.bus);
            }
            self.p.answered(back.stamp);
            if let Some(v) = back.state {
                self.p.state(json!(v));
            }
            if held && written {
                assert_eq!(*self.p.shown(), shown, "seed {}", self.seed);
            }
        }

        fn tick(&mut self) {
            self.clock += 1.0;
            let (at, bus) = (self.clock, self.bus);
            if self.p.bus().is_some() {
                let (held, shown) = (self.p.is_held(), self.p.shown().clone());
                let written = self.p.in_hand().is_some();
                self.p.read(json!(bus), at, |m| at >= m + 2.0);
                if held && written {
                    assert_eq!(*self.p.shown(), shown, "seed {}", self.seed);
                }
            }
        }
    }

    /// **Both ends of the conversation, run at random**: whatever order the
    /// steps, the answers, the unasked states and the readings come in, no
    /// act is lost, the last value arrives, only the writer moves what a
    /// gesture holds, and at rest the view shows what its owner has.
    #[test]
    fn at_rest_a_view_shows_what_its_authority_has() {
        for seed in 1..=2000 {
            let mut run = Run {
                rng: Rng::from_seed(seed),
                seed,
                p: Parameter::declared(json!(0.0), true),
                stamp: 0,
                out: VecDeque::new(),
                back: VecDeque::new(),
                owner: 0.0,
                curve: None,
                bus: 0.0,
                clock: 0.0,
                acts: Vec::new(),
                heard: Vec::new(),
                last: None,
                arrived: None,
            };
            for _ in 0..120 {
                match run.rng.next_below(4) {
                    0 => run.host_acts(),
                    1 => run.owner_acts(),
                    2 => run.hear(),
                    _ => run.tick(),
                }
            }
            let ended = run.p.let_go();
            run.report(ended.into_iter().collect());
            while !run.out.is_empty() || !run.back.is_empty() {
                run.owner_acts();
                run.hear();
            }
            for _ in 0..4 {
                run.tick();
            }
            let has = run.curve.unwrap_or(run.owner);
            assert_eq!(run.p.shown(), &json!(has), "seed {seed}");
            assert_eq!(run.acts, run.heard, "seed {seed}: an act was lost");
            assert_eq!(run.last, run.arrived, "seed {seed}: the last value");
            assert!(run.p.in_hand().is_none(), "seed {seed}");
        }
    }
}
