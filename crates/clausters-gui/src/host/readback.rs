//! **A binding read back**: a widget bound to a node's control moves when the
//! control changes from anywhere else.
//!
//! A `/gui_bind` to the server runs one way -- the widget writes, the script
//! is not in the loop. What comes back runs the same way without one: the host
//! asks the server for what each binding writes, with the binding's **read
//! form**, and the server answers with the very message the binding would
//! send. `/synth_get node control` answers `/node_set node control value`;
//! `/synth_getText node control` answers `/node_setText node control text`. So
//! a reply is matched to its widgets by the one rule a binding already is:
//! the address and the prefix, and the value after them.
//!
//! The host asks; it is not told. The server's answer is its mirror of the
//! node, which a `/node_set` from any client, an edit in a plugin's own window
//! and a loaded state all update -- so one question covers every way a value
//! changes. A control mapped to a control bus is answered with what the bus
//! carries, so a widget bound to it follows the bus.
//!
//! A node is read only once the server has said it is there -- a
//! `/node_query`, which answers a node that is not with a state rather than a
//! failure -- and no longer after its `/node_end`, so a window bound to a node
//! not made yet, or freed, asks nothing that fails.
//!
//! **A binding names one value, and every control bound to it is a view of
//! that.** What one of them writes is stated to the others as it goes out, in
//! whatever window they are, and what the server answers is stated to all.
//!
//! An answer states the widget's value like anything else that has it
//! ([`super::parameters`]), so it waits under a hand on the control, or a
//! field being typed in. **One made before the last write is passed over**:
//! it says what that write replaced ([`Questions`]). A value that is already
//! what the widget shows changes nothing and draws nothing.
//!
//! Both fronts ask at the same period ([`READ_BACK_MS`]) and hand the replies
//! here; the rule is written once.

use super::bind::Binding;
use super::*;
use std::collections::{BTreeMap, HashMap, VecDeque};

/// How often the bound widgets of the open windows are read back, in
/// milliseconds: often enough that a value moved elsewhere follows within a
/// glance, seldom enough that a window of a hundred controls is a few small
/// messages a second.
pub const READ_BACK_MS: u32 = 200;

/// The most controls one read asks for, so a page of a large plugin is a
/// few datagrams and never one that does not fit.
const READ_BATCH: usize = 32;

/// **The read form of a binding**: the address that asks the server for
/// what a binding to `addr` writes, answered with a message to `addr` itself.
/// `None` for an address that has none -- a binding to a bus, a range, a
/// command -- which is not read back.
pub fn read_form(addr: &str) -> Option<&'static str> {
    match addr {
        "/node_set" => Some("/synth_get"),
        "/node_setText" => Some("/synth_getText"),
        _ => None,
    }
}

/// What a question is of: the address a binding writes, the node, the
/// control.
type Target = (String, i32, String);

/// A control as a key, by its name or its number.
fn named(control: &OscType) -> String {
    match control {
        OscType::String(name) => name.clone(),
        other => format!("{other:?}"),
    }
}

/// **The questions of the read-back that are out**, in the order they were
/// asked, and when each control was last written from here: an answer carries
/// neither, and one made before a write says what the write replaced.
#[derive(Debug, Default)]
pub struct Questions {
    /// Counts every question and every write.
    now: u64,
    out: HashMap<Target, VecDeque<u64>>,
    written: HashMap<Target, u64>,
}

impl Questions {
    /// How many passes a question waits for its answer before it is taken as
    /// lost, which a datagram can be.
    const PASSES: usize = 3;

    fn asked(&mut self, target: Target) {
        self.now += 1;
        let out = self.out.entry(target).or_default();
        out.push_back(self.now);
        if out.len() > Self::PASSES {
            out.pop_front();
        }
    }

    /// A binding to `addr` wrote what `prefix` names.
    pub(super) fn wrote(&mut self, addr: &str, prefix: &[OscType]) {
        if read_form(addr).is_none() {
            return;
        }
        if let [OscType::Int(node), control] = prefix {
            self.now += 1;
            self.written
                .insert((addr.to_string(), *node, named(control)), self.now);
        }
    }

    /// An answer about `target` came: whether it says what is there now.
    fn answered(&mut self, target: &Target) -> bool {
        let asked = self.out.get_mut(target).and_then(VecDeque::pop_front);
        match (asked, self.written.get(target)) {
            (Some(asked), Some(written)) => asked > *written,
            _ => true,
        }
    }

    /// Node `node` ended: nothing of it is asked or written any more.
    fn ended(&mut self, node: i32) {
        self.out.retain(|(_, of, _), _| *of != node);
        self.written.retain(|(_, of, _), _| *of != node);
    }
}

impl Host {
    /// Whether some widget of the windows open in a front (`open`, their
    /// ids) has a binding that is read back -- what makes the front keep
    /// asking.
    pub fn reads_back(&self, open: &[i32]) -> bool {
        self.read_backs_in(open).next().is_some()
    }

    /// [`read_backs`](Self::read_backs) of the windows in `open` only: a
    /// window the user closed keeps its def in the host until its owner frees
    /// it, and is read back by nobody meanwhile.
    fn read_backs_in<'a>(
        &'a self,
        open: &'a [i32],
    ) -> impl Iterator<Item = (i32, &'static str, i32, &'a OscType)> {
        self.read_backs().filter(move |(id, ..)| {
            let shown = |id: i32| {
                self.registry
                    .root_of(id)
                    .is_some_and(|root| open.contains(&root))
            };
            match self.parameters.declared(*id) {
                Some(declared) => declared.views.iter().any(|(view, _)| shown(*view)),
                None => shown(*id),
            }
        })
    }

    /// The bindings that are read back, as `(widget, read form, node,
    /// control)`, for the widgets that exist and show a value: a button
    /// sends one and shows none, so nothing asks for it.
    fn read_backs(&self) -> impl Iterator<Item = (i32, &'static str, i32, &OscType)> {
        self.bindings.iter().filter_map(|(id, binding)| {
            let [OscType::Int(node), control] = binding.prefix.as_slice() else {
                return None;
            };
            let read = read_form(&binding.addr)?;
            let record = self.registry.get(*id)?;
            (record.kind != "button").then_some((*id, read, *node, control))
        })
    }

    /// **The questions one read-back pass asks** for the windows in `open`:
    /// per read form and node, the controls its bindings write, each once, in
    /// batches.
    pub fn read_back_asks(&mut self, open: &[i32]) -> Vec<OscMessage> {
        let mut asked: BTreeMap<(&'static str, i32), Vec<OscType>> = BTreeMap::new();
        let mut questions = Vec::new();
        // In widget order, so a pass asks the same questions in the same
        // order whatever order the bindings were made in.
        let mut bound: Vec<_> = self.read_backs_in(open).collect();
        bound.sort_by_key(|(id, ..)| *id);
        for (_, read, node, control) in bound {
            let controls = asked.entry((read, node)).or_default();
            if !controls.contains(control) {
                controls.push(control.clone());
            }
        }
        let mut out = Vec::new();
        let mut confirming = Vec::new();
        for ((read, node), controls) in asked {
            // A node not yet known to be there is asked about first, with the
            // query that answers its absence as a state: a binding made
            // before its node (a bundle's window, defined before its nodes
            // are sent) is not read into a failure.
            if !self.read_live.contains(&node) {
                if !confirming.contains(&node) {
                    confirming.push(node);
                    out.push(OscMessage {
                        addr: "/node_query".into(),
                        args: vec![OscType::Int(node)],
                    });
                }
                continue;
            }
            let writes = match read {
                "/synth_get" => "/node_set",
                _ => "/node_setText",
            };
            questions.extend(
                controls
                    .iter()
                    .map(|control| (writes.to_string(), node, named(control))),
            );
            for batch in controls.chunks(READ_BATCH) {
                let mut args = vec![OscType::Int(node)];
                args.extend_from_slice(batch);
                out.push(OscMessage {
                    addr: read.into(),
                    args,
                });
            }
        }
        for target in questions {
            self.questions.asked(target);
        }
        out
    }

    /// **Applies one reply of the server to the widgets bound to what it
    /// names**: what the server has is stated. Answers the windows to
    /// repaint, or `None` when the message is not the answer to a read-back.
    pub fn read_back(&mut self, msg: &OscMessage) -> Option<Vec<i32>> {
        self.read_presence(msg);
        read_form(&msg.addr)?;
        let [OscType::Int(node), pairs @ ..] = msg.args.as_slice() else {
            return Some(Vec::new());
        };
        let mut effects = Vec::new();
        for [control, value] in pairs.as_chunks::<2>().0 {
            if !self
                .questions
                .answered(&(msg.addr.clone(), *node, named(control)))
            {
                continue;
            }
            let of = Binding {
                addr: msg.addr.clone(),
                prefix: vec![OscType::Int(*node), control.clone()],
            };
            self.server_has(&of, value, None, &mut effects);
        }
        let mut windows: Vec<i32> = effects
            .into_iter()
            .filter_map(|e| match e {
                HostEffect::Redraw(root)
                | HostEffect::RedrawLive(root)
                | HostEffect::RedrawParts(root) => Some(root),
                _ => None,
            })
            .collect();
        windows.sort_unstable();
        windows.dedup();
        Some(windows)
    }

    /// **What the binding `of` writes is at `value`**, as the server says or
    /// as a control just wrote: stated to every control and parameter bound
    /// to it but `but`, each in its own terms, under whatever is over it. A
    /// binding so names one value, however many controls show it.
    fn server_has(
        &mut self,
        of: &Binding,
        value: &OscType,
        but: Option<i32>,
        effects: &mut Vec<HostEffect>,
    ) {
        let mut bound: Vec<i32> = self
            .bindings
            .iter()
            .filter(|(id, binding)| Some(**id) != but && *binding == of)
            .map(|(id, _)| *id)
            .collect();
        bound.sort_unstable();
        for id in bound {
            if self.shows(id, value) {
                continue;
            }
            if let Some(prop) = self.read_back_prop(id, value) {
                self.set_props(id, vec![prop], effects);
            }
        }
    }

    /// **Widget `widget` wrote `value` through its binding**: the other
    /// controls of the same thing show it without waiting for the server to
    /// be read. A text is left to the server, which writes it its own way.
    pub(crate) fn bound_wrote(
        &mut self,
        widget: i32,
        value: &OscType,
        effects: &mut Vec<HostEffect>,
    ) {
        let writer = self.value_id(widget);
        if number(value).is_some()
            && let Some(of) = self.bindings.get(&writer).cloned()
        {
            self.server_has(&of, value, Some(writer), effects);
        }
    }

    /// **Whether a node is there to be read**, from what the server says of
    /// it: a `/node_query.reply` (absent is `isGroup` -1) or its `/node_end`.
    /// Only nodes some binding reads are kept, and the message goes on to
    /// whoever else reads it.
    fn read_presence(&mut self, msg: &OscMessage) {
        let node = match msg.args.first() {
            Some(OscType::Int(node)) => *node,
            _ => return,
        };
        match msg.addr.as_str() {
            "/node_query.reply" => {
                let there = !matches!(msg.args.get(4), Some(OscType::Int(-1)));
                let read = self.read_backs().any(|(_, _, bound, _)| bound == node);
                if there && read {
                    self.read_live.insert(node);
                } else {
                    self.read_live.remove(&node);
                }
            }
            "/node_end" => {
                self.read_live.remove(&node);
                self.questions.ended(node);
                self.panels_node_ended(node);
            }
            _ => {}
        }
    }

    /// Whether widget `id` already shows `value`, so reading it back would
    /// change nothing.
    fn shows(&self, id: i32, value: &OscType) -> bool {
        if self.parameters.declared(id).is_some() {
            let shown = self.parameters.shown(id);
            return match (number(value), value) {
                (Some(value), _) => shown
                    .and_then(Value::as_f64)
                    .is_some_and(|x| near(x, value)),
                (None, OscType::String(text)) => shown.and_then(Value::as_str) == Some(text),
                _ => false,
            };
        }
        let shown = self
            .registry
            .root_of(id)
            .and_then(|root| self.window_def(root))
            .and_then(|tree| tree.find(id))
            .and_then(|w| w.kind.event_value());
        match (shown, value) {
            (Some(OscType::String(a)), OscType::String(b)) => a == *b,
            (Some(shown), value) => match (number(&shown), number(value)) {
                (Some(a), Some(b)) => near(a, b),
                _ => false,
            },
            // A widget that reports no value (a label) shows what was last set
            // on it.
            (None, value) => self.read_back_prop(id, value).is_some_and(|(key, v)| {
                self.registry.get(id).and_then(|r| r.props.get(&key)) == Some(&v)
            }),
        }
    }

    /// The prop a read-back value sets on widget `id`: its `value`, which a
    /// control, a toggle (by its `on` and `off`), a text field and a choice
    /// over numbers all read -- or the `index` of a choice over its rows, or
    /// the `text` of a label, which reports nothing and so is bound only to be
    /// read back: a value shown as text. `None` for a button, which shows none.
    pub(crate) fn read_back_prop(&self, id: i32, value: &OscType) -> Option<(String, Value)> {
        let record = self.registry.get(id)?;
        if record.kind == "button" {
            return None;
        }
        let value = match value {
            OscType::String(text) => Value::from(text.clone()),
            other => Value::from(number(other)?),
        };
        let by_row = record.kind == "choice" && !record.props.contains_key("values");
        Some(if by_row {
            (
                "index".into(),
                Value::from(value.as_f64()?.round().max(0.0) as u64),
            )
        } else if record.kind == "label" {
            ("text".into(), value)
        } else {
            ("value".into(), value)
        })
    }
}

/// Whether two readings are of one value: the server's numbers are floats.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
}

/// An OSC number as `f64`.
fn number(v: &OscType) -> Option<f64> {
    match v {
        OscType::Int(n) => Some(f64::from(*n)),
        OscType::Long(n) => Some(*n as f64),
        OscType::Float(x) => Some(f64::from(*x)),
        OscType::Double(x) => Some(*x),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A window of a slider bound to a node's `freq`, a text field and a
    /// label bound to its text, and a choice of rows bound to its `mode`.
    fn host() -> Host {
        let mut host = Host::new();
        let tree = json!({"type": "window", "children": [
            {"id": 11, "type": "slider", "min": 20.0, "max": 2000.0, "value": 440.0,
             "bind": ["/node_set", 1000, "freq"]},
            {"id": 12, "type": "text", "value": "440 Hz",
             "bind": ["/node_setText", 1000, "freq"]},
            {"id": 13, "type": "choice", "options": ["a", "b", "c"],
             "bind": ["/node_set", 1000, "mode"]},
            {"id": 14, "type": "slider", "bind": ["/bus_set", 3]},
            {"id": 15, "type": "label", "text": "440 Hz",
             "bind": ["/node_setText", 1000, "freq"]},
        ]});
        host.define(1, serde_json::from_value::<GuiNode>(tree).unwrap());
        host
    }

    fn msg(addr: &str, args: Vec<OscType>) -> OscMessage {
        OscMessage {
            addr: addr.into(),
            args,
        }
    }

    fn prop(host: &Host, id: i32, key: &str) -> Value {
        host.registry.get(id).unwrap().props[key].clone()
    }

    /// A hand puts `value` on widget `id`, which a binding takes.
    fn hand(host: &mut Host, id: i32, key: &str, value: Value) {
        let tree = host.window_def_mut(1).unwrap();
        let el = tree.find_mut(id).unwrap().kind.as_element_mut().unwrap();
        assert!(el.set(key, &value));
        let written = host.hand_wrote(1, id, None).unwrap();
        host.hand_sent(id, written.about, None);
    }

    /// What widget `id` shows.
    fn shown(host: &Host, id: i32) -> Value {
        host.live_props(id)["value"].clone()
    }

    /// **A button is never read back**: it sends a value and shows none, so a
    /// gate or a trigger in a window bound to a node is asked about by nothing
    /// and set by nothing.
    #[test]
    fn a_button_is_not_read_back() {
        let mut host = Host::new();
        let tree = json!({"type": "window", "children": [
            {"id": 11, "type": "button", "bind": ["/node_set", 1000, "gate"]},
            {"id": 12, "type": "toggle", "bind": ["/node_set", 1000, "gate"]},
            {"id": 13, "type": "button", "bind": ["/node_set", 1000, "fire"]},
        ]});
        host.define(1, serde_json::from_value::<GuiNode>(tree).unwrap());
        host.read_live.insert(1000);
        let asks = host.read_back_asks(&[1]);
        let gate = OscType::String("gate".into());
        assert_eq!(
            asks,
            vec![msg("/synth_get", vec![OscType::Int(1000), gate])]
        );
        assert_eq!(host.read_back_prop(11, &OscType::Float(1.0)), None);
    }

    /// **One pass asks each node once per read form**, for every control
    /// bound to it, and nothing for a binding with no read form.
    #[test]
    fn a_pass_asks_for_what_the_bindings_write() {
        let mut host = host();
        let s = |t: &str| OscType::String(t.into());
        // Not known to be there: the node is asked about, not read.
        let query = msg("/node_query", vec![OscType::Int(1000)]);
        assert_eq!(host.read_back_asks(&[1]), std::slice::from_ref(&query));
        let absent = (0..5)
            .map(|i| OscType::Int(if i == 0 { 1000 } else { -1 }))
            .collect();
        assert_eq!(host.read_back(&msg("/node_query.reply", absent)), None);
        assert_eq!(
            host.read_back_asks(&[1]),
            [query],
            "absent: asked about again"
        );
        let there = vec![
            OscType::Int(1000),
            OscType::Int(0),
            OscType::Int(-1),
            OscType::Int(-1),
            OscType::Int(0),
        ];
        host.read_back(&msg("/node_query.reply", there));
        let asks = host.read_back_asks(&[1]);
        assert_eq!(
            asks,
            [
                msg("/synth_get", vec![OscType::Int(1000), s("freq"), s("mode")]),
                msg("/synth_getText", vec![OscType::Int(1000), s("freq")]),
            ]
        );
        assert!(host.reads_back(&[1]));
        assert!(
            !host.reads_back(&[]),
            "a window closed is read back by nobody"
        );
        host.read_back(&msg("/node_end", vec![OscType::Int(1000)]));
        assert_eq!(
            host.read_back_asks(&[1]).len(),
            1,
            "ended: asked about, not read"
        );
    }

    /// **The answer is the binding's own message**, and it states the value of
    /// the widgets bound to it: under a hand that holds one, and under a field
    /// being typed in, so it shows as the hand leaves.
    #[test]
    fn an_answer_states_its_widgets_under_a_hand() {
        let mut host = host();
        let s = |t: &str| OscType::String(t.into());
        let set = msg(
            "/node_set",
            vec![
                OscType::Int(1000),
                s("freq"),
                OscType::Float(880.0),
                s("mode"),
                OscType::Float(2.0),
            ],
        );
        host.parameters.hold(11);
        hand(&mut host, 11, "value", json!(500.0));
        assert_eq!(host.read_back(&set), Some(vec![1]));
        assert_eq!(shown(&host, 11), json!(500.0), "the hand's");
        assert_eq!(
            prop(&host, 13, "index"),
            json!(2),
            "a choice of rows: its index"
        );
        // what the hand left is what it wrote, until the server says
        host.hand_off(11);
        assert_eq!(shown(&host, 11), json!(500.0));
        assert_eq!(host.read_back(&set), Some(vec![1]));
        assert_eq!(shown(&host, 11), json!(880.0));
        assert_eq!(
            host.read_back(&set),
            Some(vec![]),
            "nothing changed, nothing drawn"
        );

        let text = msg(
            "/node_setText",
            vec![OscType::Int(1000), s("freq"), s("880 Hz")],
        );
        host.focused = Some((1, 12));
        hand(&mut host, 12, "value", json!("88"));
        host.read_back(&text);
        assert_eq!(shown(&host, 12), json!("88"), "being typed in");
        assert_eq!(
            prop(&host, 15, "text"),
            json!("880 Hz"),
            "a label: its text"
        );
        assert!(host.shows(15, &s("880 Hz")), "and it is not set again");
        host.clear_focus();
        host.read_back(&text);
        assert_eq!(shown(&host, 12), json!("880 Hz"));

        assert_eq!(host.read_back(&msg("/bus_set", vec![])), None);
    }
    /// **An answer made before a write says what the write replaced**, and is
    /// passed over; one lost on the way holds nothing up.
    #[test]
    fn an_answer_older_than_the_last_write_is_passed_over() {
        let mut host = host();
        let s = |t: &str| OscType::String(t.into());
        host.read_live.insert(1000);
        let freq = |v: f32| {
            let args = vec![OscType::Int(1000), s("freq"), OscType::Float(v)];
            msg("/node_set", args)
        };
        host.read_back_asks(&[1]);
        hand(&mut host, 11, "value", json!(500.0));
        host.forward(11, OscType::Float(500.0));
        host.read_back_asks(&[1]);
        host.read_back(&freq(440.0));
        assert_eq!(shown(&host, 11), json!(500.0), "asked before the write");
        host.read_back(&freq(500.0));
        host.read_back(&freq(600.0));
        assert_eq!(shown(&host, 11), json!(600.0));

        // the answer to the first is lost, and the write after it is not
        // waited on for ever
        host.read_back_asks(&[1]);
        host.forward(11, OscType::Float(600.0));
        for pass in 0..4 {
            host.read_back_asks(&[1]);
            host.read_back(&freq(700.0 + pass as f32));
        }
        assert_eq!(shown(&host, 11), json!(703.0));
    }
}
