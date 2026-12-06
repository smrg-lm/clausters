//! **The kinds of file each application opens and writes**, as its file
//! requests offer them ([`crate::forms::FileType`]).
//!
//! They are here, under every application, because a component every
//! window is composed of names them too: the File menu's Open Recent asks
//! the host for the files of the kinds its Open opens
//! ([`crate::chrome`]). The applications' dialogs offer them under their
//! own names.

use crate::forms::FileType;

/// A WAV file: what a take is written as.
pub const WAV: FileType = FileType::new("WAV", &["wav", "wave"]);

/// **The kinds of file an audio editor opens**: what a `SoundFile` reads
/// -- WAV and its two containers for files past 4 GB, W64 (Sony Wave64)
/// and RF64, which a take is read from in place as a WAV is; FLAC, Ogg
/// Vorbis, MP3, MP4/AAC (and ALAC in it), AIFF and CAF, which are decoded.
pub const AUDIO: &[FileType] = &[
    WAV,
    FileType::new("Wave64", &["w64"]),
    FileType::new("RF64", &["rf64"]),
    FileType::new("FLAC", &["flac"]),
    FileType::new("Ogg Vorbis", &["ogg", "oga"]),
    FileType::new("MP3", &["mp3"]),
    FileType::new("MP4 audio", &["m4a", "mp4", "aac"]),
    FileType::new("AIFF", &["aif", "aiff", "aifc"]),
    FileType::new("CAF", &["caf"]),
];

/// **The kinds of file an audio editor writes**: a take is saved as WAV.
pub const AUDIO_WRITES: &[FileType] = &[WAV];

/// **The kind of file a multitrack opens and saves**: its own, written
/// as JSON.
pub const MULTITRACKS: &[FileType] = &[FileType::new("Multitrack", &["json"])];

/// A sequence for the server in its own file, JSON: what one is written as,
/// since no file of the field says its defs and their keys.
pub const EVENTS: FileType = FileType::new("Sequence of events", &["json"]);
/// A Standard MIDI File: what MIDI 1.0 and MPE are written as, and a score
/// exported for MIDI 1.0.
pub const SMF: FileType = FileType::new("MIDI file", &["mid", "midi", "smf"]);
/// A MIDI 2.0 Clip File: what MIDI 2.0 is written as, and a score
/// exported for MIDI 2.0.
pub const CLIP: FileType = FileType::new("MIDI 2.0 clip", &["midi2"]);
/// An MEI file: what a page and a score are written as.
pub const MEI: FileType = FileType::new("MEI", &["mei"]);
/// A MusicXML file: its text, which is what the engraver is handed. A
/// compressed one (`.mxl`) is a zip, which no reader here takes.
pub const MUSICXML: FileType = FileType::new("MusicXML", &["musicxml", "xml"]);
/// An ABC file, read as a score.
pub const ABC: FileType = FileType::new("ABC", &["abc"]);

/// **The kinds of file a roll opens**: a sequence's own, a MIDI file and a
/// score.
pub const ROLLS: &[FileType] = &[SMF, CLIP, EVENTS, MEI, MUSICXML, ABC];

/// **The bit depths a sound file is written in**: what the audio editor's
/// bit-depth field shows and what a list's Info column says, beside the
/// sample format a save writes -- every depth a file is read in. A take is
/// processed in 32-bit float whatever its file is; a file is saved in the
/// depth it was made in, or opened in, until a Save as chooses another.
pub const FORMATS: [(&str, &str); 6] = [
    ("64-bit float", "double"),
    ("32-bit float", FLOAT),
    ("32-bit", "int32"),
    ("24-bit", "int24"),
    ("16-bit", "int16"),
    ("8-bit", "int8"),
];

/// The 32-bit float sample format, as a save names it.
pub const FLOAT: &str = "float";

/// **The kinds of file a score editor opens**: what it reads as text --
/// MEI, MusicXML and ABC.
pub const SCORES: &[FileType] = &[MEI, MUSICXML, ABC];

/// **Whether a document written as one of `written` is saved over the file at
/// `path`**: only over one whose name says that format. A score read from a
/// MusicXML or an ABC file is written as MEI, so a save over that file would
/// put another format under its name, and what the editor does not read of it
/// would be gone: such a document has no file to save to until it is told one.
#[must_use]
pub fn saved_over(path: &str, written: &[FileType]) -> bool {
    is_of(path, written)
}

/// **Whether the file at `path` is of one of `kinds`**, by its extension, in
/// either case.
#[must_use]
pub fn is_of(path: &str, kinds: &[FileType]) -> bool {
    kinds
        .iter()
        .any(|k| !k.extensions.is_empty() && crate::files::of_kinds(path, k.extensions))
}

/// **The kinds of MIDI file the notes editor opens**: MIDI 1.0 and MIDI 2.0.
pub const MIDI: &[FileType] = &[SMF, CLIP];

/// **The kinds of file a multitrack imports**: what an audio editor opens,
/// and a Standard MIDI File.
#[must_use]
pub fn imported() -> Vec<FileType> {
    [AUDIO, &[SMF]].concat()
}

/// **The kinds of file an application opens** ([`opens`]): sound, a score,
/// MIDI. Every other file is text, or a document whose contents say.
#[must_use]
pub fn applications() -> Vec<FileType> {
    [AUDIO, SCORES, MIDI].concat()
}

/// **What a surface that takes files of `kinds` declares** (the host's
/// `takes` prop): a carry of files, every one of them of those kinds.
#[must_use]
pub fn takes(kinds: &[FileType]) -> serde_json::Value {
    serde_json::json!({"kind": "files", "filter": crate::forms::extensions(kinds)})
}

/// **What a surface that takes any file but the applications' declares**:
/// the code editor's tabs, which open as text what no application reads.
#[must_use]
pub fn takes_but_applications() -> serde_json::Value {
    serde_json::json!({"kind": "files",
        "except": crate::forms::extensions(&applications())})
}

/// **The files of a drop** (`"dropped" kind items place`, its values after
/// the tag): the paths of a carry of files, none for any other carry.
#[must_use]
pub fn dropped_files(values: &[serde_json::Value]) -> Vec<String> {
    let text = |i: usize| values.get(i).map(crate::turn::text).unwrap_or_default();
    if text(0) != "files" {
        return Vec::new();
    }
    serde_json::from_str::<serde_json::Value>(&text(1))
        .ok()
        .and_then(|items| {
            items.as_array().map(|items| {
                items
                    .iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// **The name offered for a document whose file is of another format**: that
/// file's, with the extension the document is written with.
#[must_use]
pub fn renamed(path: &str, written: &[FileType]) -> String {
    let extension = written.iter().find_map(|k| k.extensions.first());
    match extension {
        Some(extension) if !saved_over(path, written) => std::path::Path::new(path)
            .with_extension(extension)
            .to_string_lossy()
            .into_owned(),
        _ => path.to_string(),
    }
}

/// **What opens a file picked from a folder**: an application, by the name it
/// is opened by, or a text editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opens {
    /// The application of this name.
    App(String),
    /// Any JSON: a document's says which application it belongs to
    /// ([`application_of`]), and any other is text.
    Json,
    /// A text editor, as everything no application opens.
    Text,
}

/// **What opens the file at `path`**, by its extension: sound the audio
/// editor, a score the score editor (which a roll opens too), MIDI the roll.
#[must_use]
pub fn opens(path: &str) -> Opens {
    if is_of(path, AUDIO) {
        Opens::App("audio".into())
    } else if is_of(path, SCORES) {
        Opens::App("score".into())
    } else if is_of(path, MIDI) {
        Opens::App("notes".into())
    } else if is_of(path, &[FileType::new("JSON", &["json"])]) {
        Opens::Json
    } else {
        Opens::Text
    }
}

/// **The application the JSON document in `text` belongs to**, `None` for one
/// that is no application's. The envelope is read and not the document, so an
/// application's file it cannot read still opens there, which says why.
#[must_use]
pub fn application_of(text: &str) -> Option<String> {
    let file: serde_json::Value = serde_json::from_str(text).ok()?;
    file["format"].as_u64()?;
    match file["metadata"]["application"].as_str() {
        Some(application) => Some(application.to_string()),
        // written before the envelope named it: the one there was
        None => file["multitrack"].is_object().then(|| "multitrack".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A document is saved over a file of its own format and no other.**
    #[test]
    fn a_file_of_another_format_is_not_saved_over() {
        assert!(saved_over("/w/page.mei", &[MEI]) && saved_over("/w/PAGE.MEI", &[MEI]));
        for path in [
            "/w/a.musicxml",
            "/w/a.xml",
            "/w/a.abc",
            "/w/a.pae",
            "/w.mei/a",
        ] {
            assert!(!saved_over(path, &[MEI]), "{path}");
        }
        assert_eq!(renamed("/w/a.b.abc", &[MEI]), "/w/a.b.mei");
        assert_eq!(renamed("/w/a.midi", &[SMF]), "/w/a.midi");
    }

    /// **Each kind of file opens in what edits it**, and a JSON where it says.
    #[test]
    fn a_file_opens_in_what_edits_it() {
        let app = |name: &str| Opens::App(name.into());
        for (path, what) in [
            ("/w/audio/kick.WAV", app("audio")),
            ("/w/audio/song.w64", app("audio")),
            ("/w/audio/long.rf64", app("audio")),
            ("/w/line.mid", app("notes")),
            ("/w/line.midi2", app("notes")),
            ("/w/page.mei", app("score")),
            ("/w/tune.abc", app("score")),
            ("/w/song.json", Opens::Json),
            ("/w/main.py", Opens::Text),
            ("/w.mid/README", Opens::Text),
        ] {
            assert_eq!(opens(path), what, "{path}");
        }
        let notes = crate::notes::file::write(&clausters_document::EventSequence::default());
        let notes = String::from_utf8(notes.unwrap()).unwrap();
        assert_eq!(application_of(&notes).as_deref(), Some("notes"));
        assert_eq!(
            application_of(r#"{"format": 4, "multitrack": {}}"#).as_deref(),
            Some("multitrack")
        );
        assert_eq!(
            application_of(r#"{"format": 1}"#),
            None,
            "a project's marker"
        );
        assert_eq!(application_of("[1, 2]"), None);
    }
}
