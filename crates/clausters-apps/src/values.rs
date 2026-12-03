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
    if let Some(answered) = sequence_file(request) {
        return match answered {
            Ok(value) => json!({ "value": value }),
            Err(error) => json!({ "error": error }),
        };
    }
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

/// **A sequence's file, for a client** -- the same reading and writing the
/// applications do ([`crate::notes::file`], [`crate::multitrack::sequences`]),
/// so a client opens a MIDI file as a sound file is opened, and a session a
/// client saves names and writes the files a window's save would:
///
/// - `{"sequence_read": [byte, ...]}`: the sequence a MIDI file holds;
/// - `{"sequence_write": <sequence>}`: `{"bytes", "extension"}`, the file of
///   its format;
/// - `{"sequence_files": {"session", "folder", "read", "taken"}}`: the
///   session file as a save into `folder` writes it -- each sequence it held
///   inside named by its file, relative when the file is in the folder --
///   and `write`, each sequence file it writes (`{"source", "path"}`);
///   `read` is each sequence's file as it was read (`{id: {"path",
///   "sequence"}}`) and `taken` the paths already there.
///
/// `None` for a request of none of these.
fn sequence_file(request: &Value) -> Option<Result<Value, String>> {
    use crate::multitrack::sequences;
    use clausters_document::EventSequence;
    let bytes = |value: &Value| -> Result<Vec<u8>, String> {
        serde_json::from_value(value.clone()).map_err(|e| format!("not bytes: {e}"))
    };
    if let Some(file) = request.get("sequence_read") {
        return Some(bytes(file).and_then(|file| {
            let sequence = crate::notes::file::read(&file, None)?;
            serde_json::to_value(sequence).map_err(|e| e.to_string())
        }));
    }
    if let Some(sequence) = request.get("sequence_write") {
        return Some(
            serde_json::from_value::<EventSequence>(sequence.clone())
                .map_err(|e| format!("not a sequence: {e}"))
                .and_then(|sequence| {
                    let bytes = crate::notes::file::write(&sequence)?;
                    let extension = crate::notes::file::extension(sequence.format());
                    Ok(json!({ "bytes": bytes, "extension": extension }))
                }),
        );
    }
    let saving = request.get("sequence_files")?;
    Some((|| {
        let mut session: clausters_document::session::SessionFile =
            serde_json::from_value(saving["session"].clone()).map_err(|e| e.to_string())?;
        let folder = saving["folder"].as_str().unwrap_or_default();
        let read: std::collections::HashMap<clausters_document::SourceId, sequences::Read> =
            serde_json::from_value(saving.get("read").cloned().unwrap_or(json!({})))
                .map_err(|e| format!("read: {e}"))?;
        let taken: std::collections::HashSet<String> =
            serde_json::from_value(saving.get("taken").cloned().unwrap_or(json!([])))
                .map_err(|e| format!("taken: {e}"))?;
        let inside: Vec<clausters_document::SourceId> = session
            .sources
            .iter()
            .filter(|(_, source)| {
                matches!(
                    source.location,
                    clausters_document::session::Location::Events { .. }
                )
            })
            .map(|(id, _)| *id)
            .collect();
        let written =
            sequences::externalized(&mut session, folder, &read, &|path| taken.contains(path));
        // the sequences named by a file now, as the session names its files
        for id in inside {
            if let Some(source) = session.sources.get_mut(&id)
                && let clausters_document::session::Location::File { path } = &mut source.location
            {
                *path = crate::multitrack::sources::named(folder, path);
            }
        }
        let write: Vec<Value> = written
            .iter()
            .map(|file| json!({ "source": file.source.0, "path": file.path }))
            .collect();
        Ok(json!({ "session": session, "write": write }))
    })())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client reads and writes a MIDI file through the applications'
    /// readers, and a save of its session names the files a window's would.
    #[test]
    fn a_client_reads_writes_and_saves_sequences_as_the_applications_do() {
        let sequence = clausters_document::EventSequence::from_midi(
            480,
            &[(0, vec![0x90, 60, 100]), (480, vec![0x80, 60, 0])],
            &[],
        )
        .unwrap();
        let file = crate::notes::file::midi_file(&sequence, false);
        let read = answer(&json!({ "sequence_read": file }))["value"].clone();
        assert_eq!(
            serde_json::from_value::<clausters_document::EventSequence>(read.clone()).unwrap(),
            sequence
        );
        let written = answer(&json!({ "sequence_write": read }))["value"].clone();
        assert_eq!(written["extension"], "mid");
        let session = json!({"format": clausters_document::session::FORMAT,
            "sources": {"1": {"location": {"at": "events", "sequence": read},
                              "lifetime": "session", "generation": 0},
                        "2": {"location": {"at": "events", "sequence": read},
                              "lifetime": "session", "generation": 0},
                        "3": {"location": {"at": "file", "path": "/s/takes/a.wav"},
                              "lifetime": "session", "generation": 0}},
            "multitrack": {"tracks": []}});
        let saved = answer(&json!({"sequence_files": {
            "session": session, "folder": "/s", "taken": ["/s/sequences/sequence-1.mid"],
            "read": {"2": {"path": "/home/u/two.mid", "sequence": read}}}}))["value"]
            .clone();
        assert_eq!(
            saved["write"],
            json!([{"source": 1, "path": "/s/sequences/sequence-1-2.mid"}])
        );
        assert_eq!(
            saved["session"]["sources"]["1"]["location"],
            json!({"at": "file", "path": "sequences/sequence-1-2.mid"})
        );
        // one read from the user's file and left as it was is named there,
        // and a file the save did not touch keeps how it was named
        assert_eq!(
            saved["session"]["sources"]["2"]["location"],
            json!({"at": "file", "path": "/home/u/two.mid"})
        );
        assert_eq!(
            saved["session"]["sources"]["3"]["location"]["path"],
            "/s/takes/a.wav"
        );
        assert_eq!(saved["session"]["multitrack"], json!({"tracks": []}));
    }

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
