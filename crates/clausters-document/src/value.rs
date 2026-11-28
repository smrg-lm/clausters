//! **A value of the document, read and written for a client**: a fade, a
//! region's content, a curve, a tempo, a meter, a span, a source, a whole
//! session file.
//!
//! The clients hold these as their own objects (a dataclass, a class), and
//! what their fields default to when a file leaves one out, which fields a
//! writer leaves out, what a reader refuses and what it carries without
//! reading are the format's, so they are said once, by the serde attributes
//! of the types themselves. A client reads a value through [`answer`], which
//! gives it **whole** -- every field whose default is a value written out,
//! so the client defaults nothing -- and writes one through it, which gives
//! it as the crate writes it, every default left out.
//!
//! "Whole" is the one thing serde cannot be asked for, since a field's
//! `skip_serializing_if` is fixed where the type is declared. So the
//! predicates those fields skip by consult [`omits`], which says no while
//! [`whole`] writes. A field whose absence means *none* (an `Option`, an
//! opaque value) is left out either way: absent is how a client says none.
//! The predicates are public so the types an application's file adds (a
//! multitrack session's views) skip by them too.

use std::cell::Cell;
use std::collections::BTreeMap;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::multitrack::{Automation, Content, Fade, Meter, Span, Tempo};
use crate::session::{SessionFile, Source};

thread_local! {
    static WHOLE: Cell<bool> = const { Cell::new(false) };
}

/// Whether a field holding its default is left out: always, but while
/// [`whole`] writes.
pub fn omits() -> bool {
    !WHOLE.with(Cell::get)
}

/// A flag left out when false.
pub fn omit_false(value: &bool) -> bool {
    omits() && !*value
}

/// A flag left out when true.
pub fn omit_true(value: &bool) -> bool {
    omits() && *value
}

/// A number left out when zero.
pub fn omit_zero(value: &f64) -> bool {
    omits() && *value == 0.0
}

/// A number left out when one.
pub fn omit_one(value: &f64) -> bool {
    omits() && *value == 1.0
}

/// A list left out when empty.
pub fn omit_empty<T>(value: &[T]) -> bool {
    omits() && value.is_empty()
}

/// A table left out when empty.
pub fn omit_empty_table<K, V>(value: &BTreeMap<K, V>) -> bool {
    omits() && value.is_empty()
}

/// `value` written **whole**: every field whose default is a value written
/// out.
pub fn whole<T: Serialize>(value: &T) -> Result<Value, serde_json::Error> {
    wholly(|| serde_json::to_value(value))
}

/// `write` run with every value it serializes written **whole** -- what a
/// lookup of the multitrack's handle asked `"whole": true` answers by.
pub fn wholly<R>(write: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            WHOLE.with(|w| w.set(self.0));
        }
    }
    let _restore = Restore(WHOLE.with(|w| w.replace(true)));
    write()
}

/// **One value through its type**: read whole, or written as the crate
/// writes it -- what every kind of this door, and of an application's that
/// adds its own, answers by.
pub fn through<T: Serialize + DeserializeOwned>(read: bool, value: Value) -> Result<Value, String> {
    let parsed: T = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let out = if read {
        whole(&parsed)
    } else {
        serde_json::to_value(&parsed)
    };
    out.map_err(|e| e.to_string())
}

/// **The door both clients call**: `{"read": kind, "value": ...}` answers
/// the value whole, `{"write": kind, "value": ...}` answers it as the crate
/// writes it, each as `{"value": ...}`, or `{"error": ...}` naming what the
/// crate refused. A content the crate carries without reading (a fill it
/// does not know) answers `"unknown": true` beside its value.
///
/// The kinds are `fade`, `content`, `automation`, `tempo`, `meter`, `span`,
/// `source` and `session`; a session is migrated first when it was written
/// in an older format, either way.
pub fn answer(request: &Value) -> Value {
    let (read, kind) = match (request.get("read"), request.get("write")) {
        (Some(Value::String(kind)), None) => (true, kind.as_str()),
        (None, Some(Value::String(kind))) => (false, kind.as_str()),
        _ => return json!({ "error": "a request reads or writes one kind of value" }),
    };
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let answered = match kind {
        "fade" => through::<Fade>(read, value),
        "content" => {
            let unknown = matches!(
                serde_json::from_value::<Content>(value.clone()),
                Ok(Content::Unknown(_))
            );
            return match through::<Content>(read, value) {
                Ok(v) if unknown => json!({ "value": v, "unknown": true }),
                Ok(v) => json!({ "value": v }),
                Err(error) => json!({ "error": error }),
            };
        }
        "automation" => through::<Automation>(read, value),
        "tempo" => through::<Tempo>(read, value),
        "meter" => through::<Meter>(read, value),
        "span" => through::<Span>(read, value),
        "source" => through::<Source>(read, value),
        "session" => SessionFile::read(value)
            .map_err(|e| e.to_string())
            .and_then(|session| {
                if read {
                    whole(&session)
                } else {
                    serde_json::to_value(&session)
                }
                .map_err(|e| e.to_string())
            }),
        other => Err(format!("no value of the document is called {other:?}")),
    };
    match answered {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(kind: &str, value: Value) -> Value {
        answer(&json!({ "read": kind, "value": value }))
    }

    fn write(kind: &str, value: Value) -> Value {
        answer(&json!({ "write": kind, "value": value }))
    }

    /// Read whole, every default a value is written out; written, each is
    /// left out again.
    #[test]
    fn a_value_reads_whole_and_writes_as_the_crate_writes_it() {
        let fade = read("fade", json!({"length": 0.5}));
        assert_eq!(
            fade["value"],
            json!({"length": 0.5, "shape": "wel", "curve": 0.0, "crossfade": false})
        );
        assert_eq!(
            write("fade", fade["value"].clone())["value"],
            json!({"length": 0.5})
        );
        let curve = read("automation", json!({"id": 3, "swing": 1}));
        assert_eq!(
            curve["value"],
            json!({"id": 3, "points": [], "visible": false, "enabled": true, "swing": 1})
        );
        assert_eq!(
            read("tempo", json!({"at": 0.0, "tempo": 2.0}))["value"]["ramp"],
            json!(false)
        );
        let content = read(
            "content",
            json!({"fill": "window", "window": {
                "source": {"source": 1, "lifetime": "session"}, "duration": 2.0}}),
        );
        assert_eq!(content["value"]["playrate"], json!(1.0));
        assert_eq!(content["value"]["loop"], json!(false));
        assert_eq!(content["value"]["window"]["start"], json!(0.0));
        assert!(content.get("unknown").is_none());
        // Outside a whole read, nothing changed: a default is left out.
        let plain = serde_json::to_value(Fade::of(crate::Second(0.5))).unwrap();
        assert_eq!(plain, json!({"length": 0.5}));
    }

    /// What the crate carries it carries, and what it refuses it names.
    #[test]
    fn a_value_is_carried_or_refused_as_the_crate_reads_it() {
        let broken = json!({"fill": "window", "window": {"source": {"source": 1}}});
        let content = read("content", broken.clone());
        assert_eq!(content["value"], broken);
        assert_eq!(content["unknown"], json!(true));
        assert!(read("tempo", json!({"tempo": 2.0}))["error"].is_string());
        assert!(read("source", json!({"location": {"at": "volatile"}}))["error"].is_string());
        assert!(answer(&json!({"read": "nothing"}))["error"].is_string());
    }

    /// A session reads whole, migrated, and writes as the crate writes it.
    #[test]
    fn a_session_is_migrated_and_read_whole() {
        let session = read("session", json!({"metadata": {}}));
        assert_eq!(session["value"]["format"], json!(crate::session::FORMAT));
        assert_eq!(
            session["value"]["metadata"]["application"],
            json!("multitrack")
        );
        assert_eq!(session["value"]["sources"], json!({}));
        let written = write("session", session["value"].clone());
        assert_eq!(
            written["value"],
            json!({"format": crate::session::FORMAT, "metadata": {"application": "multitrack"}})
        );
    }
}
