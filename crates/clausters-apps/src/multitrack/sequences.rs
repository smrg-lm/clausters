//! **A sequence's file is a source**: a Standard MIDI File, a MIDI 2.0 Clip
//! File, a sequence's own or a score, named by a multitrack as a take is, read when the multitrack
//! opens, and written at its save only when it was edited -- and never over
//! the user's own file.
//!
//! A sequence is edited as a file of one format, and nothing an edit does
//! leaves that format, so its file says all of it. What a file holds is read
//! from its header ([`crate::notes::file::read`]); the ids of its events are
//! minted by that read and live as long as it.
//!
//! **What a save writes** is decided here, once, for the window's save and
//! for a client's ([`externalized`]): a sequence read from a file and left
//! as it was is not written and is named where it is; one edited is
//! written in place when its file is in the multitrack's folder, and into the
//! folder's `sequences/` under its file's stem when the file is the user's,
//! which in a project is every file but the ones in its `sequences/`
//! ([`Place::writes_over`](super::sources::Place::writes_over)). Written in
//! place it is merged into the file ([`crate::notes::file::write_over`]),
//! which keeps what the file holds that a sequence has no place for; a file
//! another program changed since it was read, or one the merge would lose
//! something of, is not written over, and the sequence goes to `sequences/`
//! as a new one does.
//! a sequence no file holds yet (a multitrack written with the sequence
//! inside, one a client handed over, a MIDI track an import kept apart) is
//! written into `sequences/` the same way. A sequence for no MIDI spec that was
//! read from no file stays inside the multitrack, whose file holds one whole,
//! and one read from a score and edited is written as a sequence's own file: a
//! score is written over by nothing that is not one.

use std::collections::{BTreeSet, HashMap};

use clausters_document::events::Format;
use clausters_document::file::Location;
use clausters_document::{EventSequence, SourceId};

use clausters_document::file::DocumentFile;

use super::sources::Place;

/// The folder of a multitrack's folder its sequences are written into.
pub const SEQUENCES: &str = "sequences";

/// **A sequence as its file was read**: the file, absolute, and what it
/// held -- what tells a save whether the sequence was edited since.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Read {
    /// Where the file is.
    pub path: String,
    /// What it held when it was read.
    pub sequence: EventSequence,
}

/// **The first bytes of the file at `path`**, through the core's file
/// layer: what tells a sequence from a sound file without reading either
/// ([`crate::notes::file::is_sequence`]).
#[must_use]
pub fn head(path: &str) -> Vec<u8> {
    use std::io::Read as _;
    let mut head = [0u8; 8];
    let Ok(mut file) = clausters_core::platform::files::File::open(path) else {
        return Vec::new();
    };
    let mut n = 0;
    while n < head.len() {
        match file.read(&mut head[n..]) {
            Ok(0) | Err(_) => break,
            Ok(read) => n += read,
        }
    }
    head[..n].to_vec()
}

/// **The sequence the file at `path` holds**, read through the core's file
/// layer as the roll's Open reads one.
///
/// # Errors
/// A file that cannot be read, or holds no sequence a reader here knows.
pub fn open(
    path: &str,
    scores: Option<&crate::notes::file::ScoreReader>,
) -> Result<crate::notes::file::Reading, String> {
    let bytes = clausters_core::platform::files::read(path).map_err(|e| format!("{path}: {e}"))?;
    crate::notes::file::read(&bytes, scores).map_err(|e| format!("{path}: {e}"))
}

/// **One file a save writes**: the source it holds, where, and what.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    /// The source the file is.
    pub source: SourceId,
    /// Where it is written, absolute.
    pub path: String,
    /// The sequence it holds, which the source is read as from then on.
    pub sequence: EventSequence,
    /// The file's bytes.
    pub contents: Vec<u8>,
}

/// **`sequence` written over the file `was` was read from**: a MIDI file
/// merged, when it is as it was read and the merge loses nothing of it, and
/// `None` otherwise; a file of another kind, or one that is gone, holds
/// nothing a sequence leaves out.
fn merged_over(was: &Read, sequence: &EventSequence) -> Option<Vec<u8>> {
    let Ok(original) = clausters_core::platform::files::read(&was.path) else {
        return crate::notes::file::write(sequence).ok();
    };
    if !(original.starts_with(b"MThd") || original.starts_with(b"SMF2CLIP")) {
        return crate::notes::file::write(sequence).ok();
    }
    let now = crate::notes::file::read(&original, None).ok()?.sequence;
    if now != was.sequence {
        return None;
    }
    let over = crate::notes::file::write_over(&original, sequence).ok()?;
    over.lost.is_none().then_some(over.contents)
}

/// **The sequence files a save of `doc` at `place` writes**, the
/// multitrack's table changed to name them -- each sequence it holds inside
/// (`Location::Events`) named by a file instead, as the module says, the
/// rest left as they are. `read` is how each sequence's file was read;
/// `taken` says whether a path is already a file, which a new name is
/// numbered past. Any application's multitrack file: the table is the
/// envelope's.
///
/// A sequence for no MIDI spec that no file held stays inside.
pub fn externalized(
    doc: &mut DocumentFile,
    place: &Place,
    read: &HashMap<SourceId, Read>,
    taken: &dyn Fn(&str) -> bool,
) -> Vec<Written> {
    let mut written = Vec::new();
    // every file the multitrack names already, which a new one never takes
    let mut chosen: BTreeSet<String> = doc
        .sources
        .values()
        .filter_map(|source| match &source.location {
            Location::File { path } => Some(place.located(path)),
            _ => None,
        })
        .collect();
    for (id, source) in &mut doc.sources {
        let Location::Events { sequence } = &source.location else {
            continue;
        };
        let sequence = (**sequence).clone();
        // one for no MIDI spec that no file holds is the multitrack's own
        let midi = |sequence: &EventSequence| matches!(sequence.format(), Format::Midi(_));
        if !midi(&sequence) && read.get(id).is_none_or(|was| midi(&was.sequence)) {
            continue;
        }
        let path = match read.get(id) {
            Some(was) if was.sequence == sequence => {
                source.location = Location::File {
                    path: was.path.clone(),
                };
                continue;
            }
            Some(was)
                if place.writes_over(&was.path)
                    && !crate::notes::file::is_copy(sequence.format(), &was.path) =>
            {
                if let Some(contents) = merged_over(was, &sequence) {
                    source.location = Location::File {
                        path: was.path.clone(),
                    };
                    written.push(Written {
                        source: *id,
                        path: was.path.clone(),
                        sequence,
                        contents,
                    });
                    continue;
                }
                new_path(place, Some(was), *id, &sequence, &mut chosen, taken)
            }
            was => new_path(place, was, *id, &sequence, &mut chosen, taken),
        };
        let Ok(contents) = crate::notes::file::write(&sequence) else {
            continue;
        };
        source.location = Location::File { path: path.clone() };
        written.push(Written {
            source: *id,
            path,
            sequence,
            contents,
        });
    }
    written
}

/// **A new file for the sequence of source `id`** in the `sequences/` of a
/// multitrack at `place`, under the stem of the file it was read from.
fn new_path(
    place: &Place,
    was: Option<&Read>,
    id: SourceId,
    sequence: &EventSequence,
    chosen: &mut BTreeSet<String>,
    taken: &dyn Fn(&str) -> bool,
) -> String {
    let stem = was.map_or_else(
        || format!("sequence-{}", id.0),
        |was| super::import::stem(&was.path),
    );
    let extension = crate::notes::file::extension(sequence.format());
    let path = unique(place, &stem, extension, chosen, taken);
    chosen.insert(path.clone());
    path
}

/// `stem.extension` in the `sequences/` of a multitrack at `place`, numbered
/// (`stem-2.mid`) past a name the multitrack or the disk has.
fn unique(
    place: &Place,
    stem: &str,
    extension: &str,
    chosen: &BTreeSet<String>,
    taken: &dyn Fn(&str) -> bool,
) -> String {
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{stem}.{extension}")
        } else {
            format!("{stem}-{n}.{extension}")
        };
        let path = place.own(SEQUENCES, &name);
        if !chosen.contains(&path) && !taken(&path) {
            return path;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::events::MidiSpec;
    use clausters_document::file::Source;
    use clausters_document::{Document, Lifetime};

    fn notes(pitch: f64) -> EventSequence {
        let mut sequence: EventSequence = serde_json::from_value(serde_json::json!({
            "events": [{"id": 1, "at": 0.0, "data": {"midinote": pitch, "sustain": 1.0}}]
        }))
        .unwrap();
        sequence.midi = Some(MidiSpec::Midi1);
        sequence
    }

    fn inside(id: u64, sequence: EventSequence) -> (SourceId, Source) {
        let mut source = Source::file("", Lifetime::Session);
        source.location = Location::Events {
            sequence: Box::new(sequence),
        };
        (SourceId(id), source)
    }

    fn doc(sources: Vec<(SourceId, Source)>) -> DocumentFile {
        let mut doc = DocumentFile::new("multitrack", Document::empty());
        for (id, source) in sources {
            doc.sources.insert(id, source);
        }
        doc
    }

    fn location(doc: &DocumentFile, id: u64) -> &Location {
        &doc.sources[&SourceId(id)].location
    }

    /// A file left as it was is named where it is, and written by nobody.
    #[test]
    fn a_sequence_nobody_edited_is_not_written() {
        let read = HashMap::from([(
            SourceId(1),
            Read {
                path: "/home/u/song.mid".into(),
                sequence: notes(60.0),
            },
        )]);
        let mut saved = doc(vec![inside(1, notes(60.0))]);
        let written = externalized(&mut saved, &Place::at("/s", None), &read, &|_| false);
        assert!(written.is_empty());
        assert_eq!(
            location(&saved, 1),
            &Location::File {
                path: "/home/u/song.mid".into()
            }
        );
    }

    /// The user's file edited is written into `sequences/` under its stem,
    /// numbered past a file there; one in the multitrack's folder in place.
    #[test]
    fn an_edit_of_the_user_s_file_goes_into_the_multitrack_s_folder() {
        let read = HashMap::from([
            (
                SourceId(1),
                Read {
                    path: "/home/u/song.mid".into(),
                    sequence: notes(60.0),
                },
            ),
            (
                SourceId(2),
                Read {
                    path: "/s/sequences/mine.mid".into(),
                    sequence: notes(60.0),
                },
            ),
        ]);
        let mut saved = doc(vec![inside(1, notes(62.0)), inside(2, notes(64.0))]);
        let written = externalized(&mut saved, &Place::at("/s", None), &read, &|path| {
            path == "/s/sequences/song.mid"
        });
        let paths: Vec<_> = written.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(paths, ["/s/sequences/song-2.mid", "/s/sequences/mine.mid"]);
        assert_eq!(
            location(&saved, 1),
            &Location::File {
                path: "/s/sequences/song-2.mid".into()
            }
        );
    }

    /// A sequence no file held is written under the source's number; one
    /// for the server stays inside.
    #[test]
    fn a_sequence_held_inside_is_written_out_unless_it_is_for_the_server() {
        let mut events = notes(60.0);
        events.midi = None;
        let mut saved = doc(vec![inside(3, notes(60.0)), inside(4, events)]);
        let written = externalized(&mut saved, &Place::at("/s", None), &HashMap::new(), &|_| {
            false
        });
        assert_eq!(written.len(), 1);
        assert_eq!(written[0].path, "/s/sequences/sequence-3.mid");
        assert!(matches!(location(&saved, 4), Location::Events { .. }));
    }

    /// **A sequence for the server that a file holds is that file**, as one of
    /// a MIDI format is: named where it is while nobody edits it, and an edit
    /// written as its own kind beside the multitrack.
    #[test]
    fn a_sequence_for_the_server_read_from_its_file_is_a_source_too() {
        let events = |pitch| EventSequence {
            midi: None,
            ..notes(pitch)
        };
        let read = [(1, "/u/a.json"), (2, "/u/b.json")]
            .into_iter()
            .map(|(id, path)| {
                let sequence = events(60.0);
                (
                    SourceId(id),
                    Read {
                        path: path.into(),
                        sequence,
                    },
                )
            })
            .collect();
        let mut saved = doc(vec![inside(1, events(60.0)), inside(2, events(62.0))]);
        let written = externalized(&mut saved, &Place::at("/s", None), &read, &|_| false);
        let paths: Vec<_> = written.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(paths, ["/s/sequences/b.clseq"]);
        assert_eq!(
            location(&saved, 1),
            &Location::File {
                path: "/u/a.json".into()
            }
        );
    }

    /// **A score a box was read from is never written over by its sequence**:
    /// edited, it goes into `sequences/` as a sequence's own file, and left as
    /// it was it is named where it is, wherever the score is.
    #[test]
    fn a_score_edited_is_written_as_a_sequence_beside_it() {
        let page = |pitch: f64| {
            let mut page = notes(pitch);
            page.midi = None;
            page.page = true;
            page
        };
        let read: HashMap<_, _> = [(1, "/s/sequences/a.mei"), (2, "/u/b.mei")]
            .into_iter()
            .map(|(id, path)| {
                let sequence = page(60.0);
                let path = path.to_string();
                (SourceId(id), Read { path, sequence })
            })
            .collect();
        let mut saved = doc(vec![inside(1, page(62.0)), inside(2, page(60.0))]);
        let written = externalized(&mut saved, &Place::at("/s", None), &read, &|_| false);
        let paths: Vec<_> = written.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(paths, ["/s/sequences/a.clseq"]);
        let own = crate::notes::file::write(&page(62.0)).unwrap();
        assert_eq!(written[0].contents, own);
        assert_eq!(
            location(&saved, 2),
            &Location::File {
                path: "/u/b.mei".into()
            }
        );
    }

    /// **An edit written in place keeps what the file holds besides notes
    /// and markers** (a text event here), and one over a file another program changed since it was read goes to
    /// `sequences/`, the file left as it is.
    #[test]
    fn an_edit_in_place_is_merged_and_a_changed_file_is_left_as_it_is() {
        let dir = std::env::temp_dir().join(format!("clausters-sequences-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let folder = dir.to_str().unwrap();
        let path = dir.join("song.mid");
        let at = path.to_str().unwrap().to_string();
        // a format 0 file: a text event, and one note
        let smf = |key: u8, text: &[u8]| {
            let mut body = vec![0x00, 0xFF, 0x01, text.len() as u8];
            body.extend_from_slice(text);
            body.extend([0x00, 0x90, key, 100, 0x83, 0x60, 0x80, key, 0]);
            body.extend([0x00, 0xFF, 0x2F, 0x00]);
            let mut out = b"MThd\0\0\0\x06\0\0\0\x01\x01\xE0MTrk".to_vec();
            out.extend((body.len() as u32).to_be_bytes());
            out.extend(body);
            out
        };
        let read_of = |bytes: &[u8]| crate::notes::file::read(bytes, None).unwrap().sequence;
        std::fs::write(&path, smf(60, b"verse")).unwrap();
        let was = Read {
            path: at.clone(),
            sequence: read_of(&smf(60, b"verse")),
        };
        let edited = read_of(&smf(62, b""));
        let read = HashMap::from([(SourceId(1), was)]);
        let place = Place::at(folder, None);
        let mut saved = doc(vec![inside(1, edited.clone())]);
        let written = externalized(&mut saved, &place, &read, &|_| false);
        assert_eq!(written.len(), 1);
        assert_eq!(written[0].path, at, "in place");
        let contents = &written[0].contents;
        assert!(contents.windows(5).any(|w| w == b"verse"), "the text stays");
        assert_eq!(read_of(contents), edited);
        // another program's change: the file is not written over
        std::fs::write(&path, smf(64, b"verse")).unwrap();
        let mut saved = doc(vec![inside(1, edited.clone())]);
        let written = externalized(&mut saved, &place, &read, &|_| false);
        assert_eq!(written[0].path, format!("{folder}/sequences/song.mid"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
