//! **What a widget takes when something is carried over it**: the `takes`
//! prop, which every widget carries beside `enabled` and `tip`.
//!
//! A widget that declares it is a target of the carries it names, anywhere
//! over it, with no code of its own: the host marks it as the place, one
//! look for every widget that declares it, and its owner hears
//! `"dropped" kind items null` when one is let go there
//! (`crate::host::gestures::carry`). An element that answers a carry
//! itself, with a place of its own ([`Element::carry_over`]), is asked
//! first and keeps its answer.
//!
//! [`Element::carry_over`]: super::Element::carry_over

use serde_json::Value;

use super::element::Carry;
use crate::host::files::{filter_of, normal_filter, passes};

/// **One kind of carry a widget takes**: its kind, and for `"files"` the
/// extensions every file of it must have (none, every file), as a `files`
/// chooser's `filter` names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Takes {
    pub kind: String,
    pub filter: Vec<String>,
}

impl Takes {
    /// **Whether `carry` is one it takes**: of its kind, and for files every
    /// one passing its filter.
    pub fn accepts(&self, carry: &Carry) -> bool {
        if carry.kind != self.kind {
            return false;
        }
        if carry.kind != crate::host::widget::element::FILES {
            return true;
        }
        let paths = carry.strings();
        !paths.is_empty()
            && paths
                .iter()
                .all(|path| passes(crate::host::files::name(path), &self.filter))
    }
}

/// **The `takes` prop's value**: one `{"kind", "filter"}`, or a list of
/// them, or either as its JSON text (a `/gui_set` carries no object); `null`
/// or an empty list takes nothing.
pub fn parse(v: &Value) -> Vec<Takes> {
    match v {
        Value::Array(items) => items.iter().flat_map(parse).collect(),
        Value::Object(o) => o
            .get("kind")
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty())
            .map(|kind| Takes {
                kind: kind.to_string(),
                filter: normal_filter(filter_of(o.get("filter"))),
            })
            .into_iter()
            .collect(),
        Value::String(text) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(|v| !v.is_string())
            .map(|v| parse(&v))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Whether any of `takes` takes `carry`.
pub fn any(takes: &[Takes], carry: &Carry) -> bool {
    takes.iter().any(|t| t.accepts(carry))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::Proxy;
    use serde_json::json;

    fn files(paths: &[&str]) -> Carry {
        Carry::new("files", json!(paths), Proxy::default())
    }

    #[test]
    fn sound_files_are_taken_and_code_is_refused() {
        let takes = parse(&json!({"kind": "files", "filter": ["WAV", ".flac"]}));
        assert!(any(&takes, &files(&["/a/take.wav", "/b/x.FLAC"])));
        assert!(!any(&takes, &files(&["/a/take.wav", "/a/main.py"])));
        assert!(!any(&takes, &files(&[])));
        let sources = Carry::new("sources", json!([1]), Proxy::default());
        assert!(!any(&takes, &sources));
    }

    #[test]
    fn a_list_or_its_text_declares_several_and_null_none() {
        let text = r#"[{"kind":"files"},{"kind":"sources"}]"#;
        let takes = parse(&Value::from(text));
        assert_eq!(takes.len(), 2);
        assert!(any(&takes, &files(&["/any/thing.txt"])));
        assert!(parse(&Value::Null).is_empty());
        assert!(parse(&json!({"filter": ["wav"]})).is_empty());
    }
}
