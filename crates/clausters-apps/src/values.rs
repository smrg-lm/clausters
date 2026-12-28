//! **A value of an application's file, read and written for a client** --
//! the door both clients reach `clausters_document::value` through, with
//! what an application's file adds to the document's values.
//!
//! The document crate cannot name an application's types, so the kinds a
//! multitrack's file carries beside the document are answered here,
//! and every other request goes on to [`clausters_document::value::answer`].
//! A multitrack file's **dangling** sources are the ones it names and its
//! table does not hold: its regions' and its general tree's. Its views
//! (`multitrack_view`, `track_view`, `take_lane_view`) and where a pass over
//! it ends (`end`) read whole and write as the crate writes them, as the
//! document's values do.

use clausters_document::End;
use serde_json::{Value, json};

use crate::multitrack::file::MultitrackFile;
use crate::multitrack::view::{MultitrackView, TakeLaneView, TrackView};

/// **The door**: `{"dangling": <a multitrack file>}` answers the sources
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
    if let Some(doc) = request.get("dangling") {
        return match MultitrackFile::read(doc.clone()) {
            Ok(doc) => json!({ "value": doc.dangling() }),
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
/// so a client opens a MIDI file as a sound file is opened, and a multitrack a
/// client saves names and writes the files a window's save would:
///
/// - `{"sequence_read": [byte, ...]}`: the sequence a MIDI file holds;
/// - `{"sequence_write": <sequence>, "path": path, "over": [bytes]}`:
///   `{"bytes", "copy"}`, the kind of file `path` names, a `copy` where that is
///   not the sequence's own ([`crate::notes::file::write_as`]) -- its own over
///   `over`, the file it was read from, when there is one, which keeps what the
///   file holds that the sequence has no place for
///   ([`crate::notes::file::write_over`]);
/// - `{"sequence_left_out": <sequence>, "path": path}`: what the file at `path`
///   leaves out of it, a clause each ([`crate::notes::file::left_out`]);
/// - `{"sequence_osc_score": <sequence>, "sample_rate": hertz}`:
///   `{"bundles": [[seconds, [byte, ...]]]}`, the sequence as the bundles of
///   an OSC score, each encoded (`clausters_editing::osc_score`);
/// - `{"osc_score_sequence": [byte, ...]}`: the sequence an OSC score's file
///   says;
/// - `{"saved_over": path}`: whether a score, which is written as MEI, is
///   saved over the file at `path` when no other is named
///   ([`crate::kinds::saved_over`]);
/// - `{"sequence_files": {"file", "folder", "project", "from", "read",
///   "taken"}}`: the multitrack file as a save into `folder` writes it, in the
///   project at `project` when the file is in one -- each sequence it held
///   inside named by its file, relative when it moves with the folder or the
///   project, and a relative path read in the folder `from` named from this
///   one -- and `write`, each sequence file it writes (`{"source", "path"}`);
///   `read` is each sequence's file as it was read (`{id: {"path",
///   "sequence"}}`) and `taken` the paths already there.
///
/// `None` for a request of none of these.
fn sequence_file(request: &Value) -> Option<Result<Value, String>> {
    use crate::multitrack::sequences;
    use crate::multitrack::sources::Place;
    use clausters_core::wire::osc::score;
    use clausters_document::EventSequence;
    use clausters_editing::osc_score;
    let bytes = |value: &Value| -> Result<Vec<u8>, String> {
        serde_json::from_value(value.clone()).map_err(|e| format!("not bytes: {e}"))
    };
    if let Some(file) = request.get("sequence_read") {
        return Some(bytes(file).and_then(|file| {
            let sequence = crate::notes::file::read(&file, None)?.sequence;
            serde_json::to_value(sequence).map_err(|e| e.to_string())
        }));
    }
    if let Some(sequence) = request.get("sequence_write") {
        return Some(
            serde_json::from_value::<EventSequence>(sequence.clone())
                .map_err(|e| format!("not a sequence: {e}"))
                .and_then(|sequence| {
                    let path = request.get("path").and_then(Value::as_str);
                    let path = path.unwrap_or_default();
                    let copy = crate::notes::file::is_copy(sequence.format(), path);
                    let over: Option<Vec<u8>> = request
                        .get("over")
                        .and_then(|over| serde_json::from_value(over.clone()).ok());
                    let bytes = match over {
                        Some(original) if !copy => {
                            crate::notes::file::write_over(&original, &sequence)?.contents
                        }
                        _ => crate::notes::file::write_as(&sequence, path)?,
                    };
                    Ok(json!({ "bytes": bytes, "copy": copy }))
                }),
        );
    }
    if let Some(sequence) = request.get("sequence_left_out") {
        let path = request.get("path").and_then(Value::as_str);
        return Some(
            serde_json::from_value::<EventSequence>(sequence.clone())
                .map_err(|e| format!("not a sequence: {e}"))
                .and_then(|sequence| {
                    crate::notes::file::left_out(&sequence, path.unwrap_or_default())
                })
                .map(|left| json!(left)),
        );
    }
    if let Some(sequence) = request.get("sequence_osc_score") {
        let rate = request.get("sample_rate").and_then(Value::as_f64);
        return Some(
            serde_json::from_value::<EventSequence>(sequence.clone())
                .map_err(|e| format!("not a sequence: {e}"))
                .map(|sequence| {
                    let entries = osc_score::from_sequence(&sequence, rate.unwrap_or(48_000.0));
                    let entries = entries.into_iter().map(|e| (e.time, e.messages));
                    json!({ "bundles": score::packets(entries) })
                }),
        );
    }
    if let Some(file) = request.get("osc_score_sequence") {
        return Some(bytes(file).and_then(|file| {
            let sequence = osc_score::to_sequence(&score::read(&file)?)?;
            serde_json::to_value(sequence).map_err(|e| e.to_string())
        }));
    }
    if let Some(path) = request.get("saved_over") {
        let path = path.as_str().unwrap_or_default();
        let over = crate::kinds::saved_over(path, &[crate::kinds::MEI]);
        return Some(Ok(json!(over)));
    }
    let saving = request.get("sequence_files")?;
    Some((|| {
        let mut doc: clausters_document::file::DocumentFile =
            serde_json::from_value(saving["file"].clone()).map_err(|e| e.to_string())?;
        let place = Place::at(
            saving["folder"].as_str().unwrap_or_default(),
            saving["project"].as_str(),
        );
        let read: std::collections::HashMap<clausters_document::SourceId, sequences::Read> =
            serde_json::from_value(saving.get("read").cloned().unwrap_or(json!({})))
                .map_err(|e| format!("read: {e}"))?;
        let taken: std::collections::HashSet<String> =
            serde_json::from_value(saving.get("taken").cloned().unwrap_or(json!([])))
                .map_err(|e| format!("taken: {e}"))?;
        let from = Place::at(
            saving["from"].as_str().unwrap_or_default(),
            saving["project"].as_str(),
        );
        // what the save did not touch keeps how it was named
        let named = doc.sources.clone();
        crate::multitrack::sources::moved(&mut doc, &from, &place);
        let written =
            sequences::externalized(&mut doc, &place, &read, &|path| taken.contains(path));
        // the sequences named by a file now, as the multitrack names its files
        for (id, source) in &mut doc.sources {
            if let clausters_document::file::Location::File { path } = &mut source.location
                && named.get(id).map(|was| &was.location)
                    != Some(&clausters_document::file::Location::File { path: path.clone() })
            {
                *path = place.named(path);
            }
        }
        let write: Vec<Value> = written
            .iter()
            .map(|file| json!({ "source": file.source.0, "path": file.path }))
            .collect();
        Ok(json!({ "file": doc, "write": write }))
    })())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client reads and writes a MIDI file through the applications'
    /// readers, and a save of its multitrack names the files a window's would.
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
        let written = answer(&json!({ "sequence_write": read, "path": "/s/a.mid" }));
        assert_eq!(written["value"]["copy"], false);
        let copy = answer(&json!({ "sequence_write": read, "path": "/s/a.clseq" }));
        assert_eq!(copy["value"]["copy"], true);
        let left = answer(&json!({ "sequence_left_out": read, "path": "/s/a.clseq" }));
        assert_eq!(left["value"], json!([]));
        let doc = json!({"format": clausters_document::file::FORMAT,
            "metadata": {"application": "multitrack"},
            "sources": {"1": {"location": {"at": "events", "sequence": read},
                              "lifetime": "session", "generation": 0},
                        "2": {"location": {"at": "events", "sequence": read},
                              "lifetime": "session", "generation": 0},
                        "3": {"location": {"at": "file", "path": "/s/takes/a.wav"},
                              "lifetime": "session", "generation": 0}},
            "multitrack": {"tracks": []}});
        let saved = answer(&json!({"sequence_files": {
            "file": doc, "folder": "/s", "taken": ["/s/sequences/sequence-1.mid"],
            "read": {"2": {"path": "/home/u/two.mid", "sequence": read}}}}))["value"]
            .clone();
        assert_eq!(
            saved["write"],
            json!([{"source": 1, "path": "/s/sequences/sequence-1-2.mid"}])
        );
        assert_eq!(
            saved["file"]["sources"]["1"]["location"],
            json!({"at": "file", "path": "sequences/sequence-1-2.mid"})
        );
        // one read from the user's file and left as it was is named there,
        // and a file the save did not touch keeps how it was named
        assert_eq!(
            saved["file"]["sources"]["2"]["location"],
            json!({"at": "file", "path": "/home/u/two.mid"})
        );
        assert_eq!(
            saved["file"]["sources"]["3"]["location"]["path"],
            "/s/takes/a.wav"
        );
        assert_eq!(saved["file"]["multitrack"], json!({"tracks": []}));
        // in a project, its sequences are the project's; a name read in
        // another folder is written from this one
        let doc = json!({"format": clausters_document::file::FORMAT,
            "metadata": {"application": "multitrack"},
            "sources": {"1": {"location": {"at": "events", "sequence": read},
                              "lifetime": "session", "generation": 0},
                        "2": {"location": {"at": "file", "path": "take.wav"},
                              "lifetime": "session", "generation": 0}}});
        let saved = answer(&json!({"sequence_files": {
            "file": doc, "folder": "/p/multitrack", "project": "/p",
            "from": "/p/audio"}}))["value"]
            .clone();
        assert_eq!(
            saved["write"],
            json!([{"source": 1, "path": "/p/sequences/sequence-1.mid"}])
        );
        let sources = &saved["file"]["sources"];
        assert_eq!(
            sources["1"]["location"]["path"],
            "../sequences/sequence-1.mid"
        );
        assert_eq!(sources["2"]["location"]["path"], "../audio/take.wav");
    }

    /// A source the tree names is dangling as one a region names is.
    #[test]
    fn a_multitrack_names_what_its_tree_and_its_regions_name() {
        let doc = json!({
            "format": clausters_document::file::FORMAT,
            "metadata": {"application": "multitrack"},
            "document": {"version": 1, "root": {"id": 5, "kind": "vector",
                "source": {"source": 9, "lifetime": "external", "generation": 0,
                           "range": {"start": 0, "end": 48000}},
                "config": {"instrument": "playbuf"}}},
        });
        assert_eq!(answer(&json!({ "dangling": doc }))["value"], json!([9]));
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
