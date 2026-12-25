//! **What a widget keeps when its window goes**: its `remember` prop, and
//! what of its state that keeps.
//!
//! A window names the key it is remembered under (its own `remember`, a
//! string); a widget in it names the key its state is kept under among the
//! window's (`remember`, a string or `{"name", "with"}`), and with which
//! layer: the application's, the default, kept by the host under the
//! window's key (`crate::host::remember`), or the document's, which the
//! window's owner keeps. What is kept is declared by the element
//! ([`Element::kept`](super::element::Element::kept)) and by what every
//! widget has (a scroll's view, a panel's fold, a divider's size, a view's
//! vertical window), and read through the doors that exist: what a query
//! reports, restored as a `/gui_set` would set it. No store names a field.

use serde_json::{Map, Value};

use super::{Widget, WidgetKind, YMeasure};

/// **Which layer a widget's state is kept with.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum With {
    /// The application's, across documents and projects: kept by the host
    /// under its window's key.
    #[default]
    Application,
    /// The document's: kept by the window's owner, with the document.
    Document,
}

/// **A widget's `remember` prop**: the name its state is kept under in its
/// window, and with which layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remember {
    pub name: String,
    pub with: With,
}

/// **The `remember` prop's value**: a name, or `{"name", "with"}` (`with`
/// `"application"` or `"document"`), or that object as its JSON text (a
/// `/gui_set` carries no object). An empty name keeps nothing.
pub fn parse(v: &Value) -> Option<Remember> {
    match v {
        Value::String(text) if text.trim_start().starts_with('{') => {
            serde_json::from_str::<Value>(text)
                .ok()
                .and_then(|v| parse(&v))
        }
        Value::String(name) => (!name.is_empty()).then(|| Remember {
            name: name.clone(),
            with: With::Application,
        }),
        Value::Object(o) => {
            let name = o.get("name").and_then(Value::as_str)?;
            let with = match o.get("with").and_then(Value::as_str) {
                Some("document") => With::Document,
                _ => With::Application,
            };
            (!name.is_empty()).then(|| Remember {
                name: name.to_string(),
                with,
            })
        }
        _ => None,
    }
}

/// What every widget keeps whatever its kind, where it has it: a view's
/// vertical window and its horizontal one. A timeline's horizontal window is
/// its group's, which the host reads in its place.
const VIEW: [&str; 4] = ["view_start", "view_len", "y_start", "y_len"];

/// The key that says a vertical window is one of frequencies (`"hertz"`): it
/// is kept beside the window and is no prop. A window of values says nothing.
const OF: &str = "y_of";

impl Widget {
    /// **What of this widget's state is kept now**, by the props a
    /// `/gui_set` takes: what its element declares among what it reports,
    /// a scroll's view, a panel's fold, a divider's size and a view's
    /// windows. Empty for a widget that has none of them.
    pub fn kept(&self) -> Map<String, Value> {
        let declared: &[&str] = match &self.kind {
            WidgetKind::Custom(el) => el.kept(),
            WidgetKind::Scroll { .. } => &["view_x", "view_y"],
            WidgetKind::Panel { .. } => &["collapsed"],
            _ => &[],
        };
        let mut out = Map::new();
        for (key, value) in self.info() {
            let divider = self.place.split_moved && matches!(key.as_str(), "weight" | "w" | "h");
            if declared.contains(&key.as_str()) || divider {
                out.insert(key, value);
            }
        }
        if declared.contains(&"value")
            && let WidgetKind::Custom(el) = &self.kind
            && let Some(value) = el
                .value()
                .as_ref()
                .and_then(crate::host::protocol::osc_to_value)
        {
            out.insert("value".into(), value);
        }
        if let Some(editor) = self.kind.editor() {
            for (key, value) in
                VIEW.into_iter()
                    .zip([editor.x_start, editor.x_len, editor.y_start, editor.y_len])
            {
                if value.is_finite() {
                    out.insert(key.into(), Value::from(value));
                }
            }
            if editor.y_measure == YMeasure::Frequency {
                out.insert(OF.into(), Value::from("hertz"));
            }
        }
        out
    }

    /// **What of `state`, kept of a widget by this one's name, is laid on
    /// it**: all of it, but a vertical window kept of another quantity than
    /// the one this widget measures now, which would name nothing over it.
    pub(crate) fn takes_kept<'a>(
        &self,
        state: &'a Map<String, Value>,
    ) -> impl Iterator<Item = (&'a String, &'a Value)> + use<'a> {
        let hertz = state.get(OF).is_some_and(|of| of == "hertz");
        let same = self
            .kind
            .editor()
            .is_none_or(|e| (e.y_measure == YMeasure::Frequency) == hertz);
        state.iter().filter(move |(key, _)| match key.as_str() {
            OF => false,
            "y_start" | "y_len" => same,
            _ => true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_remember_is_a_name_or_a_name_with_its_layer() {
        assert_eq!(
            parse(&json!("lanes")),
            Some(Remember {
                name: "lanes".into(),
                with: With::Application
            })
        );
        let document = Remember {
            name: "tracks".into(),
            with: With::Document,
        };
        assert_eq!(
            parse(&json!({"name": "tracks", "with": "document"})),
            Some(document.clone())
        );
        assert_eq!(
            parse(&json!(r#"{"name":"tracks","with":"document"}"#)),
            Some(document)
        );
        assert_eq!(parse(&json!("")), None);
        assert_eq!(parse(&json!(3)), None);
    }
}
