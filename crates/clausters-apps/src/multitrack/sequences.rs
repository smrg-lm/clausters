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
//! ([`Place::writes_over`](super::sources::Place::writes_over));
//! a sequence no file holds yet (a multitrack written with the sequence
//! inside, one a client handed over, a MIDI track an import kept apart) is
//! written into `sequences/` the same way. A sequence for the server that was
//! read from no file stays inside the multitrack, whose file holds one whole.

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
) -> Result<EventSequence, String> {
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
}

/// **The sequence files a save of `doc` at `place` writes**, the
/// multitrack's table changed to name them -- each sequence it holds inside
/// (`Location::Events`) named by a file instead, as the module says, the
/// rest left as they are. `read` is how each sequence's file was read;
/// `taken` says whether a path is already a file, which a new name is
/// numbered past. Any application's multitrack file: the table is the
/// envelope's.
///
/// A sequence for the server that no file held, or one a writer here cannot
/// write (a page, in a build with no engraver), stays inside.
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
        // one for the server that no file holds is the multitrack's own
        let own = |was: &Read| was.sequence.format() == Format::Events;
        if sequence.format() == Format::Events && !read.get(id).is_some_and(own) {
            continue;
        }
        let path = match read.get(id) {
            Some(was) if was.sequence == sequence => {
                source.location = Location::File {
                    path: was.path.clone(),
                };
                continue;
            }
            Some(was) if place.writes_over(&was.path) => was.path.clone(),
            was => {
                let stem = was.map_or_else(
                    || format!("sequence-{}", id.0),
                    |was| super::import::stem(&was.path),
                );
                let extension = crate::notes::file::extension(sequence.format());
                let path = unique(place, &stem, extension, &chosen, taken);
                chosen.insert(path.clone());
                path
            }
        };
        if crate::notes::file::write(&sequence).is_err() {
            continue;
        }
        source.location = Location::File { path: path.clone() };
        written.push(Written {
            source: *id,
            path,
            sequence,
        });
    }
    written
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
        assert_eq!(paths, ["/s/sequences/b.json"]);
        assert_eq!(
            location(&saved, 1),
            &Location::File {
                path: "/u/a.json".into()
            }
        );
    }
}
