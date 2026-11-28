//! **Writing a bundle**: what an author declared, composed into the
//! manifest, the GuiDef record and the files of the directory, as canonical
//! JSON -- for both clients' authoring APIs, which keep only the
//! declarations.
//!
//! The two writers of the format must emit the *same directory*, byte for
//! byte, which is only checkable if the bytes are canonical: keys sorted, no
//! space between tokens (two spaces of indent for the two files a person
//! reads, `bundle.json` and a preset), and every number spelled as
//! JavaScript spells it, the one spelling a page's `JSON.stringify` has --
//! the shortest digits that read back, plain from 1e-6 up to 1e21 and in
//! exponent notation outside it, so an integral float is `220`.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Error, Manifest, Template, ValidateRequest, validate_request};

/// **What an author declared**, in the order it was declared: the bundle's
/// name, its parameters (each its `bundle.json` spec), its symbols, its defs,
/// its presets, its GuiDef tree and its boot list.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Draft {
    pub name: String,
    /// The GuiDef's file stem under `defs/guidefs/`; the bundle's name when
    /// absent.
    #[serde(default)]
    pub gui_name: Option<String>,
    #[serde(default)]
    pub params: Map<String, Value>,
    #[serde(default)]
    pub nodes: Vec<String>,
    /// Each `{name, rate, channels}`.
    #[serde(default)]
    pub buses: Vec<Value>,
    #[serde(default)]
    pub buffers: Vec<DraftBuffer>,
    #[serde(default)]
    pub synthdefs: Vec<DraftDef>,
    #[serde(default)]
    pub graphdefs: Vec<DraftDef>,
    #[serde(default)]
    pub presets: Map<String, Value>,
    #[serde(default)]
    pub gui: Option<Value>,
    #[serde(default)]
    pub boot: Vec<Value>,
}

/// A sample the bundle mounts: its symbol and its file, relative to the
/// bundle's directory.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct DraftBuffer {
    pub name: String,
    pub path: String,
}

/// A def the bundle carries: its (prefixed) name and its `/def_send` payload.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct DraftDef {
    pub name: String,
    pub payload: Value,
}

impl Draft {
    fn gui_name(&self) -> &str {
        self.gui_name.as_deref().unwrap_or(&self.name)
    }

    /// **The `bundle.json`** this bundle writes: its name and GuiDef, its
    /// defs, the width of one instance's widget id block, its symbols, its
    /// parameters, its presets' names and its samples, each only when there
    /// is one.
    pub fn manifest(&self) -> Value {
        let mut out = Map::new();
        out.insert("name".into(), json!(self.name));
        out.insert("gui".into(), json!(self.gui_name()));
        let names = |defs: &[DraftDef]| json!(defs.iter().map(|d| &d.name).collect::<Vec<_>>());
        if !self.synthdefs.is_empty() {
            out.insert("synthdefs".into(), names(&self.synthdefs));
        }
        if !self.graphdefs.is_empty() {
            out.insert("graphdefs".into(), names(&self.graphdefs));
        }
        if let Some(tree) = &self.gui {
            out.insert("widgets".into(), json!(widget_span(tree)));
        }
        let mut symbols = Map::new();
        if !self.nodes.is_empty() {
            symbols.insert("nodes".into(), json!(self.nodes));
        }
        if !self.buses.is_empty() {
            symbols.insert("buses".into(), json!(self.buses));
        }
        if !self.buffers.is_empty() {
            let names: Vec<&String> = self.buffers.iter().map(|b| &b.name).collect();
            symbols.insert("buffers".into(), json!(names));
        }
        if !symbols.is_empty() {
            out.insert("symbols".into(), Value::Object(symbols));
        }
        if !self.params.is_empty() {
            out.insert("params".into(), Value::Object(self.params.clone()));
        }
        if !self.presets.is_empty() {
            let mut names: Vec<&String> = self.presets.keys().collect();
            names.sort();
            out.insert("presets".into(), json!(names));
        }
        if !self.buffers.is_empty() {
            let files: Map<String, Value> = self
                .buffers
                .iter()
                .map(|b| (b.name.clone(), json!(b.path)))
                .collect();
            out.insert("buffers".into(), Value::Object(files));
        }
        Value::Object(out)
    }

    /// **The GuiDef record** this bundle writes: `{"id": 1, "gui": <tree>}`,
    /// the boot list carried at the tree's root.
    pub fn record(&self) -> Result<Value, Error> {
        let Some(Value::Object(tree)) = &self.gui else {
            return Err(Error::NoGui(self.name.clone()));
        };
        let mut tree = tree.clone();
        if !self.boot.is_empty() {
            tree.insert("boot".into(), Value::Array(self.boot.clone()));
        }
        Ok(json!({ "id": 1, "gui": tree }))
    }

    /// **The whole bundle as text**, by path relative to its directory: the
    /// manifest, the GuiDef record, the module that registers the tag (`tag`,
    /// the bundle's name by default, importing the component run time as
    /// `runtime`), each def's payload and each preset. Checked first by the
    /// writers' pre-flight ([`validate_request`]), so a bundle that would
    /// fail to mount fails to be written. Samples are the author's to place;
    /// the manifest only names them.
    pub fn files(
        &self,
        runtime: &str,
        tag: Option<&str>,
    ) -> Result<BTreeMap<String, String>, Error> {
        let manifest = self.manifest();
        let record = self.record()?;
        let bad = |e: serde_json::Error| Error::BadTemplate(e.to_string());
        validate_request(&ValidateRequest {
            manifest: serde_json::from_value::<Manifest>(manifest.clone()).map_err(bad)?,
            template: serde_json::from_value::<Template>(record.clone()).map_err(bad)?,
            defs: self.defs().map(|d| d.payload.clone()).collect(),
        })?;
        let tag = tag.unwrap_or(&self.name);
        if !tag.contains('-')
            || tag != tag.to_lowercase()
            || tag.starts_with(|c: char| c.is_ascii_digit())
        {
            return Err(Error::BadTag(tag.to_string()));
        }
        let mut out = BTreeMap::new();
        out.insert("bundle.json".into(), canonical(&manifest, Some(2)) + "\n");
        out.insert(
            format!("defs/guidefs/{}.json", self.gui_name()),
            canonical(&record, None),
        );
        out.insert("index.js".into(), module(tag, runtime));
        for def in &self.synthdefs {
            out.insert(
                format!("defs/synthdefs/{}.json", def.name),
                canonical(&def.payload, None),
            );
        }
        for def in &self.graphdefs {
            out.insert(
                format!("defs/graphdefs/{}.json", def.name),
                canonical(&def.payload, None),
            );
        }
        for (name, values) in &self.presets {
            out.insert(
                format!("presets/{name}.json"),
                canonical(values, Some(2)) + "\n",
            );
        }
        Ok(out)
    }

    fn defs(&self) -> impl Iterator<Item = &DraftDef> {
        self.synthdefs.iter().chain(&self.graphdefs)
    }
}

/// **The writer over JSON**, the door both clients call: `{"write":
/// "manifest" | "record" | "files", "draft": {...}}` (and for `files` a
/// `runtime` and an optional `tag`) in, `{"manifest"}`, `{"record"}` or
/// `{"files": {path: text}}` out, or `{"error": ...}`.
pub fn answer(request: &Value) -> Value {
    let read = || -> Result<Value, String> {
        let draft: Draft =
            serde_json::from_value(request.get("draft").cloned().unwrap_or_default())
                .map_err(|e| format!("the draft: {e}"))?;
        match request.get("write").and_then(Value::as_str) {
            Some("manifest") => Ok(json!({ "manifest": draft.manifest() })),
            Some("record") => Ok(json!({ "record": draft.record().map_err(|e| e.to_string())? })),
            Some("files") => {
                let runtime = request
                    .get("runtime")
                    .and_then(Value::as_str)
                    .ok_or("files needs a runtime")?;
                let tag = request.get("tag").and_then(Value::as_str);
                let files = draft.files(runtime, tag).map_err(|e| e.to_string())?;
                Ok(json!({ "files": files }))
            }
            _ => Err("write names manifest, record or files".into()),
        }
    };
    read().unwrap_or_else(|error| json!({ "error": error }))
}

/// The generated ES module: one import, one call, a named tag.
fn module(tag: &str, runtime: &str) -> String {
    format!(
        "// {tag}/index.js -- generated by clausters.bundle; do not edit.\n\
         import {{ defineComponent }} from \"{runtime}\";\n\
         defineComponent(\"{tag}\", new URL(\".\", import.meta.url));\n"
    )
}

/// The width of the id block one instance needs: the highest widget id the
/// tree uses, the root's included (the root is id 1).
fn widget_span(tree: &Value) -> i64 {
    let mut high = 1;
    let mut stack = vec![tree];
    while let Some(node) = stack.pop() {
        let Value::Object(node) = node else {
            continue;
        };
        if let Some(id) = node.get("id").and_then(integral) {
            high = high.max(id);
        }
        if let Some(Value::Array(children)) = node.get("children") {
            stack.extend(children);
        }
    }
    high
}

/// A number that is a whole one, as an integer.
fn integral(value: &Value) -> Option<i64> {
    let n = value.as_number()?;
    n.as_i64().or_else(|| {
        let x = n.as_f64()?;
        (x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0).then_some(x as i64)
    })
}

/// **`value` as canonical JSON**: keys sorted, numbers spelled as
/// JavaScript spells them ([`ecmascript_number`]), no space between tokens, or `indent`
/// spaces a level with `": "` after a key.
pub fn canonical(value: &Value, indent: Option<usize>) -> String {
    let mut out = String::new();
    write(value, indent, 0, &mut out);
    out
}

fn write(value: &Value, indent: Option<usize>, depth: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => out.push_str(&i.to_string()),
            (None, Some(u)) => out.push_str(&u.to_string()),
            _ => out.push_str(&ecmascript_number(n.as_f64().unwrap_or(f64::NAN))),
        },
        Value::String(s) => out.push_str(&Value::String(s.clone()).to_string()),
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|v| {
                    let mut s = String::new();
                    write(v, indent, depth + 1, &mut s);
                    s
                })
                .collect();
            join(parts, '[', ']', indent, depth, out);
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let colon = if indent.is_some() { ": " } else { ":" };
            let parts: Vec<String> = keys
                .into_iter()
                .map(|k| {
                    let mut s = Value::String(k.clone()).to_string();
                    s.push_str(colon);
                    write(&map[k], indent, depth + 1, &mut s);
                    s
                })
                .collect();
            join(parts, '{', '}', indent, depth, out);
        }
    }
}

fn join(
    parts: Vec<String>,
    open: char,
    close: char,
    indent: Option<usize>,
    depth: usize,
    out: &mut String,
) {
    out.push(open);
    if !parts.is_empty() {
        match indent {
            None => out.push_str(&parts.join(",")),
            Some(width) => {
                let inner = format!("\n{}", " ".repeat(width * (depth + 1)));
                out.push_str(&inner);
                out.push_str(&parts.join(&format!(",{inner}")));
                out.push('\n');
                out.push_str(&" ".repeat(width * depth));
            }
        }
    }
    out.push(close);
}

/// **A number as JavaScript spells it** (`Number.prototype.toString`, which
/// `JSON.stringify` writes): the shortest digits that read back, plain from
/// 1e-6 up to 1e21 and in exponent notation outside it; `null` for a value
/// JSON has no word for.
pub fn ecmascript_number(value: f64) -> String {
    if !value.is_finite() {
        return "null".into();
    }
    if value == 0.0 {
        return "0".into();
    }
    // The shortest digits that read back, a tie between two going to the
    // even one, as ECMAScript asks: what serde_json writes (Ryu). Rust's own
    // formatting breaks such a tie the other way.
    let text = serde_json::to_string(&value.abs()).unwrap_or_default();
    let (mantissa, exp) = match text.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i32>().unwrap_or(0)),
        None => (text.as_str(), 0),
    };
    let (whole, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{whole}{frac}");
    let lead = (all.len() - all.trim_start_matches('0').len()) as i32;
    let digits = all.trim_matches('0').to_string();
    // where the point stands after the first significant digit
    let n = whole.len() as i32 - lead + exp;
    let k = digits.len() as i32;
    let sign = if value < 0.0 { "-" } else { "" };
    let text = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let rest = if k > 1 {
            format!(".{}", &digits[1..])
        } else {
            String::new()
        };
        let e = n - 1;
        format!(
            "{}{rest}e{}{}",
            &digits[..1],
            if e >= 0 { "+" } else { "-" },
            e.abs()
        )
    };
    format!("{sign}{text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spelling `JSON.stringify` writes, case by case.
    #[test]
    fn a_number_is_spelled_as_javascript_spells_it() {
        let cases = [
            (220.0, "220"),
            (0.5, "0.5"),
            (1e-5, "0.00001"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (1e16, "10000000000000000"),
            (1e21, "1e+21"),
            (123456789012345678.0, "123456789012345680"),
            (0.30000000000000004, "0.30000000000000004"),
            (1059438285926254.2, "1059438285926254.2"),
            (0.001, "0.001"),
            (100.0, "100"),
            (-2.5, "-2.5"),
            (-0.0, "0"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (f64::NAN, "null"),
        ];
        for (x, text) in cases {
            assert_eq!(ecmascript_number(x), text, "{x:e}");
        }
    }

    #[test]
    fn canonical_json_sorts_keys_and_indents_as_both_clients_do() {
        let v = json!({"b": [1, 2.0, {"z": null, "a": true}], "a": {}, "c": [], "s": "h\u{e9}\n"});
        assert_eq!(
            canonical(&v, None),
            "{\"a\":{},\"b\":[1,2,{\"a\":true,\"z\":null}],\"c\":[],\"s\":\"h\u{e9}\\n\"}"
        );
        assert_eq!(
            canonical(&json!({"b": [1], "a": {"x": 0.5}}), Some(2)),
            "{\n  \"a\": {\n    \"x\": 0.5\n  },\n  \"b\": [\n    1\n  ]\n}"
        );
    }

    fn draft() -> Draft {
        serde_json::from_value(json!({
            "name": "fm-voice",
            "params": {"freq": {"type": "float", "default": 220.0}},
            "buses": [{"name": "lfo", "rate": "control", "channels": 1}],
            "synthdefs": [{"name": "fm-voice.voice", "payload": {"name": "fm-voice.voice", "ugens": []}}],
            "presets": {"bright": {"freq": 660.0}},
            "gui": {"type": "window", "children": [{"id": 3, "type": "meter", "bus": "@lfo"}]},
            "boot": [["/node_set", 0, "freq", "$freq"]]
        }))
        .unwrap()
    }

    /// The manifest and the record carry what was declared; the files are
    /// canonical, and a bundle that would not mount is not written.
    #[test]
    fn a_draft_writes_its_directory() {
        let d = draft();
        let manifest = d.manifest();
        assert_eq!(manifest["widgets"], json!(3));
        assert_eq!(manifest["presets"], json!(["bright"]));
        assert_eq!(d.record().unwrap()["gui"]["boot"][0][3], json!("$freq"));
        let files = d.files("clausters/runtime", None).unwrap();
        assert!(files["bundle.json"].contains("\"default\": 220,"));
        assert_eq!(files["presets/bright.json"], "{\n  \"freq\": 660\n}\n");
        assert!(files["index.js"].contains("defineComponent(\"fm-voice\""));
        assert!(files.contains_key("defs/synthdefs/fm-voice.voice.json"));
        assert!(matches!(d.files("r", Some("voice")), Err(Error::BadTag(_))));
        let mut broken = draft();
        broken.boot.push(json!(["/node_set", "@nowhere"]));
        assert!(matches!(
            broken.files("r", None),
            Err(Error::UnknownSymbol(_))
        ));
        let mut empty = draft();
        empty.gui = None;
        assert!(matches!(empty.record(), Err(Error::NoGui(_))));
    }
}
