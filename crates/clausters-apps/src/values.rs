//! **A value of an application's file, read and written for a client** --
//! the door both clients reach `clausters_document::value` through, with
//! what an application's file adds to the document's values.
//!
//! The document crate cannot name an application's types, so the kinds a
//! session of the multitrack carries beside the document are answered here,
//! and every other request goes on to [`clausters_document::value::answer`].
//! A multitrack session's **dangling** sources are the ones it names and its
//! table does not hold: its regions' and its general tree's. Its views
//! (`multitrack_view`, `track_view`, `take_lane_view`) and where a pass over
//! it ends (`end`) read whole and write as the crate writes them, as the
//! document's values do.

use clausters_document::End;
use serde_json::{Value, json};

use crate::multitrack::session::MultitrackSession;
use crate::multitrack::view::{MultitrackView, TakeLaneView, TrackView};

/// **The door**: `{"dangling": <a multitrack session>}` answers the sources
/// it names and does not hold, as `{"value": [id, ...]}`; `{"read" |
/// "write": kind, "value": ...}` of a kind above answers it as the
/// document's values are answered; any other request is the document's
/// ([`clausters_document::value::answer`]).
pub fn answer(request: &Value) -> Value {
    if let Some(session) = request.get("dangling") {
        return match MultitrackSession::read(session.clone()) {
            Ok(session) => json!({ "value": session.dangling() }),
            Err(e) => json!({ "error": e.to_string() }),
        };
    }
    let (read, kind) = match (request.get("read"), request.get("write")) {
        (Some(Value::String(kind)), None) => (true, kind.as_str()),
        (None, Some(Value::String(kind))) => (false, kind.as_str()),
        _ => return clausters_document::value::answer(request),
    };
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let answered = match kind {
        "multitrack_view" => clausters_document::value::through::<MultitrackView>(read, value),
        "track_view" => clausters_document::value::through::<TrackView>(read, value),
        "take_lane_view" => clausters_document::value::through::<TakeLaneView>(read, value),
        // Where a pass ends has three words and no fields: open (null),
        // "contents", or a second, never before 0. Written as it is read.
        "end" => End::from_json(&value)
            .map(End::to_json)
            .ok_or_else(|| format!("{value} is not where a pass ends")),
        _ => return clausters_document::value::answer(request),
    };
    match answered {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A source the tree names is dangling as one a region names is.
    #[test]
    fn a_session_names_what_its_tree_and_its_regions_name() {
        let session = json!({
            "format": clausters_document::session::FORMAT,
            "document": {"version": 1, "root": {"id": 5, "kind": "vector",
                "source": {"source": 9, "lifetime": "external", "generation": 0,
                           "range": {"start": 0, "end": 48000}},
                "config": {"instrument": "playbuf"}}},
        });
        assert_eq!(answer(&json!({ "dangling": session }))["value"], json!([9]));
        assert_eq!(
            answer(&json!({"read": "span", "value": {"start": 1.0, "end": 2.0}}))["value"]["end"],
            json!(2.0)
        );
    }

    /// A view reads whole and writes with its defaults left out; an end is
    /// one of its three words.
    #[test]
    fn a_view_reads_whole_and_an_end_is_a_word() {
        let view = answer(&json!({"read": "multitrack_view", "value": {"tracks": {"3": {}}}}));
        assert_eq!(view["value"]["autofit"], json!(true));
        assert_eq!(view["value"]["scroll"], json!(0.0));
        assert_eq!(view["value"]["tracks"]["3"]["collapsed"], json!(false));
        let written = answer(&json!({"write": "multitrack_view", "value": view["value"].clone()}));
        assert_eq!(written["value"], json!({"tracks": {"3": {}}}));
        assert_eq!(
            answer(&json!({"read": "end", "value": -2.0}))["value"],
            json!(0.0)
        );
        assert_eq!(
            answer(&json!({"read": "end", "value": null}))["value"],
            Value::Null
        );
        assert!(answer(&json!({"read": "end", "value": true}))["error"].is_string());
    }
}
