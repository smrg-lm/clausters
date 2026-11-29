//! **A window's own undo order**: what the `history` prop gives a GuiDef
//! instance that is not an application -- a panel of a synth's controls.
//!
//! A control bound to the server (`/gui_bind`) sends its value with the
//! script out of the loop, so the script cannot keep what the hand did; the
//! host does, here, in the document crate's [`History`] -- one per window,
//! which is what keeps two instances independent. The rules are
//! `crates/clausters-apps/PLAN.md`'s `X26` and `docs/decisions.md`, "A live
//! parameter's undo writes the value it had":
//!
//! - **The target is the parameter, never the widget.** A server binding's
//!   address and prefix name it (`/node_set 1001 freq`), so two widgets bound
//!   to one control are one target, and a widget and its server control are
//!   never two. Any other control is its own target.
//! - **An entry holds the value the target showed when the gesture began and
//!   the one it left.** [`Panel::shown`] is what each control of the window
//!   shows as of the last settled change -- the def, a set, a read-back, an
//!   entry -- since by the time a value is delivered the element has already
//!   moved.
//! - **A gesture is one entry.** The run of values a hold, or a run of wheel
//!   or key steps on one control, delivers merges into one entry until the
//!   run closes: at a release, at the next press, at a walk and as the focus
//!   leaves a widget. A field's typing is one run from focus to blur, a press
//!   that moves its caret included. A command (a button) is never an entry.
//! - **A walk writes the stored value, absolute**, through the widget's
//!   ordinary delivery, whatever the parameter holds by then.
//! - **A lost target leaves the order**: a node's `/node_end`, or no widget of
//!   the window writing the target any more. Its entries are forgotten and
//!   walked past ([`History::forget`]).
//!
//! What another writer does -- a read-back, a script's `/gui_set` -- is no
//! entry: it only moves what [`Panel::shown`] says.

use std::collections::HashMap;

use clausters_core::wire::osc::OscType;
use clausters_document::Opaque;
use clausters_document::history::{History, StructureId};
use serde_json::{Value, json};

/// The undo order of one window that asked for one.
#[derive(Debug, Default)]
pub(crate) struct Panel {
    pub(crate) history: History,
    /// The targets the order has entries for, by their key.
    pub(crate) targets: HashMap<String, Target>,
    /// What each control of the window shows, as of the last settled change.
    pub(crate) shown: HashMap<i32, OscType>,
    /// The key of the target whose run is still open, merging what it
    /// delivers into its entry.
    pub(crate) open: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Target {
    pub(crate) structure: StructureId,
    /// The node a server binding writes, whose `/node_end` loses the target.
    pub(crate) node: Option<i32>,
}

/// What a walk writes: the value, and the widgets that write its target --
/// the first one delivers it, every one shows it.
pub(crate) struct Write {
    pub writers: Vec<i32>,
    pub value: OscType,
}

impl Panel {
    /// The structure that stands for target `key` in the order, minted the
    /// first time the target is edited.
    pub(crate) fn structure(&mut self, key: &str, node: Option<i32>) -> StructureId {
        if let Some(target) = self.targets.get(key) {
            return target.structure;
        }
        let structure = self.history.register("panel");
        self.targets
            .insert(key.to_string(), Target { structure, node });
        structure
    }

    /// Forgets target `key`: its entries are walked past from now on, and a
    /// later edit of the same key is a new target.
    pub(crate) fn lose(&mut self, key: &str) {
        if let Some(target) = self.targets.remove(key) {
            self.history.forget(target.structure);
        }
        if self.open.as_deref() == Some(key) {
            self.open = None;
        }
    }
}

/// A value as the order stores it, keeping its OSC type: a binding to
/// `/node_run` takes an int and refuses a float.
pub(crate) fn encode(value: &OscType) -> Opaque {
    Opaque(match value {
        OscType::Int(n) => json!({ "i": n }),
        OscType::Long(n) => json!({ "i": n }),
        OscType::Float(x) => json!({ "f": x }),
        OscType::Double(x) => json!({ "d": x }),
        OscType::String(s) => json!({ "s": s }),
        OscType::Bool(b) => json!({ "i": i32::from(*b) }),
        _ => Value::Null,
    })
}

pub(crate) fn decode(stored: &Opaque) -> Option<OscType> {
    let object = stored.0.as_object()?;
    let (tag, value) = object.iter().next()?;
    Some(match tag.as_str() {
        "i" => OscType::Int(value.as_i64()? as i32),
        "f" => OscType::Float(value.as_f64()? as f32),
        "d" => OscType::Double(value.as_f64()?),
        "s" => OscType::String(value.as_str()?.to_string()),
        _ => return None,
    })
}

pub(crate) fn same(a: &OscType, b: &OscType) -> bool {
    encode(a) == encode(b)
}
