//! **The server's replies, read once**: a node's record, the node tree, a
//! def's control surface, a UGen kind and the buffer list, taken apart from
//! the arguments of their replies into records, for the GUI host and both
//! clients.
//!
//! What each reply carries, field by field, is the server's
//! (`CmdTranslator`); what is read here is what a reader makes of it. The
//! nesting of a tree gives each entry its parent, its siblings and a group's
//! head and tail, so every entry of a tree is as complete as the record
//! `/node_query` answers. A resource that is not there is a record with
//! `exists` false, never an error.
//!
//! **A short reply is refused**, with one exception: a def's control may end
//! after its step, where a server that knew fewer of a control's fields
//! stops, and what the reply did not reach is then absent.
//!
//! [`answer`] is the same reading over JSON, the door a client calls through
//! the C ABI or the wasm module: a number JSON cannot write (a NaN, an
//! infinity) crosses as its JavaScript spelling, `"NaN"`, `"Infinity"` or
//! `"-Infinity"`, both ways.

use serde::{Serialize, Serializer};
use serde_json::{Value, json};

use crate::wire::osc::OscType;

/// A control of a synth, named in a reply by its name, or by its index where
/// the server has no name for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ControlKey {
    Name(String),
    Index(i32),
}

/// One live `/node_map` or `/node_mapAudio` binding: the control follows the
/// bus.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodeMap {
    pub control: i32,
    pub bus: i32,
    pub audio: bool,
}

/// **A node at one moment**, a synth or a group. A group carries its `head`
/// and `tail` (`-1` when it is empty), its `name` (empty when it has none) and
/// the two modes it runs under; a synth its `defname`, its `controls` in the
/// order the reply lists them, its `maps` and the bus lists the server infers
/// (`"-"` when none). A node that is gone has `exists` false and nothing else.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodeInfo {
    pub id: i32,
    pub parent: i32,
    pub prev: i32,
    pub next: i32,
    pub is_group: bool,
    pub exists: bool,
    pub head: i32,
    pub tail: i32,
    pub name: String,
    /// The server keeps its children in the order the buses imply.
    pub auto_order: bool,
    /// Its order is the client's, said to be the signal's.
    pub compensated: bool,
    pub parallel: bool,
    pub defname: String,
    #[serde(serialize_with = "pairs")]
    pub controls: Vec<(ControlKey, f64)>,
    pub maps: Vec<NodeMap>,
    pub reads: String,
    pub writes: String,
}

impl NodeInfo {
    /// The record of node `id` with nothing known about it yet.
    pub fn new(id: i32) -> NodeInfo {
        NodeInfo {
            id,
            parent: -1,
            prev: -1,
            next: -1,
            is_group: false,
            exists: true,
            head: -1,
            tail: -1,
            name: String::new(),
            auto_order: false,
            compensated: false,
            parallel: false,
            defname: String::new(),
            controls: Vec::new(),
            maps: Vec::new(),
            reads: "-".into(),
            writes: "-".into(),
        }
    }

    /// A group's `/group_sortMode`, as the server says it.
    fn sort_mode(&mut self, mode: i32) {
        self.auto_order = mode == 1;
        self.compensated = mode == 2;
    }
}

/// The node tree from one group down: the group's record and its children.
/// The queried group is the root, and its own `parent`, `prev` and `next` are
/// unknown (`-1`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tree {
    pub info: NodeInfo,
    pub children: Vec<Tree>,
}

/// One inner target of a graph def's surface port, its scaling included.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PortTarget {
    pub member: i32,
    pub control: String,
    #[serde(serialize_with = "number")]
    pub mul: f64,
    #[serde(serialize_with = "number")]
    pub add: f64,
}

/// **One entry of a def's control surface**: its name, default and the
/// control type it was declared with, and how it is drawn -- a range (none
/// where `min` equals `max` on the wire), a step (none when continuous), a
/// warp, a unit -- with a plugin parameter's label, group, flags and step
/// labels, what it is of an equalizer's band, and a graph port's targets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ControlInfo {
    pub name: String,
    #[serde(serialize_with = "number")]
    pub default: f64,
    pub rate: String,
    #[serde(serialize_with = "maybe_number")]
    pub min: Option<f64>,
    #[serde(serialize_with = "maybe_number")]
    pub max: Option<f64>,
    #[serde(serialize_with = "maybe_number")]
    pub step: Option<f64>,
    pub warp: Option<String>,
    pub unit: Option<String>,
    pub label: Option<String>,
    pub group: String,
    pub flags: i32,
    pub labels: Vec<String>,
    pub band: Option<String>,
    pub targets: Vec<PortTarget>,
}

/// A def the server holds: its name, its family and its control surface. One
/// it does not hold has an empty family, no controls and `exists` false.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DefInfo {
    pub name: String,
    pub family: String,
    pub controls: Vec<ControlInfo>,
    pub exists: bool,
    /// **The def read as a plugin is** (`plugin_catalog::DefEntry`): the
    /// channels of audio it reads and writes, what it is and what it does.
    /// Zero and empty from a server that does not say.
    pub inputs: i32,
    pub outputs: i32,
    pub kind: String,
    pub tags: Vec<String>,
    /// Its second input of audio, where it has one.
    pub sidechain: Option<crate::graphs::plugin_catalog::Sidechain>,
    /// How many channels it says its gain reduction for, on the control buses
    /// its `reduction` control names; zero for a def that says none.
    pub reduction: i32,
}

/// A buffer slot: its shape, or `exists` false (and no frames) when nothing
/// is in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BufferInfo {
    pub bufnum: i32,
    pub frames: i64,
    pub channels: i32,
    #[serde(serialize_with = "number")]
    pub sample_rate: f64,
    pub exists: bool,
}

/// One named input slot of a UGen kind, in wire order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UgenInput {
    pub name: String,
    #[serde(serialize_with = "number")]
    pub default: f64,
}

/// A UGen kind as the server's catalog has it: its arity (`-1` when
/// variadic), its rates, and the compiler's classification of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UgenInfo {
    pub name: String,
    pub arity: i32,
    pub default_rate: String,
    pub rates: Vec<String>,
    pub exec: String,
    pub bus: String,
    pub needs_path: bool,
    pub op_family: String,
    pub spectral: String,
    pub inputs: Vec<UgenInput>,
}

/// A reply's arguments, read in order.
struct Reader<'a> {
    args: &'a [OscType],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(args: &'a [OscType]) -> Self {
        Reader { args, at: 0 }
    }

    fn at_end(&self) -> bool {
        self.at >= self.args.len()
    }

    fn next(&mut self) -> Result<&'a OscType, String> {
        let arg = self
            .args
            .get(self.at)
            .ok_or_else(|| format!("the reply ended before argument {}", self.at))?;
        self.at += 1;
        Ok(arg)
    }

    fn refused(&self, what: &str) -> String {
        format!("argument {} is not {what}", self.at - 1)
    }

    fn float(&mut self) -> Result<f64, String> {
        Ok(match self.next()? {
            OscType::Float(x) => *x as f64,
            OscType::Double(x) => *x,
            OscType::Int(n) => *n as f64,
            OscType::Long(n) => *n as f64,
            OscType::Bool(b) => *b as i32 as f64,
            OscType::String(s) => spelled(s).ok_or_else(|| self.refused("a number"))?,
            _ => return Err(self.refused("a number")),
        })
    }

    fn long(&mut self) -> Result<i64, String> {
        Ok(match self.next()? {
            OscType::Int(n) => *n as i64,
            OscType::Long(n) => *n,
            OscType::Float(x) => *x as i64,
            OscType::Double(x) => *x as i64,
            OscType::Bool(b) => *b as i64,
            _ => return Err(self.refused("an integer")),
        })
    }

    fn int(&mut self) -> Result<i32, String> {
        self.long().map(|n| n as i32)
    }

    fn flag(&mut self) -> Result<bool, String> {
        self.long().map(|n| n != 0)
    }

    fn text(&mut self) -> Result<String, String> {
        Ok(match self.next()? {
            OscType::String(s) => s.clone(),
            OscType::Int(n) => n.to_string(),
            OscType::Long(n) => n.to_string(),
            _ => return Err(self.refused("a string")),
        })
    }

    fn key(&mut self) -> Result<ControlKey, String> {
        Ok(match self.next()? {
            OscType::String(s) => ControlKey::Name(s.clone()),
            OscType::Int(n) => ControlKey::Index(*n),
            OscType::Long(n) => ControlKey::Index(*n as i32),
            OscType::Float(x) => ControlKey::Index(*x as i32),
            OscType::Double(x) => ControlKey::Index(*x as i32),
            _ => return Err(self.refused("a control's name or index")),
        })
    }

    /// `count` then `(name|index, value)` pairs.
    fn controls(&mut self) -> Result<Vec<(ControlKey, f64)>, String> {
        let count = self.int()?.max(0);
        (0..count)
            .map(|_| Ok((self.key()?, self.float()?)))
            .collect()
    }

    /// `count` then `(control, bus, audio)` triples.
    fn maps(&mut self) -> Result<Vec<NodeMap>, String> {
        let count = self.int()?.max(0);
        (0..count)
            .map(|_| {
                Ok(NodeMap {
                    control: self.int()?,
                    bus: self.int()?,
                    audio: self.flag()?,
                })
            })
            .collect()
    }
}

/// `"NaN"`, `"Infinity"` and `"-Infinity"`: the numbers JSON cannot write, as
/// JavaScript spells them.
fn spelled(s: &str) -> Option<f64> {
    match s {
        "NaN" => Some(f64::NAN),
        "Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        _ => None,
    }
}

/// **`/node_query.reply`**: one node's record. A kind of `-1` is how the
/// server says the node is not there.
pub fn node_info(args: &[OscType]) -> Result<NodeInfo, String> {
    let mut r = Reader::new(args);
    let mut info = NodeInfo::new(r.int()?);
    let (parent, prev, next, kind) = (r.int()?, r.int()?, r.int()?, r.int()?);
    if kind < 0 {
        info.exists = false;
        return Ok(info);
    }
    (info.parent, info.prev, info.next) = (parent, prev, next);
    if kind == 1 {
        info.is_group = true;
        info.head = r.int()?;
        info.tail = r.int()?;
        info.name = r.text()?;
        info.sort_mode(r.int()?);
        info.parallel = r.flag()?;
        return Ok(info);
    }
    info.defname = r.text()?;
    info.controls = r.controls()?;
    info.maps = r.maps()?;
    info.reads = r.text()?;
    info.writes = r.text()?;
    Ok(info)
}

/// **`/group_queryTree.reply`**: the tree from the queried group down.
///
/// The reply is a detail level, the queried group, its child count and its
/// name -- and at detail 2 its two modes -- then each entry depth-first: its
/// id, its child count (`-1` for a synth) and its name, a group's own or a
/// synth's def. A synth carries its controls from detail 1 and its maps and
/// bus lists at 2; a group its two modes at 2, then its children.
pub fn query_tree(args: &[OscType]) -> Result<Tree, String> {
    let mut r = Reader::new(args);
    let detail = r.int()?;
    let mut root = NodeInfo::new(r.int()?);
    let count = r.int()?;
    root.is_group = true;
    root.name = r.text()?;
    if detail >= 2 {
        root.sort_mode(r.int()?);
        root.parallel = r.flag()?;
    }
    let children = entries(&mut r, count, detail, root.id)?;
    bound(&mut root, &children);
    Ok(Tree {
        info: root,
        children,
    })
}

/// A group's head and tail, from the children it holds.
fn bound(group: &mut NodeInfo, children: &[Tree]) {
    group.head = children.first().map_or(-1, |c| c.info.id);
    group.tail = children.last().map_or(-1, |c| c.info.id);
}

fn entries(r: &mut Reader, count: i32, detail: i32, parent: i32) -> Result<Vec<Tree>, String> {
    let mut out: Vec<Tree> = Vec::new();
    for _ in 0..count.max(0) {
        let mut info = NodeInfo::new(r.int()?);
        info.parent = parent;
        let child_count = r.int()?;
        if child_count == -1 {
            info.defname = r.text()?;
            if detail >= 1 {
                info.controls = r.controls()?;
            }
            if detail >= 2 {
                info.maps = r.maps()?;
                info.reads = r.text()?;
                info.writes = r.text()?;
            }
            out.push(Tree {
                info,
                children: Vec::new(),
            });
        } else {
            info.is_group = true;
            info.name = r.text()?;
            // The group's two modes ride at detail 2, where this reply stops
            // being scsynth's.
            if detail >= 2 {
                info.sort_mode(r.int()?);
                info.parallel = r.flag()?;
            }
            let children = entries(r, child_count, detail, info.id)?;
            bound(&mut info, &children);
            out.push(Tree { info, children });
        }
    }
    let ids: Vec<i32> = out.iter().map(|t| t.info.id).collect();
    for (pos, sub) in out.iter_mut().enumerate() {
        sub.info.prev = if pos > 0 { ids[pos - 1] } else { -1 };
        sub.info.next = ids.get(pos + 1).copied().unwrap_or(-1);
    }
    Ok(out)
}

/// **`/def_query.reply`**: a def's name, its family and its controls, each
/// `name, default, rate, min, max, step, warp, unit, label, group, flags`,
/// its step labels after their count, its `band`, and for a graph's port its
/// targets after their count. `min` equal to `max` is no range, a step of zero continuous
/// and an empty text none. After the controls, the def as the catalog reads
/// it: `inputs, outputs, kind, numTags, tag..., sidechainControl,
/// sidechainChannels, reductionChannels`: an empty text and zero for a def with
/// no sidechain, and zero for one that says no gain reduction.
pub fn def_info(args: &[OscType]) -> Result<DefInfo, String> {
    let mut r = Reader::new(args);
    let name = r.text()?;
    let family = r.text()?;
    let count = r.int()?;
    let mut controls = Vec::new();
    for _ in 0..count.max(0) {
        let name = r.text()?;
        let default = r.float()?;
        let rate = r.text()?;
        let (lo, hi, step) = (r.float()?, r.float()?, r.float()?);
        let ranged = lo != hi;
        let mut control = ControlInfo {
            name,
            default,
            rate,
            min: ranged.then_some(lo),
            max: ranged.then_some(hi),
            step: (step != 0.0).then_some(step),
            warp: None,
            unit: None,
            label: None,
            group: String::new(),
            flags: 0,
            labels: Vec::new(),
            band: None,
            targets: Vec::new(),
        };
        // A control may end after its step, where a server that knew fewer of
        // a control's fields stops: what the reply did not reach is absent.
        let text = |r: &mut Reader| -> Result<Option<String>, String> {
            if r.at_end() {
                return Ok(None);
            }
            Ok(Some(r.text()?).filter(|t| !t.is_empty()))
        };
        control.warp = text(&mut r)?;
        control.unit = text(&mut r)?;
        control.label = text(&mut r)?;
        control.group = text(&mut r)?.unwrap_or_default();
        if !r.at_end() {
            control.flags = r.int()?;
        }
        let labels = if r.at_end() { 0 } else { r.int()?.max(0) };
        for _ in 0..labels {
            if r.at_end() {
                break;
            }
            control.labels.push(r.text()?);
        }
        control.band = text(&mut r)?;
        if family == "graph" && !r.at_end() {
            for _ in 0..r.int()?.max(0) {
                control.targets.push(PortTarget {
                    member: r.int()?,
                    control: r.text()?,
                    mul: r.float()?,
                    add: r.float()?,
                });
            }
        }
        controls.push(control);
    }
    let exists = !family.is_empty();
    // The def read as a plugin is, at the tail: `inputs, outputs, kind,
    // numTags, tag..., sidechainControl, sidechainChannels, reductionChannels`.
    let (mut inputs, mut outputs, mut kind, mut tags) = (0, 0, String::new(), Vec::new());
    if !r.at_end() {
        inputs = r.int()?;
        outputs = r.int()?;
        kind = r.text()?;
        for _ in 0..r.int()?.max(0) {
            tags.push(r.text()?);
        }
    }
    let mut sidechain = None;
    if !r.at_end() {
        let (control, channels) = (r.text()?, r.int()?.max(0) as usize);
        sidechain = (channels > 0)
            .then_some(crate::graphs::plugin_catalog::Sidechain { control, channels });
    }
    let reduction = if r.at_end() { 0 } else { r.int()?.max(0) };
    Ok(DefInfo {
        name,
        family,
        controls,
        exists,
        inputs,
        outputs,
        kind,
        tags,
        sidechain,
        reduction,
    })
}

/// **`/buffer_query.reply`**: four arguments per buffer, `bufnum, frames,
/// channels, sampleRate`; `frames` -1 is a slot with nothing in it. Arguments
/// short of a fourth at the end are not a buffer.
pub fn buffer_list(args: &[OscType]) -> Result<Vec<BufferInfo>, String> {
    let whole = args.len() / 4 * 4;
    let mut r = Reader::new(&args[..whole]);
    let mut out = Vec::new();
    while !r.at_end() {
        let bufnum = r.int()?;
        let frames = r.long()?;
        out.push(BufferInfo {
            bufnum,
            frames: frames.max(0),
            channels: r.int()?,
            sample_rate: r.float()?,
            exists: frames >= 0,
        });
    }
    Ok(out)
}

/// **`/ugen_query.reply`**: ten fixed fields -- name, arity, default rate, the
/// rates (comma-separated), exec class, bus role, whether it needs a path,
/// operator family, spectral role, the input count -- then `(name, default)`
/// per named input.
pub fn ugen_info(args: &[OscType]) -> Result<UgenInfo, String> {
    let mut r = Reader::new(args);
    let name = r.text()?;
    let arity = r.int()?;
    let default_rate = r.text()?;
    let rates = r
        .text()?
        .split(',')
        .filter(|rate| !rate.is_empty())
        .map(str::to_string)
        .collect();
    let exec = r.text()?;
    let bus = r.text()?;
    let needs_path = r.flag()?;
    let op_family = r.text()?;
    let spectral = r.text()?;
    let count = r.int()?;
    let inputs = (0..count.max(0))
        .map(|_| {
            Ok(UgenInput {
                name: r.text()?,
                default: r.float()?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(UgenInfo {
        name,
        arity,
        default_rate,
        rates,
        exec,
        bus,
        needs_path,
        op_family,
        spectral,
        inputs,
    })
}

/// **The reading over JSON**: `{"reply": "node" | "tree" | "def" | "buffers"
/// | "ugen", "args": [...]}` in, the record (the list, for `buffers`) out, or
/// `{"error": ...}`. A JSON integer is an OSC int (a long past 32 bits), any
/// other number a double; `"NaN"`, `"Infinity"` and `"-Infinity"` stand for
/// those numbers wherever the reply holds one, and the answer writes them the
/// same way.
pub fn answer(request: &Value) -> Value {
    let read = || -> Result<Value, String> {
        let kind = request
            .get("reply")
            .and_then(Value::as_str)
            .ok_or("the request names no reply")?;
        let args = request
            .get("args")
            .and_then(Value::as_array)
            .ok_or("the request carries no args")?
            .iter()
            .map(arg_of_json)
            .collect::<Result<Vec<_>, String>>()?;
        match kind {
            "node" => to_json(node_info(&args)),
            "tree" => to_json(query_tree(&args)),
            "def" => to_json(def_info(&args)),
            "buffers" => to_json(buffer_list(&args)),
            "ugen" => to_json(ugen_info(&args)),
            other => Err(format!("{other:?} is not a reply this reads")),
        }
    };
    read().unwrap_or_else(|error| json!({ "error": error }))
}

fn to_json<T: Serialize>(record: Result<T, String>) -> Result<Value, String> {
    serde_json::to_value(record?).map_err(|e| e.to_string())
}

fn arg_of_json(value: &Value) -> Result<OscType, String> {
    Ok(match value {
        Value::Bool(b) => OscType::Bool(*b),
        Value::String(s) => OscType::String(s.clone()),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => i32::try_from(i).map_or(OscType::Long(i), OscType::Int),
            (None, Some(x)) => OscType::Double(x),
            (None, None) => return Err(format!("{n} is not a number a reply holds")),
        },
        Value::Null => OscType::Nil,
        other => return Err(format!("{other} is not an argument")),
    })
}

/// A number as JSON writes it, or its JavaScript spelling where JSON cannot.
fn number<S: Serializer>(x: &f64, s: S) -> Result<S::Ok, S::Error> {
    if x.is_finite() {
        s.serialize_f64(*x)
    } else if x.is_nan() {
        s.serialize_str("NaN")
    } else if *x > 0.0 {
        s.serialize_str("Infinity")
    } else {
        s.serialize_str("-Infinity")
    }
}

fn maybe_number<S: Serializer>(x: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match x {
        Some(x) => number(x, s),
        None => s.serialize_none(),
    }
}

/// A synth's controls as `[key, value]` pairs, in order.
fn pairs<S: Serializer>(controls: &[(ControlKey, f64)], s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    struct Value<'a>(&'a f64);
    impl Serialize for Value<'_> {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            number(self.0, s)
        }
    }
    let mut seq = s.serialize_seq(Some(controls.len()))?;
    for (key, value) in controls {
        seq.serialize_element(&(key, Value(value)))?;
    }
    seq.end()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i(n: i32) -> OscType {
        OscType::Int(n)
    }
    fn f(x: f32) -> OscType {
        OscType::Float(x)
    }
    fn s(t: &str) -> OscType {
        OscType::String(t.into())
    }

    /// Every entry of a tree is a full record: the nesting gives the parent,
    /// the siblings and a group's head and tail; detail 2 carries the modes,
    /// the maps and the bus lists.
    #[test]
    fn a_tree_carries_a_full_record_per_entry() {
        let args = [
            i(2),
            i(0),
            i(2),
            s(""),
            i(0),
            i(0),
            i(1000),
            i(1),
            s("voices"),
            i(1),
            i(0),
            i(1001),
            i(-1),
            s("beep"),
            i(2),
            s("freq"),
            f(330.0),
            i(3),
            f(0.5),
            i(1),
            i(0),
            i(5),
            i(0),
            s("-"),
            s("0"),
            i(100),
            i(0),
            s(""),
            i(0),
            i(0),
        ];
        let tree = query_tree(&args).unwrap();
        assert_eq!((tree.info.head, tree.info.tail), (1000, 100));
        let voices = &tree.children[0];
        assert!(voices.info.is_group && voices.info.auto_order && !voices.info.parallel);
        assert_eq!((voices.info.prev, voices.info.next), (-1, 100));
        let beep = &voices.children[0].info;
        assert_eq!((beep.parent, beep.defname.as_str()), (1000, "beep"));
        assert_eq!(
            beep.controls,
            [
                (ControlKey::Name("freq".into()), 330.0),
                (ControlKey::Index(3), 0.5)
            ]
        );
        assert_eq!(
            beep.maps,
            [NodeMap {
                control: 0,
                bus: 5,
                audio: false
            }]
        );
        assert_eq!((beep.reads.as_str(), beep.writes.as_str()), ("-", "0"));
        let empty = &tree.children[1].info;
        assert_eq!((empty.head, empty.tail, empty.prev), (-1, -1, 1000));
    }

    /// A node that is gone, a buffer slot with nothing in it and a def the
    /// server does not hold are records, not errors.
    #[test]
    fn what_is_not_there_is_a_record() {
        let gone = node_info(&[i(4242), i(-1), i(-1), i(-1), i(-1)]).unwrap();
        assert!(!gone.exists);
        let group = node_info(&[
            i(1000),
            i(0),
            i(-1),
            i(-1),
            i(1),
            i(1001),
            i(1001),
            s("voices"),
            i(1),
            i(1),
        ])
        .unwrap();
        assert!(group.is_group && group.auto_order && group.parallel);
        let buffers = buffer_list(&[i(7), i(-1), i(0), f(0.0), i(3), i(100), i(2)]).unwrap();
        assert_eq!(buffers.len(), 1);
        assert!(!buffers[0].exists);
        assert_eq!(buffers[0].frames, 0);
        let def = def_info(&[s("none"), s(""), i(0)]).unwrap();
        assert!(!def.exists);
    }

    /// A def's control may end after its step; any other short reply is
    /// refused.
    #[test]
    fn a_short_reply_is_refused_but_where_a_control_ends_after_its_step() {
        let def = def_info(&[
            s("p"),
            s("plugin"),
            i(1),
            s("gain"),
            f(0.5),
            s("kr"),
            f(0.0),
            f(1.0),
            f(0.0),
        ])
        .unwrap();
        let gain = &def.controls[0];
        assert_eq!(
            (gain.min, gain.max, gain.step),
            (Some(0.0), Some(1.0), None)
        );
        assert_eq!((gain.warp.as_deref(), gain.group.as_str()), (None, ""));
        assert!(query_tree(&[i(0), i(0), i(1), s("")]).is_err());
        assert!(node_info(&[i(1000), i(0), i(-1), i(-1), i(0), s("sine"), i(2)]).is_err());
        assert!(ugen_info(&[s("SinOsc")]).is_err());
    }

    /// The JSON door reads the same, and writes a number JSON cannot as its
    /// JavaScript spelling, both ways.
    #[test]
    fn the_json_door_reads_the_same() {
        let answer = answer(&json!({"reply": "node", "args": [
            1000, 1, -1, -1, 0, "sine", 2, "freq", "Infinity", 3, 0.25, 0, "-", "0"]}));
        assert_eq!(answer["controls"], json!([["freq", "Infinity"], [3, 0.25]]));
        assert_eq!(answer["is_group"], json!(false));
        let ugen = super::answer(&json!({"reply": "ugen", "args": [
            "SinOsc", 2, "ar", "ar,kr", "normal", "", 0, "", "", 2,
            "freq", 440.0, "phase", 0.0]}));
        assert_eq!(ugen["rates"], json!(["ar", "kr"]));
        assert_eq!(ugen["inputs"][0], json!({"name": "freq", "default": 440.0}));
        let refused = super::answer(&json!({"reply": "tree", "args": [0, 0, 1, ""]}));
        assert!(refused["error"].is_string());
        assert!(super::answer(&json!({"reply": "nope", "args": []}))["error"].is_string());
    }
}
