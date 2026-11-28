//! **A value of an application's file, read and written for a client** --
//! the door both clients reach `clausters_document::value` through, with
//! what an application's file adds to the document's values.
//!
//! The document crate cannot name an application's types, so the kinds a
//! session of the multitrack carries beside the document are answered here,
//! and every other request goes on to [`clausters_document::value::answer`].
//! A multitrack session's **dangling** sources are the ones it names and its
//! table does not hold: its regions' and its general tree's.

use serde_json::{Value, json};

use crate::multitrack::session::MultitrackSession;

/// **The door**: `{"dangling": <a multitrack session>}` answers the sources
/// it names and does not hold, as `{"value": [id, ...]}`; any other request
/// is the document's ([`clausters_document::value::answer`]).
pub fn answer(request: &Value) -> Value {
    if let Some(session) = request.get("dangling") {
        return match MultitrackSession::read(session.clone()) {
            Ok(session) => json!({ "value": session.dangling() }),
            Err(e) => json!({ "error": e.to_string() }),
        };
    }
    clausters_document::value::answer(request)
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
}
