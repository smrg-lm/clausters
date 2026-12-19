//! Widget bindings: a widget's value going somewhere without the script.
//!
//! `/gui_bind <id> "server" <addr> <prefix...>` makes a widget's value flow
//! **straight to the audio server** as the OSC message `addr prefix... value`,
//! with no round-trip through the script -- the same idea as a MIDI binding in
//! the server, where a control source is wired to a server-side destination
//! instead of being polled. A bound knob sends an `/node_set` (or any "friend":
//! `/bus_set`, `/node_setRange`, ...) to the audio server on every change; an unbound one
//! keeps emitting `/gui_event` back to the script. `/gui_bind <id>` with no
//! target removes the binding, restoring the event path.
//!
//! Two controls that show one value share a **parameter**
//! (`host::parameters`), which is bound as a widget is; a binding to another
//! widget's prop is what that replaces.
//!
//! The destination is named with a leading keyword so the message shape can
//! keep growing (binding to the script with a transform, say) without changing
//! the protocol.

use clausters_core::wire::osc::{OscMessage, OscType};
use serde_json::Value;

/// The destination keyword selecting the audio server (see the module docs for
/// why it is spelled out in the wire form).
pub const DEST_SERVER: &str = "server";

/// Where a bound widget's value goes: the audio server's OSC `addr` and the
/// fixed `prefix` arguments that precede the value (e.g. `/node_set` with
/// prefix `[node, "cutoff"]`). On a change the host sends
/// `addr prefix... value`.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub addr: String,
    pub prefix: Vec<OscType>,
}

impl Binding {
    /// Parses a `/gui_bind` target tail: `"server" <addr> <prefix...>`. The
    /// leading keyword names the destination; the address must be an OSC path
    /// (starting with `/`) and the remaining arguments are the fixed prefix
    /// (any OSC primitives, kept verbatim so their int/float type survives).
    pub fn parse(target: &[OscType]) -> Result<Binding, String> {
        match target.first() {
            Some(OscType::String(dest)) if dest == DEST_SERVER => {}
            Some(OscType::String(other)) => {
                return Err(format!(
                    "unknown binding destination {other:?} (\"{DEST_SERVER}\")"
                ));
            }
            _ => {
                return Err(format!(
                    "binding target must start with a destination keyword (\"{DEST_SERVER}\")"
                ));
            }
        }
        match target.get(1) {
            Some(OscType::String(s)) if s.starts_with('/') => Ok(Binding {
                addr: s.clone(),
                prefix: target[2..].to_vec(),
            }),
            _ => Err("binding needs an OSC address (e.g. \"/node_set\")".into()),
        }
    }

    /// Builds a binding from a GuiDef inline `bind` array -- the declarative
    /// equivalent of a `/gui_bind`, so a **saved GuiDef carries its own
    /// bindings** (the standalone path) and a live script can bind without a
    /// separate `/gui_bind`.
    ///
    /// Two forms: `["server", "/node_set", 1000, "freq"]`, and the bare
    /// address-first `["/node_set", 1000, "freq"]`, the same with the keyword
    /// left out (the form the prop shipped with). The int/float distinction of
    /// the prefix is kept.
    pub fn from_json(items: &[Value]) -> Result<Binding, String> {
        let items = match items.first().and_then(Value::as_str) {
            Some(DEST_SERVER) => &items[1..],
            _ => items,
        };
        let addr = match items.first() {
            Some(Value::String(s)) if s.starts_with('/') => s.clone(),
            _ => return Err("`bind` needs an OSC address first (e.g. \"/node_set\")".into()),
        };
        let prefix = items[1..].iter().filter_map(json_to_osc).collect();
        Ok(Binding { addr, prefix })
    }

    /// The OSC message it forwards `value` as: `addr prefix... value`.
    pub fn message(&self, value: OscType) -> OscMessage {
        self.message_args(vec![value])
    }

    /// [`message`](Self::message) for a **flat list** of values (an editor's
    /// edit-back payload, e.g. a breakpoint list or a `/buffer_getRange.reply`
    /// region): `addr prefix... values...` -- the widget-value forward generalized
    /// to more than one argument.
    pub fn message_args(&self, mut values: Vec<OscType>) -> OscMessage {
        let mut args = self.prefix.clone();
        args.append(&mut values);
        OscMessage {
            addr: self.addr.clone(),
            args,
        }
    }
}

/// One JSON value as an OSC primitive a binding sends, in its prefix or as the
/// value, keeping integers and floats apart.
pub(crate) fn json_to_osc(v: &Value) -> Option<OscType> {
    match v {
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(OscType::Int(n.as_i64()? as i32)),
        Value::Number(n) => Some(OscType::Float(n.as_f64()? as f32)),
        Value::String(s) => Some(OscType::String(s.clone())),
        Value::Bool(b) => Some(OscType::Int(*b as i32)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_server_binding_and_builds_the_message() {
        let target = vec![
            OscType::String("server".into()),
            OscType::String("/node_set".into()),
            OscType::Int(1000),
            OscType::String("cutoff".into()),
        ];
        let b = Binding::parse(&target).unwrap();
        assert_eq!(b.addr, "/node_set");
        assert_eq!(
            b.prefix,
            [OscType::Int(1000), OscType::String("cutoff".into())]
        );
        // The widget's value is appended after the fixed prefix.
        let msg = b.message(OscType::Float(800.0));
        assert_eq!(msg.addr, "/node_set");
        assert_eq!(
            msg.args,
            vec![
                OscType::Int(1000),
                OscType::String("cutoff".into()),
                OscType::Float(800.0)
            ]
        );
    }

    #[test]
    fn rejects_unknown_destination_and_a_non_address() {
        let bad_dest = vec![
            OscType::String("widget".into()),
            OscType::Int(20),
            OscType::String("index".into()),
        ];
        assert!(Binding::parse(&bad_dest).is_err());
        // The address must be present and look like an OSC path.
        let missing = vec![OscType::String("server".into()), OscType::Int(5)];
        assert!(Binding::parse(&missing).is_err());
        let not_path = vec![
            OscType::String("server".into()),
            OscType::String("n_set".into()),
        ];
        assert!(Binding::parse(&not_path).is_err());
        // An empty target (the unbind case) is handled by the host, not here.
        assert!(Binding::parse(&[]).is_err());
    }

    #[test]
    fn from_json_builds_an_inline_binding_keeping_int_float() {
        let items = vec![
            Value::from("/node_set"),
            Value::from(1000),
            Value::from("freq"),
        ];
        let b = Binding::from_json(&items).unwrap();
        assert_eq!(b.addr, "/node_set");
        assert_eq!(
            b.prefix,
            [OscType::Int(1000), OscType::String("freq".into())]
        );
        // A value rides as a float; the node id stayed an int.
        assert_eq!(
            b.message(OscType::Float(440.0)).args,
            vec![
                OscType::Int(1000),
                OscType::String("freq".into()),
                OscType::Float(440.0)
            ]
        );
        // The address must look like an OSC path.
        assert!(Binding::from_json(&[Value::from("n_set")]).is_err());
        // The keyword form means the same thing as the bare address.
        let spelled = Binding::from_json(&[
            Value::from("server"),
            Value::from("/node_set"),
            Value::from(1000),
            Value::from("freq"),
        ])
        .unwrap();
        assert_eq!(spelled, b);
    }

    #[test]
    fn message_args_forwards_a_flat_list_after_the_prefix() {
        // The edit-back forward: a bound envelope editor sends its whole flat
        // breakpoint list after the fixed prefix, ints kept int.
        let target = vec![
            OscType::String("server".into()),
            OscType::String("/node_setRange".into()),
            OscType::Int(1000),
            OscType::String("env".into()),
        ];
        let b = Binding::parse(&target).unwrap();
        let msg = b.message_args(vec![
            OscType::Float(0.0),
            OscType::Float(1.0),
            OscType::Int(5),
            OscType::Float(-4.0),
        ]);
        assert_eq!(msg.addr, "/node_setRange");
        assert_eq!(
            msg.args,
            vec![
                OscType::Int(1000),
                OscType::String("env".into()),
                OscType::Float(0.0),
                OscType::Float(1.0),
                OscType::Int(5),
                OscType::Float(-4.0),
            ]
        );
    }

    #[test]
    fn a_prefix_is_optional() {
        // e.g. /bus_set wired with the bus in the prefix would carry it, but a bare
        // address with no prefix is valid too: the value is the only argument.
        let target = vec![
            OscType::String("server".into()),
            OscType::String("/bus_set".into()),
            OscType::Int(3),
        ];
        let b = Binding::parse(&target).unwrap();
        assert_eq!(b.prefix, [OscType::Int(3)]);
        assert_eq!(
            b.message(OscType::Float(0.5)).args,
            vec![OscType::Int(3), OscType::Float(0.5)]
        );
    }

    /// A `toggle` bound to `/node_run` is a play/stop switch -- the shape a bundle
    /// with several instruments on one page needs. It only works because the
    /// forwarded value keeps its **type**: `/node_run` takes `(nodeID, flag)` as
    /// ints and refuses a float, and a toggle's value is an int
    /// ([`WidgetKind::event_value`](super::widget::WidgetKind::event_value)).
    #[test]
    fn a_toggle_bound_to_n_run_forwards_ints() {
        let b = Binding::from_json(&[Value::from("/node_run"), Value::from(1000)]).unwrap();
        assert_eq!(
            b.message(OscType::Int(0)).args,
            vec![OscType::Int(1000), OscType::Int(0)],
            "the node id and the flag both stay ints"
        );
        assert_eq!(
            b.message(OscType::Int(1)).args,
            vec![OscType::Int(1000), OscType::Int(1)]
        );
    }
}
